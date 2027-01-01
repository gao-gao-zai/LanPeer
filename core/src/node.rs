use anyhow::{anyhow, bail, ensure, Context, Result};
use rustls::{
    pki_types::ServerName, server::WebPkiClientVerifier, ClientConfig, RootCertStore, ServerConfig,
};
use serde::{Deserialize, Serialize};
#[allow(deprecated)]
fn tls_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}
use crate::{
    identity::{
        fingerprint, local_ip, parse_address, parse_pair_code, valid_name, verify_group, Identity,
    },
    pairing::{self, PairSession, PairingBook},
    protocol::{self as p, envelope::Payload, Ack, Delivery, FileChunk, GroupManifest, Message},
    store::{self, MessageView, Peer, Queued, Settings, Snapshot, Store, Targets},
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    net::{TcpListener, TcpStream, UdpSocket},
    sync::{watch, Semaphore},
    time::{sleep, timeout},
};
use tokio_rustls::{TlsAcceptor, TlsConnector};
use uuid::Uuid;
const DISCOVERY_PORT: u16 = 45454;
pub const CHAT_PORT: u16 = 45455;
#[derive(Clone, Debug)]
pub struct Config {
    pub bind: SocketAddr,
    pub discovery: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            bind: SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), CHAT_PORT),
            discovery: true,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Discovery {
    pub id: String,
    pub name: String,
    pub address: String,
    pub port: u16,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairPreview {
    pub id: String,
    pub name: String,
    pub address: String,
}
#[derive(Serialize, Deserialize)]
struct Beacon {
    v: u32,
    id: String,
    name: String,
    port: u16,
}
#[derive(Clone)]
pub struct Node {
    inner: Arc<Inner>,
}
struct Inner {
    identity: Identity,
    store: Mutex<Store>,
    root: PathBuf,
    addr: SocketAddr,
    discovered: Mutex<HashMap<String, (Discovery, Instant)>>,
    mdns: Mutex<HashMap<String, Discovery>>,
    receiving: Mutex<HashSet<String>>,
    notice_slots: Arc<Semaphore>,
    outbound_ready: tokio::sync::Notify,
    stop: watch::Sender<bool>,
    discovery_error: Mutex<Option<String>>,
    pairing: PairingBook,
    runtime: tokio::runtime::Handle,
}
/// Keep a stable row ID through hashing, zipping, Android document import
/// and the eventual durable queue transaction. Dropping a pending operation
/// never leaves a message looking as if it was sent.
struct Preparation {
    node: Node,
    draft: Message,
    group: Option<GroupManifest>,
    peers: Vec<String>,
    speculative: bool,
    committed: bool,
}
impl Drop for Preparation {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        if let Ok(db) = self.node.store() {
            let _ = db.preparation_failed(&self.draft.id, self.speculative);
        }
        if !self.speculative {
            self.node.notify_transfer(
                self.draft.clone(),
                self.group.clone(),
                self.peers.clone(),
                "failed",
            );
        }
    }
}
impl Node {
    pub fn transfer_events(&self) -> watch::Receiver<u64> {
        self.inner.store.lock().unwrap().events()
    }
    fn preparing(
        &self,
        chat: &str,
        id: &str,
        name: &str,
        size: u64,
        archive: bool,
        original: bool,
        only: Option<&str>,
    ) -> Result<Preparation> {
        ensure!(size <= p::MAX_FILE, "file exceeds hard file limit");
        let (group, mut peers) = self.recipients(chat)?;
        if let Some(peer) = only {
            peers.retain(|p| p == peer);
            ensure!(peers.len() == 1, "recipient unavailable");
        }
        let draft = Message {
            id: id.to_owned(),
            sender: self.id().into(),
            group_id: group.as_ref().map(|g| g.id.clone()).unwrap_or_default(),
            sent_at: store::now(),
            text: String::new(),
            filename: name.to_owned(),
            file_size: size,
            file_hash: String::new(),
            folder_archive: archive,
        };
        let phase = if archive && !original {
            "packing"
        } else {
            "preparing"
        };
        self.store()?.start_file(&draft, chat, &peers, phase)?;
        // A rejected-message reissue must win the atomic claim first. A
        // forwarded external path must still match its original hash.
        if !original {
            self.notify_transfer(draft.clone(), group.clone(), peers.clone(), phase);
        }
        Ok(Preparation {
            node: self.clone(),
            draft,
            group,
            peers,
            speculative: original,
            committed: false,
        })
    }
    pub async fn start(root: impl AsRef<Path>, config: Config) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(&root)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700))?;
        }
        fs::create_dir_all(root.join("files"))?;
        fs::create_dir_all(root.join("partials"))?;
        let identity = Identity::load_or_create(&root)?;
        let store = Store::open(&root.join("lanpeer.sqlite"))?;
        let listener = TcpListener::bind(config.bind)
            .await
            .context("cannot bind messaging port")?;
        let addr = listener.local_addr()?;
        let (stop, _) = watch::channel(false);
        let node = Self {
            inner: Arc::new(Inner {
                identity,
                store: Mutex::new(store),
                root,
                addr,
                discovered: Mutex::new(HashMap::new()),
                mdns: Mutex::new(HashMap::new()),
                receiving: Mutex::new(HashSet::new()),
                notice_slots: Arc::new(Semaphore::new(4)),
                outbound_ready: tokio::sync::Notify::new(),
                stop,
                discovery_error: Mutex::new(None),
                pairing: PairingBook::default(),
                runtime: tokio::runtime::Handle::current(),
            }),
        };
        let server = node.clone();
        tokio::spawn(async move {
            server.serve(listener).await;
        });
        // A slow group member must not delay the first offer to everyone
        // else. next() claims one active transfer per peer under the store lock.
        for _ in 0..3 {
            let sender = node.clone();
            tokio::spawn(async move {
                sender.run_outbox().await;
            });
        }
        if config.discovery {
            match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, DISCOVERY_PORT)).await {
                Ok(sock) => {
                    if sock.set_broadcast(true).is_ok() {
                        let n = node.clone();
                        tokio::spawn(async move {
                            n.discover(sock).await;
                        });
                    } else {
                        *node.inner.discovery_error.lock().unwrap() =
                            Some(String::from("UDP broadcast unavailable"));
                    }
                }
                Err(e) => {
                    *node.inner.discovery_error.lock().unwrap() =
                        Some(format!("UDP discovery unavailable: {e}"));
                }
            };
            let n = node.clone();
            tokio::spawn(async move {
                if let Err(e) = n.discover_mdns().await {
                    let mut error = n.inner.discovery_error.lock().unwrap();
                    *error = Some(format!(
                        "{}mDNS discovery unavailable: {e}",
                        error.as_ref().map(|s| format!("{s}; ")).unwrap_or_default()
                    ));
                }
            });
        }
        Ok(node)
    }
    fn store(&self) -> Result<MutexGuard<'_, Store>> {
        self.inner
            .store
            .lock()
            .map_err(|_| anyhow!("local database unavailable"))
    }
    pub fn address(&self) -> SocketAddr {
        self.inner.addr
    }
    pub fn id(&self) -> &str {
        &self.inner.identity.id
    }
    pub fn stop(&self) {
        self.inner.stop.send_replace(true);
    }
    pub fn snapshot(&self) -> Result<Snapshot> {
        self.store()?.snapshot(self.id(), self.address().port())
    }
    pub fn settings(&self, s: Settings) -> Result<()> {
        self.store()?.set_settings(&s)
    }
    pub fn pair_code(&self) -> Result<String> {
        self.inner
            .identity
            .pair_code(&self.store()?.settings()?.name, self.address().port())
    }
    pub fn pairing_preview(&self, code: &str, ip: &str) -> Result<PairPreview> {
        let (card, _) = parse_pair_code(code)?;
        ensure!(card.id != self.id(), "cannot pair this device with itself");
        Ok(PairPreview {
            id: card.id,
            name: card.name,
            address: parse_address(ip, card.port)?.to_string(),
        })
    }
    // This action is reserved for explicit local fingerprint confirmation in the UI.
    pub fn confirm_pair(&self, code: &str, ip: &str, confirmed_id: &str) -> Result<Peer> {
        let preview = self.pairing_preview(code, ip)?;
        ensure!(preview.id == confirmed_id, "fingerprint was not confirmed");
        let (_, cert) = parse_pair_code(code)?;
        let peer = Peer {
            id: preview.id,
            name: preview.name,
            address: preview.address,
            trusted: true,
        };
        self.store()?.add_peer(&peer, &cert)?;
        Ok(peer)
    }
    /// Begin a fresh, user-initiated pairing session. Discovery IDs are hints;
    /// the exact certificate and TLS exporter are verified before SAS display.
    /// An empty expected ID is allowed only for the advanced numeric-IP path.
    pub fn start_pairing(
        &self,
        expected_id: &str,
        address: &str,
        port: u16,
    ) -> Result<PairSession> {
        ensure!(
            expected_id.is_empty() || p::valid_id(expected_id),
            "设备 ID 无效"
        );
        ensure!(expected_id != self.id(), "不能连接到本机");
        ensure!(!*self.inner.stop.borrow(), "本机服务已停止");
        let source = parse_address(address, port).context("请输入有效的局域网地址和端口")?;
        let (session, decisions) =
            self.inner
                .pairing
                .begin(expected_id.to_owned(), source, false)?;
        let task_session = session.clone();
        let node = self.clone();
        self.inner.runtime.spawn(async move {
            node.run_pairing(task_session, decisions, None, source)
                .await;
        });
        Ok(session)
    }
    pub fn pairing_sessions(&self) -> Vec<PairSession> {
        self.inner.pairing.sessions()
    }
    pub fn decide_pairing(&self, session_id: &str, accept: bool) -> Result<()> {
        self.inner.pairing.decide(session_id, accept)
    }
    async fn accept_pairing(&self, stream: TcpStream, source: SocketAddr) -> Result<()> {
        let (session, decisions) = self.inner.pairing.begin(String::new(), source, true)?;
        self.run_pairing(session, decisions, Some(stream), source)
            .await;
        Ok(())
    }
    async fn run_pairing(
        &self,
        session: PairSession,
        decisions: watch::Receiver<Option<bool>>,
        inbound: Option<TcpStream>,
        source: SocketAddr,
    ) {
        let id = session.id.clone();
        let mut stop = self.inner.stop.subscribe();
        let flow = async {
            let mut early_decision = decisions.clone();
            if *early_decision.borrow() == Some(false) {
                return Ok::<bool, anyhow::Error>(false);
            }
            let card = self.pair_code()?;
            let prepare = async {
                if let Some(stream) = inbound {
                    pairing::prepare_server(stream, &self.inner.identity, &card, source).await
                } else {
                    let stream = TcpStream::connect(source)
                        .await
                        .context("无法连接对方，请确认对方 LanPeer 正在运行且处于同一局域网")?;
                    pairing::prepare_client(
                        stream,
                        &self.inner.identity,
                        &card,
                        source,
                        &session.peer_id,
                    )
                    .await
                }
            };
            let (mut stream, remote, code) = tokio::select! {
                result = timeout(pairing::HANDSHAKE_TTL, prepare) => result.context("配对握手超时，请确认对方在线且允许局域网访问")??,
                _ = early_decision.changed() => return Ok(false),
            };
            self.inner.pairing.compare(&id, &remote.peer, code)?;
            if !pairing::exchange_votes(&mut stream, decisions).await? {
                return Ok(false);
            }
            // No durable trust before both explicit decisions on this TLS channel.
            // A disconnect after mutual approval can prevent the other device from
            // saving; the final saved acknowledgement distinguishes that outcome.
            self.inner
                .pairing
                .persist_if_waiting(&id, || self.store()?.add_peer(&remote.peer, &remote.cert))
                .context("无法保存可信设备（请求可能已撤销）")?;
            timeout(Duration::from_secs(5), pairing::exchange_saved(&mut stream))
                .await
                .context("本机已保存，但未确认对方保存；请在两端检查设备列表")?
                .context("本机已保存，但未确认对方保存；请在两端检查设备列表")?;
            Ok(true)
        };
        if *stop.borrow() {
            self.inner
                .pairing
                .finish(&id, "failed", Some("本机服务已停止".into()));
            return;
        }
        let result = tokio::select! {
            result = timeout(pairing::SESSION_TTL, flow) => match result {
                Ok(Ok(true)) => ("paired", None),
                Ok(Ok(false)) => ("rejected", Some("配对已取消或对方拒绝".into())),
                Ok(Err(e)) => ("failed", Some(e.to_string())),
                Err(_) => ("expired", Some("配对已超时，请重新发起；若已双方确认，请检查设备列表".into())),
            },
            _ = stop.changed() => ("failed", Some("本机服务已停止".into())),
        };
        self.inner.pairing.finish(&id, result.0, result.1);
    }
    pub fn revoke_peer(&self, id: &str) -> Result<()> {
        self.inner
            .pairing
            .revoke_with(id, || self.store()?.revoke_peer(id))
    }
    pub fn update_peer_ip(&self, id: &str, ip: &str, port: u16) -> Result<()> {
        let addr = parse_address(ip, port)?;
        let db = self.store()?;
        ensure!(db.cert(id)?.is_some(), "unknown or revoked peer");
        db.set_address(id, &addr.to_string())
    }
    pub fn discoveries(&self) -> Vec<Discovery> {
        let mut d = self.inner.discovered.lock().unwrap();
        d.retain(|_, (_, t)| t.elapsed() < Duration::from_secs(20));
        let mut list: Vec<_> = d.values().map(|(p, _)| p.clone()).collect();
        for p in self.inner.mdns.lock().unwrap().values() {
            if !list.iter().any(|known| known.id == p.id) {
                list.push(p.clone());
            }
        }
        list.sort_by(|a, b| a.name.cmp(&b.name));
        list
    }
    pub fn discovery_error(&self) -> Option<String> {
        self.inner.discovery_error.lock().unwrap().clone()
    }
    pub fn local_addresses(&self) -> Vec<String> {
        let mut addresses = if_addrs::get_if_addrs()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|iface| {
                let ip = iface.ip();
                (ip.is_ipv4() && !iface.is_loopback() && local_ip(ip)).then(|| ip.to_string())
            })
            .collect::<Vec<_>>();
        addresses.sort();
        addresses.dedup();
        addresses
    }
    async fn discover_mdns(&self) -> Result<()> {
        use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
        const SERVICE: &str = "_lanpeer._tcp.local.";
        let daemon = ServiceDaemon::new()?;
        struct Shutdown(ServiceDaemon);
        impl Drop for Shutdown {
            fn drop(&mut self) {
                let _ = self.0.shutdown();
            }
        }
        let _guard = Shutdown(daemon.clone());
        let addresses = self.local_addresses().join(",");
        let settings = self.store()?.settings()?;
        let props = [
            ("id", self.id().to_owned()),
            ("name", settings.name),
            ("v", p::VERSION.to_string()),
        ];
        let instance = format!("lp-{}", &self.id()[..24]);
        if !addresses.is_empty() {
            let info = ServiceInfo::new(
                SERVICE,
                &instance,
                &format!("{instance}.local."),
                addresses,
                self.address().port(),
                &props[..],
            )?;
            daemon.register(info)?;
        }
        let events = daemon.browse(SERVICE)?;
        let mut stop = self.inner.stop.subscribe();
        loop {
            if *stop.borrow() {
                return Ok(());
            }
            tokio::select! {
                _=stop.changed()=>{},
                e=events.recv_async()=>match e?{
                    ServiceEvent::ServiceResolved(info)=>{
                        let id=info.get_property_val_str("id").unwrap_or("");
                        let name=info.get_property_val_str("name").unwrap_or("");
                        if id==self.id()||!p::valid_id(id)||!valid_name(name)||info.get_property_val_str("v")!=Some("1")||info.get_port()==0{continue}
                        if let Some(ip)=info.get_addresses().iter().find(|ip|ip.is_ipv4()&&local_ip(**ip)){
                            let mut entries=self.inner.mdns.lock().unwrap();
                            if entries.len()<128||entries.contains_key(info.get_fullname()){
                                entries.insert(info.get_fullname().to_owned(),Discovery{id:id.into(),name:name.into(),address:ip.to_string(),port:info.get_port()});
                            }
                        }
                    },
                    ServiceEvent::ServiceRemoved(_,fullname)=>{self.inner.mdns.lock().unwrap().remove(&fullname);},
                    _=>{}
                }
            }
        }
    }
    async fn discover(&self, socket: UdpSocket) {
        let mut stop = self.inner.stop.subscribe();
        let mut tick = tokio::time::interval(Duration::from_secs(4));
        let mut buf = [0u8; 1500];
        loop {
            if *stop.borrow() {
                return;
            }
            tokio::select! {
                _=stop.changed()=>{if *stop.borrow(){return}}
                _=tick.tick()=>{
                    if let Ok(settings)=self.store().and_then(|s|s.settings()){
                        let b=Beacon{v:p::VERSION,id:self.id().to_owned(),name:settings.name,port:self.address().port()};
                        if let Ok(data)=serde_json::to_vec(&b){let _=socket.send_to(&data,(Ipv4Addr::BROADCAST,DISCOVERY_PORT)).await;}
                    }
                }
                packet=socket.recv_from(&mut buf)=>{
                    if let Ok((size,source))=packet{
                        if !local_ip(source.ip())||size>=buf.len(){continue}
                        if let Ok(b)=serde_json::from_slice::<Beacon>(&buf[..size]){
                            if b.v!=p::VERSION||b.id==self.id()||!p::valid_id(&b.id)||!valid_name(&b.name)||b.port==0{continue}
                            let mut d=self.inner.discovered.lock().unwrap();
                            d.retain(|_,(_,t)|t.elapsed()<Duration::from_secs(20));
                            if d.len()<128||d.contains_key(&b.id){d.insert(b.id.clone(),(Discovery{id:b.id,name:b.name,address:source.ip().to_string(),port:b.port},Instant::now()));}
                        }
                    }
                }
            }
        }
    }
    pub fn create_group(&self, title: &str, mut members: Vec<String>) -> Result<String> {
        let mut db = self.store()?;
        members.push(self.id().to_owned());
        members.sort();
        members.dedup();
        ensure!(
            members
                .iter()
                .all(|id| id == self.id() || db.cert(id).ok().flatten().is_some()),
            "pair every group member first"
        );
        let mut g = GroupManifest {
            id: Uuid::new_v4().to_string(),
            owner: self.id().into(),
            title: title.trim().into(),
            members,
            epoch: 1,
            signature: Vec::new(),
        };
        self.inner.identity.sign_group(&mut g)?;
        g.validate()?;
        db.add_group_and_queue(&g, self.id(), &p::wrap(Payload::GroupInvite(g.clone())))?;
        Ok(g.id)
    }
    fn accept_group(&self, g: &GroupManifest, authenticated_peer: &str) -> Result<()> {
        g.validate()?;
        ensure!(
            g.members.iter().any(|m| m == self.id())
                && g.members.iter().any(|m| m == authenticated_peer),
            "device is not a group member"
        );
        let db = self.store()?;
        for member in &g.members {
            if member != self.id() {
                ensure!(db.cert(member)?.is_some(), "pair every group member first");
            }
        }
        let cert = if g.owner == self.id() {
            self.inner.identity.cert.clone()
        } else {
            db.cert(&g.owner)?.context("unknown group owner")?
        };
        verify_group(g, &cert)?;
        db.put_group(g)
    }
    fn recipients(&self, conversation: &str) -> Result<(Option<GroupManifest>, Vec<String>)> {
        let db = self.store()?;
        if let Some(g) = db.group(conversation)? {
            let peers: Vec<String> = g
                .members
                .iter()
                .filter(|m| m.as_str() != self.id())
                .cloned()
                .collect();
            for peer in &peers {
                ensure!(
                    db.cert(peer)?.is_some(),
                    "group member is not trusted; re-pair before sending"
                );
            }
            Ok((Some(g), peers))
        } else {
            ensure!(
                db.cert(conversation)?.is_some(),
                "unknown or revoked recipient"
            );
            Ok((None, vec![conversation.into()]))
        }
    }
    pub fn send_text(&self, conversation: &str, text: &str) -> Result<String> {
        let m = Message {
            id: Uuid::new_v4().to_string(),
            sender: self.id().into(),
            group_id: String::new(),
            sent_at: store::now(),
            text: text.into(),
            filename: String::new(),
            file_size: 0,
            file_hash: String::new(),
            folder_archive: false,
        };
        self.enqueue(conversation, m, None, false, None)
    }
    fn enqueue(
        &self,
        conversation: &str,
        mut msg: Message,
        path: Option<PathBuf>,
        owned: bool,
        reissue: Option<(&str, &str)>,
    ) -> Result<String> {
        let (group, peers) = self.recipients(conversation)?;
        let targets = if let Some((id, peer)) = reissue {
            ensure!(peers.iter().any(|p| p == peer), "设备不在原会话中");
            Targets::Reissue { id, peer }
        } else {
            Targets::All(&peers)
        };
        msg.group_id = group.as_ref().map(|g| g.id.clone()).unwrap_or_default();
        msg.validate()?;
        let env = p::wrap(Payload::Delivery(Delivery {
            message: Some(msg.clone()),
            group,
        }));
        self.store()?.put_outgoing(
            &msg,
            conversation,
            path.as_ref().and_then(|p| p.to_str()),
            owned,
            &env,
            targets,
        )?;
        self.inner.outbound_ready.notify_waiters();
        self.inner.outbound_ready.notify_one();
        Ok(msg.id)
    }
    pub async fn send_file(
        &self,
        conversation: &str,
        path: PathBuf,
        keep_copy: bool,
    ) -> Result<String> {
        self.recipients(conversation)?;
        let meta = fs::symlink_metadata(&path)?;
        ensure!(
            !meta.file_type().is_symlink(),
            "symbolic links are not supported"
        );
        ensure!(
            meta.is_file() || meta.is_dir(),
            "select a regular file or folder"
        );
        let dir = meta.is_dir();
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .context("invalid filename")?;
        let filename = if dir {
            format!("{filename}.zip")
        } else {
            filename.to_owned()
        };
        ensure!(p::safe_filename(&filename), "filename is not portable");
        let id = Uuid::new_v4().to_string();
        let mut prep = self.preparing(
            conversation,
            &id,
            &filename,
            if dir { 0 } else { meta.len() },
            dir,
            false,
            None,
        )?;
        let owned_dir = self.inner.root.join("files").join(&id);
        let dest = owned_dir.join(&filename);
        let owned = keep_copy || dir;
        let (stored, size, hash) = tokio::task::spawn_blocking(move || -> Result<_> {
            let result = (|| -> Result<_> {
                if owned {
                    fs::create_dir(&owned_dir)?;
                    if dir {
                        archive_folder(&path, &dest)?;
                    } else {
                        copy_bounded(&path, &dest)?;
                    }
                    let (size, hash) = hash_file(&dest)?;
                    Ok((dest, size, hash))
                } else {
                    let path = fs::canonicalize(path)?;
                    let (size, hash) = hash_file(&path)?;
                    Ok((path, size, hash))
                }
            })();
            if result.is_err() && owned {
                let _ = fs::remove_dir_all(&owned_dir);
            }
            result
        })
        .await??;
        let m = Message {
            id,
            sender: self.id().into(),
            group_id: String::new(),
            sent_at: prep.draft.sent_at,
            text: String::new(),
            filename,
            file_size: size,
            file_hash: hash,
            folder_archive: dir,
        };
        let result = self.enqueue(conversation, m, Some(stored.clone()), owned, None);
        prep.committed = result.is_ok();
        if result.is_err() && owned {
            if let Some(parent) = stored.parent() {
                let _ = fs::remove_dir_all(parent);
            }
        }
        result
    }
    /// Import a user-selected stream, including a non-seekable Android document
    /// descriptor, into a private immutable outgoing file. Never buffer the
    /// entire document or trust a provider-reported size.
    pub async fn send_reader<R: std::io::Read + Send + 'static>(
        &self,
        conversation: &str,
        name: String,
        reader: R,
    ) -> Result<String> {
        self.import_reader(conversation, name, reader, None, None)
            .await
    }

    /// Forward a new, independent copy of the exact attachment in history.
    /// A linked source may have been edited or replaced since it was sent.
    pub async fn forward_attachment(&self, id: &str, conversation: &str) -> Result<String> {
        let row = self.store()?.find_message(id)?.context("消息不存在")?;
        self.copy_attachment(row, conversation, None).await
    }

    /// Explicit user action only. A receiver's declined ID remains terminal,
    /// including when the original conversation was a group.
    pub async fn resend_rejected(&self, id: &str, peer: &str) -> Result<String> {
        let row = self
            .store()?
            .rejected_message(id, peer)?
            .context("没有可重新发起的拒收请求")?;
        let conversation = row.conversation.clone();
        self.copy_attachment(row, &conversation, Some((id, peer)))
            .await
    }

    async fn copy_attachment(
        &self,
        row: MessageView,
        conversation: &str,
        reissue: Option<(&str, &str)>,
    ) -> Result<String> {
        let source = row.local_file.context("该消息没有本地附件")?;
        let meta =
            fs::symlink_metadata(&source).context("找不到本地附件，原文件可能已移动或删除")?;
        ensure!(meta.is_file(), "原附件已不再是普通文件");
        ensure!(
            meta.len() == row.message.file_size,
            "附件内容已更改，无法转发"
        );
        let file = fs::File::open(source).context("无法打开本地附件")?;
        self.import_reader(
            conversation,
            row.message.filename.clone(),
            file.take(row.message.file_size + 1),
            Some(row.message),
            reissue,
        )
        .await
    }

    async fn import_reader<R: std::io::Read + Send + 'static>(
        &self,
        conversation: &str,
        name: String,
        mut reader: R,
        original: Option<Message>,
        reissue: Option<(&str, &str)>,
    ) -> Result<String> {
        use std::io::Write;
        let folder_archive = original.as_ref().is_some_and(|m| m.folder_archive);
        ensure!(p::safe_filename(&name), "document name is not portable");
        self.recipients(conversation)?;
        let id = Uuid::new_v4().to_string();
        let mut prep = self.preparing(
            conversation,
            &id,
            &name,
            original.as_ref().map(|m| m.file_size).unwrap_or(0),
            folder_archive,
            original.is_some(),
            reissue.map(|(_, peer)| peer),
        )?;
        let dir = self.inner.root.join("files").join(&id);
        let path = dir.join(&name);
        let out = path.clone();
        let root = self.inner.root.clone();
        let (size, hash) = tokio::task::spawn_blocking(move || -> Result<_> {
            fs::create_dir(&dir)?;
            let result = (|| -> Result<_> {
                let mut target = fs::OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(&out)?;
                let mut buf = vec![0u8; p::CHUNK];
                let mut hash = blake3::Hasher::new();
                let mut count = 0u64;
                loop {
                    let len = reader.read(&mut buf)?;
                    if len == 0 {
                        break;
                    }
                    count = count
                        .checked_add(len as u64)
                        .context("document size overflow")?;
                    ensure!(count <= p::MAX_FILE, "document exceeds hard file limit");
                    ensure!(
                        fs2::available_space(&root)?.saturating_sub(128 * 1024 * 1024)
                            >= len as u64,
                        "insufficient disk reserve for document"
                    );
                    target.write_all(&buf[..len])?;
                    hash.update(&buf[..len]);
                }
                let hash = hash.finalize().to_hex().to_string();
                if let Some(m) = original {
                    ensure!(
                        count == m.file_size && hash == m.file_hash,
                        "附件内容已更改，无法转发"
                    );
                }
                target.sync_all()?;
                Ok((count, hash))
            })();
            if result.is_err() {
                let _ = fs::remove_dir_all(&dir);
            }
            result
        })
        .await??;
        let msg = Message {
            id,
            sender: self.id().into(),
            group_id: String::new(),
            sent_at: prep.draft.sent_at,
            text: String::new(),
            filename: name,
            file_size: size,
            file_hash: hash,
            folder_archive,
        };
        let result = self.enqueue(conversation, msg, Some(path.clone()), true, reissue);
        prep.committed = result.is_ok();
        if result.is_err() {
            if let Some(parent) = path.parent() {
                let _ = fs::remove_dir_all(parent);
            }
        }
        result
    }
    /// Write a previously received/sent file into an explicit system-selected
    /// output stream. The caller owns destination selection and overwrite consent.
    pub async fn save_to_writer<W: std::io::Write + Send + 'static>(
        &self,
        id: &str,
        mut writer: W,
    ) -> Result<()> {
        let source = self.local_file(id)?;
        tokio::task::spawn_blocking(move || -> Result<()> {
            let mut source = fs::File::open(source)?;
            ensure!(
                source.metadata()?.len() <= p::MAX_FILE,
                "file exceeds hard limit"
            );
            let copied = std::io::copy(&mut source.by_ref().take(p::MAX_FILE + 1), &mut writer)?;
            ensure!(copied <= p::MAX_FILE, "file exceeds hard limit");
            writer.flush()?;
            Ok(())
        })
        .await??;
        Ok(())
    }
    pub async fn send_pasted(
        &self,
        conversation: &str,
        name: String,
        bytes: Vec<u8>,
    ) -> Result<String> {
        ensure!(
            p::safe_filename(&name) && bytes.len() <= 16 * 1024 * 1024,
            "clipboard attachment invalid or too large"
        );
        self.recipients(conversation)?;
        let id = Uuid::new_v4().to_string();
        let dir = self.inner.root.join("files").join(&id);
        let path = dir.join(&name);
        let output = path.clone();
        let len = bytes.len() as u64;
        let mut prep = self.preparing(conversation, &id, &name, len, false, false, None)?;
        let hash = tokio::task::spawn_blocking(move || -> Result<String> {
            fs::create_dir(&dir)?;
            let result = (|| -> Result<String> {
                // Windows FlushFileBuffers requires GENERIC_WRITE. Reopening the
                // file with File::open (read-only) caused clipboard OS error 5.
                // Flush the same writable handle before publishing the message.
                use std::io::Write;
                let mut target = fs::OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(&output)
                    .context("create clipboard attachment")?;
                target
                    .write_all(&bytes)
                    .context("write clipboard attachment")?;
                target.sync_all().context("flush clipboard attachment")?;
                Ok(blake3::hash(&bytes).to_hex().to_string())
            })();
            if result.is_err() {
                let _ = fs::remove_dir_all(&dir);
            }
            result
        })
        .await??;
        let m = Message {
            id,
            sender: self.id().into(),
            group_id: String::new(),
            sent_at: prep.draft.sent_at,
            text: String::new(),
            filename: name,
            file_size: len,
            file_hash: hash,
            folder_archive: false,
        };
        let result = self.enqueue(conversation, m, Some(path.clone()), true, None);
        prep.committed = result.is_ok();
        if result.is_err() {
            if let Some(parent) = path.parent() {
                let _ = fs::remove_dir_all(parent);
            }
        }
        result
    }
    pub fn history(
        &self,
        conversation: &str,
        before: Option<i64>,
        limit: usize,
        query: &str,
    ) -> Result<Vec<MessageView>> {
        ensure!(query.len() <= 256, "search query too long");
        self.store()?.messages(conversation, before, limit, query)
    }
    pub fn control_transfer(&self, id: &str, peer: &str, action: &str) -> Result<()> {
        let notice = {
            let db = self.store()?;
            let row = db.find_message(id)?;
            db.control(id, peer, action)?;
            row.filter(|r| r.outgoing && r.message.is_file())
        };
        if action == "resume" {
            self.inner.outbound_ready.notify_one();
        }
        if let Some(row) = notice {
            let group = self.store()?.group(&row.conversation)?;
            let phase = match action {
                "pause" => "paused",
                "cancel" => "cancelled",
                _ => "resume",
            };
            self.notify_transfer(row.message, group, vec![peer.to_owned()], phase);
        }
        Ok(())
    }
    pub fn decide_offer(&self, id: &str, approve: bool) -> Result<()> {
        ensure!(
            Uuid::parse_str(id).is_ok_and(|u| u.to_string() == id),
            "接收请求无效"
        );
        let partial = self.inner.root.join("partials").join(format!("{id}.part"));
        // Share the lock with receive_file's offer check and writer registration.
        // No new writer can start between a decline and removing the partial.
        let busy = self.inner.receiving.lock().unwrap();
        ensure!(!busy.contains(id), "正在接收文件，请在传输停止后再清理");
        self.store()?.offer_set(id, approve, &partial)
    }
    pub fn local_file(&self, id: &str) -> Result<PathBuf> {
        let item = self
            .store()?
            .find_message(id)?
            .context("message not found")?;
        let path = PathBuf::from(item.local_file.context("message has no attachment")?);
        ensure!(path.is_file(), "the local attachment is missing");
        Ok(path)
    }
    pub async fn save_as(&self, id: &str, path: PathBuf) -> Result<()> {
        let source = self.local_file(id)?;
        tokio::task::spawn_blocking(move || copy_bounded(&source, &path)).await??;
        Ok(())
    }
    pub fn delete_message(&self, id: &str, delete_owned_file: bool) -> Result<()> {
        self.store()?.delete_message(id, |item| {
            if !delete_owned_file || !item.owned {
                return Ok(());
            }
            let Some(path) = item.local_file.map(PathBuf::from) else {
                return Ok(());
            };
            ensure!(
                path.starts_with(self.inner.root.join("files")),
                "managed path invalid"
            );
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(e)
                        .context("无法删除本地副本，记录已保留，请关闭占用文件的程序后重试")
                }
            }
            if let Some(dir) = path.parent() {
                let _ = fs::remove_dir(dir);
            }
            Ok(())
        })
    }
    pub async fn export_backup(&self, destination: PathBuf) -> Result<()> {
        let node = self.clone();
        tokio::task::spawn_blocking(move||->Result<()>{
            // Export to a new directory; identities/keys and external referenced files are deliberately excluded.
            let target_parent=fs::canonicalize(destination.parent().context("invalid backup path")?)?;
            ensure!(!target_parent.starts_with(fs::canonicalize(&node.inner.root)?),"backup must be outside the running application storage");
            fs::create_dir(&destination)?;
            let r=(||->Result<()>{
                let paths={let db=node.store()?;db.backup_db(&destination.join("history.sqlite"))?;db.backup_paths()?};
                fs::write(destination.join("manifest.json"),serde_json::to_vec_pretty(&serde_json::json!({"version":1,"deviceId":node.id(),"containsPrivateKey":false}))?)?;
                let files=destination.join("files");fs::create_dir(&files)?;
                let src=node.inner.root.join("files");
                for path in paths {
                    let relative=path.strip_prefix(&src)?;
                    ensure!(fs::symlink_metadata(&path)?.is_file(),"backup attachment is missing or invalid");
                    let to=files.join(relative);fs::create_dir_all(to.parent().context("backup path invalid")?)?;copy_bounded(&path,&to)?;
                } Ok(())
            })();
            if r.is_err(){let _=fs::remove_dir_all(&destination);}r
        }).await??;
        Ok(())
    }
    fn server_config(&self) -> Result<ServerConfig> {
        let certs = self.store()?.certs()?;
        ensure!(!certs.is_empty(), "no trusted devices");
        let mut roots = RootCertStore::empty();
        for cert in certs {
            roots.add(cert.into())?;
        }
        let verifier =
            WebPkiClientVerifier::builder_with_provider(Arc::new(roots), tls_provider()).build()?;
        let config = ServerConfig::builder_with_provider(tls_provider())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_client_cert_verifier(verifier)
            .with_single_cert(
                vec![self.inner.identity.certificate()],
                self.inner.identity.private_key(),
            )?;
        Ok(config)
    }
    fn client_config(&self, peer: &str) -> Result<ClientConfig> {
        let cert = self.store()?.cert(peer)?.context("unknown peer")?;
        let mut roots = RootCertStore::empty();
        roots.add(cert.into())?;
        let config = ClientConfig::builder_with_provider(tls_provider())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_root_certificates(roots)
            .with_client_auth_cert(
                vec![self.inner.identity.certificate()],
                self.inner.identity.private_key(),
            )?;
        Ok(config)
    }
    async fn serve(&self, listener: TcpListener) {
        // Pairing and trusted transport have separate budgets. The short peek
        // is bounded and does not consume either protocol's first byte.
        let preface_slots = Arc::new(Semaphore::new(16));
        let trusted_slots = Arc::new(Semaphore::new(8));
        let pairing_slots = Arc::new(Semaphore::new(1));
        let mut stop = self.inner.stop.subscribe();
        loop {
            if *stop.borrow() {
                return;
            }
            tokio::select! {
                _=stop.changed()=>{if *stop.borrow(){return}}
                accept=listener.accept()=>{if let Ok((stream,source))=accept{
                    if !local_ip(source.ip()){continue}
                    let Ok(preface)=preface_slots.clone().try_acquire_owned() else {continue};
                    let trusted=trusted_slots.clone();
                    let pairing=pairing_slots.clone();
                    let node=self.clone();tokio::spawn(async move{
                        let mut first=[0u8;1];
                        let route = timeout(Duration::from_secs(2), stream.peek(&mut first)).await;
                        drop(preface);
                        if !matches!(route, Ok(Ok(1))) { return; }
                        if first[0] == pairing::MAGIC[0] {
                            let Ok(_permit)=pairing.try_acquire_owned() else {return};
                            let _=node.accept_pairing(stream,source).await;
                        } else if first[0] == 0x16 {
                            let Ok(_permit)=trusted.try_acquire_owned() else {return};
                            let _=node.handle_connection(stream).await;
                        }
                    });
                }}
            }
        }
    }
    // A notice has no transfer authority. Use a separate authenticated
    // connection so an older peer ignoring its unknown frame can never
    // interfere with the durable, version-1 outbox delivery.
    fn notify_transfer(
        &self,
        m: Message,
        group: Option<GroupManifest>,
        peers: Vec<String>,
        phase: &'static str,
    ) {
        if m.sender != self.id() || m.validate_notice(phase).is_err() {
            return;
        }
        let revision = transfer_revision();
        let small = phase == "preparing" && m.file_size < 1024 * 1024;
        let id = m.id.clone();
        let conversation = if m.group_id.is_empty() {
            if peers.len() != 1 || group.is_some() {
                return;
            }
            peers[0].clone()
        } else {
            m.group_id.clone()
        };
        let mut frame = p::wrap(Payload::Notice(p::TransferNotice {
            message: Some(m),
            group: group.clone(),
            phase: phase.to_owned(),
        }));
        frame.revision = revision;
        let frame = Arc::new(frame);
        for peer in peers {
            let node = self.clone();
            let frame = frame.clone();
            let id = id.clone();
            let conversation = conversation.clone();
            let group = group.clone();
            self.inner.runtime.spawn(async move {
                // Avoid opening an extra connection if the formal offer can
                // already establish the receiver's card in the same UI tick.
                if small {
                    sleep(Duration::from_millis(80)).await;
                }
                let result = async {
                    let _permit = node.inner.notice_slots.acquire().await?;
                    if *node.inner.stop.borrow()
                        || !node.store()?.preview_active(&id, &peer, phase)?
                    {
                        return Ok::<(), anyhow::Error>(());
                    }
                    let mut io = node.connect_trusted(&peer).await?;
                    // A revoked peer, reassigned target, or obsolete notice
                    // must not receive a filename even after a valid TLS setup.
                    let (current, trusted) = node.recipients(&conversation)?;
                    if current != group
                        || !trusted.contains(&peer)
                        || !node.store()?.preview_active(&id, &peer, phase)?
                        || *node.inner.stop.borrow()
                    {
                        return Ok(());
                    }
                    p::write_frame(&mut io, &frame).await?;
                    io.shutdown().await?;
                    Ok(())
                };
                // Best effort only. A missed preview is replaced by the real
                // offer. A cancelled peer must not hold up the file worker.
                let _ = timeout(Duration::from_secs(5), result).await;
            });
        }
    }

    fn authorized_conversation(
        &self,
        m: &Message,
        group: Option<GroupManifest>,
        peer: &str,
    ) -> Result<Option<String>> {
        ensure!(
            m.sender == peer && self.store()?.cert(peer)?.is_some(),
            "sender does not match a trusted TLS identity"
        );
        if m.group_id.is_empty() {
            ensure!(group.is_none(), "unexpected group manifest");
            return Ok(Some(peer.to_owned()));
        }
        let g = group.context("group manifest required")?;
        ensure!(g.id == m.group_id, "group id mismatch");
        if self.accept_group(&g, peer).is_err() {
            return Ok(None);
        }
        Ok(Some(g.id))
    }
    async fn handle_connection(&self, stream: TcpStream) -> Result<()> {
        stream.set_nodelay(true)?;
        let acceptor = TlsAcceptor::from(Arc::new(self.server_config()?));
        let mut stream = timeout(Duration::from_secs(7), acceptor.accept(stream)).await??;
        let cert = stream
            .get_ref()
            .1
            .peer_certificates()
            .and_then(|c| c.first())
            .context("no peer certificate")?;
        let peer = fingerprint(cert.as_ref());
        ensure!(
            self.store()?
                .cert(&peer)?
                .is_some_and(|expected| expected == cert.as_ref()),
            "untrusted client fingerprint"
        );
        let env = p::read_frame(&mut stream).await?;
        let live = env.live;
        let revision = env.revision;
        ensure!(revision <= i64::MAX as u64, "invalid revision");
        match env.payload.context("empty payload")? {
            Payload::GroupInvite(g) => {
                match self.accept_group(&g, &peer) {
                    Ok(()) => p::write_frame(&mut stream, &p::ack(p::ACK_DONE, 0, "")).await?,
                    Err(_) => {
                        p::write_frame(
                            &mut stream,
                            &p::ack(
                                p::ACK_PENDING,
                                0,
                                "group membership unavailable; pair every member",
                            ),
                        )
                        .await?
                    }
                };
            }
            Payload::Notice(notice) => {
                let m = notice.message.context("missing notice metadata")?;
                m.validate_notice(&notice.phase)?;
                ensure!(revision > 0, "missing notice revision");
                if let Some(chat) = self.authorized_conversation(&m, notice.group, &peer)? {
                    self.store()?
                        .preview_in(&m, &chat, &notice.phase, revision)?;
                }
            }
            Payload::Delivery(delivery) => {
                let m = delivery.message.context("missing message")?;
                m.validate()?;
                let Some(conversation) = self.authorized_conversation(&m, delivery.group, &peer)?
                else {
                    p::write_frame(
                        &mut stream,
                        &p::ack(
                            p::ACK_PENDING,
                            0,
                            "group membership unavailable; pair every member",
                        ),
                    )
                    .await?;
                    return Ok(());
                };
                if self.store()?.existing(&m, &conversation)? {
                    p::write_frame(
                        &mut stream,
                        &p::file_ack(p::ACK_DONE, m.file_size, "", live),
                    )
                    .await?;
                    return Ok(());
                }
                if !m.is_file() {
                    self.store()?.put_incoming(&m, &conversation, None)?;
                    p::write_frame(&mut stream, &p::ack(p::ACK_DONE, 0, "")).await?;
                } else {
                    self.receive_file(&mut stream, &m, &conversation, live, revision)
                        .await?;
                }
            }
            _ => bail!("unexpected first frame"),
        }
        Ok(())
    }
    async fn receive_file<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
        &self,
        io: &mut T,
        m: &Message,
        conversation: &str,
        live: bool,
        revision: u64,
    ) -> Result<()> {
        let setting = self.store()?.settings()?;
        if m.file_size > setting.max_receive_bytes {
            self.store()?
                .preview_in(m, conversation, "rejected", revision)?;
            p::write_frame(
                io,
                &p::file_ack(p::ACK_REJECTED, 0, "file exceeds receiver size limit", live),
            )
            .await?;
            return Ok(());
        }
        let status = {
            let mut busy = self.inner.receiving.lock().unwrap();
            // A duplicate TLS request must not reset the original writer's
            // state to "approved" or replace its active revision.
            ensure!(!busy.contains(&m.id), "transfer already active");
            let status = self.store()?.offer(m, setting.auto_receive, revision)?;
            if status == "approved" {
                busy.insert(m.id.clone());
            }
            status
        };
        if status == "pending" {
            p::write_frame(
                io,
                &p::file_ack(p::ACK_PENDING, 0, "awaiting receiver approval", live),
            )
            .await?;
            return Ok(());
        }
        if status == "declined" {
            p::write_frame(
                io,
                &p::file_ack(p::ACK_REJECTED, 0, "receiver declined", live),
            )
            .await?;
            return Ok(());
        }
        ensure!(status == "approved", "invalid offer state");
        let _guard = ReceivingGuard {
            node: self.clone(),
            id: m.id.clone(),
        };
        let result = self.receive_approved(io, m, conversation, live).await;
        if let Err(error) = &result {
            let interrupted = *self.inner.stop.borrow()
                || error.is::<tokio::time::error::Elapsed>()
                || error.downcast_ref::<std::io::Error>().is_some_and(|err| {
                    use std::io::ErrorKind::*;
                    matches!(
                        err.kind(),
                        ConnectionReset
                            | ConnectionAborted
                            | UnexpectedEof
                            | TimedOut
                            | BrokenPipe
                            | NotConnected
                    )
                });
            let (phase, reason) = if interrupted {
                ("interrupted", "连接已中断，等待续传")
            } else {
                ("failed", "接收未完成，请检查文件和存储空间")
            };
            // Only active receives can transition here. Late errors (e.g. a
            // lost final acknowledgement) cannot undo a completed receipt.
            let _ = self.store()?.incoming_state(&m.id, phase, None, reason);
        }
        result
    }

    async fn receive_approved<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
        &self,
        io: &mut T,
        m: &Message,
        conversation: &str,
        live: bool,
    ) -> Result<()> {
        let partial = self
            .inner
            .root
            .join("partials")
            .join(format!("{}.part", m.id));
        let dest_dir = self.inner.root.join("files").join(&m.id);
        let dest = dest_dir.join(&m.filename);
        if dest.exists() {
            self.store()?.incoming_state(&m.id, "verifying", None, "")?;
            let path = dest.clone();
            let (size, hash) = tokio::task::spawn_blocking(move || hash_file(&path)).await??;
            ensure!(
                size == m.file_size && hash == m.file_hash,
                "existing stored file differs"
            );
            self.store()?.put_incoming(m, conversation, dest.to_str())?;
            p::write_frame(io, &p::ack(p::ACK_DONE, size, "")).await?;
            return Ok(());
        }
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&partial)
            .await?;
        let mut offset = file.metadata().await?.len();
        if offset > m.file_size {
            file.set_len(0).await?;
            offset = 0;
        }
        let available = fs2::available_space(&self.inner.root)?;
        if m.file_size - offset > available.saturating_sub(128 * 1024 * 1024) {
            self.store()?
                .incoming_state(&m.id, "interrupted", Some(offset), "可用存储空间不足")?;
            p::write_frame(
                io,
                &p::file_ack(
                    p::ACK_PENDING,
                    offset,
                    "receiver disk space insufficient",
                    live,
                ),
            )
            .await?;
            return Ok(());
        }
        file.seek(std::io::SeekFrom::Start(offset)).await?;
        self.store()?
            .incoming_state(&m.id, "receiving", Some(offset), "")?;
        p::write_frame(io, &p::file_ack(p::ACK_READY, offset, "", live)).await?;
        let mut last_report = Instant::now();
        let mut last_sync = offset;
        while offset < m.file_size {
            if *self.inner.stop.borrow() {
                bail!("node stopped")
            }
            ensure!(
                self.store()?.cert(&m.sender)?.is_some(),
                "sender trust revoked"
            );
            let frame = match p::read_frame(io).await {
                Ok(frame) => frame,
                Err(err) => {
                    // A stopped peer closes the stream before the next 150 ms
                    // tick. Preserve the verified write offset for the UI.
                    file.flush().await?;
                    self.store()?.progress_in(&m.id, offset)?;
                    return Err(err);
                }
            };
            let checkpoint = live && frame.live;
            let Some(Payload::Chunk(chunk)) = frame.payload else {
                bail!("expected file chunk")
            };
            let len = chunk.data.len() as u64;
            ensure!(
                chunk.offset == offset
                    && len > 0
                    && len <= p::CHUNK as u64
                    && len <= m.file_size - offset,
                "invalid chunk range"
            );
            ensure!(
                fs2::available_space(&self.inner.root)?.saturating_sub(128 * 1024 * 1024) >= len,
                "disk space safety reserve reached"
            );
            file.write_all(&chunk.data).await?;
            offset += len;
            if offset - last_sync >= 8 * 1024 * 1024 {
                file.sync_data().await?;
                last_sync = offset;
            }
            if offset == m.file_size
                || checkpoint
                || last_report.elapsed() >= Duration::from_millis(150)
            {
                // Tokio File writes may still be pending. Do not publish
                // "written" until the OS has actually accepted this prefix.
                file.flush().await?;
                self.store()?.progress_in(&m.id, offset)?;
                last_report = Instant::now();
            }
            if checkpoint && offset < m.file_size {
                p::write_frame(io, &p::file_ack(p::ACK_WRITTEN, offset, "", true)).await?;
            }
        }
        file.sync_all().await?;
        drop(file);
        ensure!(
            self.store()?.cert(&m.sender)?.is_some(),
            "sender trust revoked"
        );
        self.store()?
            .incoming_state(&m.id, "verifying", Some(offset), "")?;
        let path = partial.clone();
        let mut hashing = tokio::task::spawn_blocking(move || hash_file(&path));
        // Keep large-file hashing distinguishable from network stalls. No
        // extra receipt frame for typical inline images and tiny files.
        let mut heartbeat = live && m.file_size >= p::CHUNK as u64;
        let (_, hash) = loop {
            if !heartbeat {
                break hashing.await??;
            }
            let frame = p::file_ack(p::ACK_VERIFYING, offset, "", true);
            heartbeat = p::write_frame(io, &frame).await.is_ok();
            if let Ok(result) = timeout(Duration::from_secs(8), &mut hashing).await {
                break result??;
            }
        };
        ensure!(
            self.store()?.cert(&m.sender)?.is_some(),
            "sender trust revoked"
        );
        if hash != m.file_hash {
            self.store()?.reject_corrupt(&m.id, &partial)?;
            p::write_frame(
                io,
                &p::ack(p::ACK_REJECTED, 0, "content hash mismatch; retry manually"),
            )
            .await?;
            return Ok(());
        }
        tokio::fs::create_dir_all(&dest_dir).await?;
        tokio::fs::rename(&partial, &dest).await?;
        self.store()?.put_incoming(m, conversation, dest.to_str())?;
        p::write_frame(io, &p::ack(p::ACK_DONE, offset, "")).await?;
        Ok(())
    }
    async fn run_outbox(&self) {
        let mut stop = self.inner.stop.subscribe();
        loop {
            if *stop.borrow() {
                return;
            }
            let q = self.store().and_then(|db| db.next());
            if let Ok(Some(q)) = q {
                let outcome = self.deliver(&q).await;
                if let Ok(db) = self.store() {
                    match outcome {
                        Ok(a) if a.status == p::ACK_DONE => {
                            let _ = db.finish(&q, "sent", "");
                        }
                        Ok(a) if a.status == p::ACK_REJECTED => {
                            let _ = db.finish(&q, "rejected", &a.detail);
                        }
                        Ok(a) => {
                            let _ = db.finish(&q, "queued", &a.detail);
                        }
                        Err(err) => {
                            let _ = db.finish(&q, "queued", &err.to_string());
                        }
                    }
                }
            } else {
                tokio::select! {
                    _=stop.changed()=>{},
                    _=self.inner.outbound_ready.notified()=>{},
                    _=sleep(Duration::from_millis(900))=>{}
                }
            }
        }
    }
    async fn connect_trusted(
        &self,
        id: &str,
    ) -> Result<tokio_rustls::client::TlsStream<TcpStream>> {
        let (address, config) = {
            let peer = self.store()?.peer(id)?.context("peer not trusted")?;
            let address: SocketAddr = peer.address.parse()?;
            ensure!(local_ip(address.ip()), "refusing nonlocal peer");
            (address, self.client_config(id)?)
        };
        let tcp = match timeout(Duration::from_secs(3), TcpStream::connect(address)).await {
            Ok(Ok(s)) => s,
            _ => {
                // Discovery hints alone never confer trust. TLS still pins the manually compared certificate.
                let hint = self
                    .discoveries()
                    .into_iter()
                    .find(|d| d.id == id)
                    .context("peer offline")?;
                timeout(
                    Duration::from_secs(3),
                    TcpStream::connect(parse_address(&hint.address, hint.port)?),
                )
                .await??
            }
        };
        tcp.set_nodelay(true)?;
        let connector = TlsConnector::from(Arc::new(config));
        let io = timeout(
            Duration::from_secs(7),
            connector.connect(ServerName::try_from("lanpeer.local")?, tcp),
        )
        .await??;
        let cert = io
            .get_ref()
            .1
            .peer_certificates()
            .and_then(|c| c.first())
            .context("peer certificate unavailable")?;
        ensure!(
            fingerprint(cert.as_ref()) == id
                && self.store()?.cert(id)?.as_deref() == Some(cert.as_ref()),
            "server certificate fingerprint mismatch"
        );
        Ok(io)
    }
    async fn deliver(&self, q: &Queued) -> Result<Ack> {
        let mut io = self.connect_trusted(&q.peer).await?;
        // Populate optional fields at send time (including queued envelopes
        // persisted by an older release). The canonical payload never changes.
        let file = match &q.envelope.payload {
            Some(Payload::Delivery(d)) => d.message.as_ref().filter(|m| m.is_file()),
            _ => None,
        };
        let mut request = q.envelope.clone();
        if file.is_some() {
            request.live = true;
            request.revision = transfer_revision();
        }
        ensure!(
            self.store()?.is_sending(&q.id, &q.peer)?,
            "transfer stopped"
        );
        p::write_frame(&mut io, &request).await?;
        let (first, advertised) = read_ack(&mut io).await?;
        ensure!(
            [p::ACK_READY, p::ACK_DONE, p::ACK_PENDING, p::ACK_REJECTED].contains(&first.status),
            "unexpected first response"
        );
        if first.status != p::ACK_READY {
            let expected = file.map(|m| m.file_size).unwrap_or(0);
            ensure!(first.offset <= expected, "invalid acknowledgement offset");
            if first.status == p::ACK_DONE {
                ensure!(first.offset == expected, "acknowledged length mismatch");
            } else if file.is_some() && first.status == p::ACK_PENDING {
                if first.detail == "awaiting receiver approval" {
                    self.store()?.outgoing_state(
                        &q.id,
                        &q.peer,
                        "waiting",
                        None,
                        Some(advertised),
                    )?;
                } else if first.detail == "receiver disk space insufficient" {
                    self.store()?.outgoing_state(
                        &q.id,
                        &q.peer,
                        "interrupted",
                        Some(first.offset),
                        Some(advertised),
                    )?;
                }
            }
            return Ok(first);
        }
        let m = file.context("unexpected ready response")?;
        ensure!(
            first.offset <= m.file_size,
            "receiver requested invalid resume offset"
        );
        let live = request.live && advertised;
        let path = q.path.as_ref().context("outgoing file unavailable")?;
        let mut file = tokio::fs::File::open(path).await?;
        ensure!(
            file.metadata().await?.len() == m.file_size,
            "outgoing file size changed"
        );
        let mut offset = first.offset;
        file.seek(std::io::SeekFrom::Start(offset)).await?;
        ensure!(
            self.store()?.progress_out(&q.id, &q.peer, offset)?,
            "transfer stopped"
        );
        self.store()?
            .outgoing_state(&q.id, &q.peer, "sending", Some(offset), Some(live))?;
        let mut buf = vec![0u8; p::CHUNK];
        let mut last_report = Instant::now();
        let mut last_receipt = last_report;
        let mut had_receipt = false;
        while offset < m.file_size {
            if *self.inner.stop.borrow() {
                bail!("node stopped")
            }
            // Check cancellation/pause each chunk, but persist progress at ~6 Hz.
            if !self.store()?.is_sending(&q.id, &q.peer)? {
                self.store()?.checkpoint_out(&q.id, &q.peer, offset)?;
                bail!("transfer stopped")
            }
            let len = ((m.file_size - offset).min(p::CHUNK as u64)) as usize;
            file.read_exact(&mut buf[..len]).await?;
            let next = offset + len as u64;
            let checkpoint = live
                && next < m.file_size
                && (last_receipt.elapsed() >= Duration::from_millis(200)
                    || (!had_receipt && next - first.offset >= 1024 * 1024));
            let mut frame = p::wrap(Payload::Chunk(FileChunk {
                offset,
                data: buf[..len].to_vec(),
            }));
            frame.live = checkpoint;
            p::write_frame(&mut io, &frame).await?;
            offset = next;
            if checkpoint
                || last_report.elapsed() >= Duration::from_millis(150)
                || offset == m.file_size
            {
                if !self.store()?.progress_out(&q.id, &q.peer, offset)? {
                    self.store()?.checkpoint_out(&q.id, &q.peer, offset)?;
                }
                last_report = Instant::now();
            }
            if checkpoint {
                let (ack, supported) = read_ack(&mut io).await?;
                ensure!(
                    supported && ack.status == p::ACK_WRITTEN && ack.offset == offset,
                    "invalid write receipt"
                );
                self.store()?.outgoing_state(
                    &q.id,
                    &q.peer,
                    "sending",
                    Some(offset),
                    Some(true),
                )?;
                had_receipt = true;
                last_receipt = Instant::now();
            }
        }
        self.store()?
            .outgoing_state(&q.id, &q.peer, "confirming", None, Some(live))?;
        let mut verifying = false;
        loop {
            let (ack, supported) = read_ack(&mut io).await?;
            if ack.status == p::ACK_VERIFYING {
                ensure!(
                    live && supported && ack.offset == m.file_size,
                    "invalid verification receipt"
                );
                if !verifying {
                    self.store()?.outgoing_state(
                        &q.id,
                        &q.peer,
                        "verifying",
                        Some(ack.offset),
                        Some(true),
                    )?;
                    verifying = true;
                }
                continue;
            }
            ensure!(
                [p::ACK_DONE, p::ACK_REJECTED, p::ACK_PENDING].contains(&ack.status)
                    && ack.offset <= m.file_size
                    && (ack.status != p::ACK_DONE || ack.offset == m.file_size),
                "invalid final acknowledgement"
            );
            return Ok(ack);
        }
    }
}
// Monotonic even for multiple actions in the same millisecond; wall time
// preserves ordering across normal restarts. Never interpret peer timestamps
// as local wall time or use this marker to grant trust.
fn transfer_revision() -> u64 {
    static LAST: Mutex<u64> = Mutex::new(0);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    *last = (store::now().max(1) as u64 * 1000).max(last.saturating_add(1));
    *last
}
struct ReceivingGuard {
    node: Node,
    id: String,
}
impl Drop for ReceivingGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = self.node.inner.receiving.lock() {
            map.remove(&self.id);
        }
    }
}
async fn read_ack<T: tokio::io::AsyncRead + Unpin>(stream: &mut T) -> Result<(Ack, bool)> {
    let e = p::read_frame(stream).await?;
    if let Some(Payload::Ack(a)) = e.payload {
        ensure!(
            [
                p::ACK_READY,
                p::ACK_DONE,
                p::ACK_PENDING,
                p::ACK_REJECTED,
                p::ACK_WRITTEN,
                p::ACK_VERIFYING
            ]
            .contains(&a.status)
                && a.detail.len() <= 512,
            "invalid ack"
        );
        Ok((a, e.live))
    } else {
        bail!("expected delivery acknowledgement")
    }
}
fn hash_file(path: &Path) -> Result<(u64, String)> {
    let mut file = fs::File::open(path)?;
    ensure!(file.metadata()?.is_file(), "not a regular file");
    let mut h = blake3::Hasher::new();
    let mut buf = [0u8; 256 * 1024];
    let mut size = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        ensure!(size <= p::MAX_FILE, "file size exceeds hard limit");
        h.update(&buf[..n]);
    }
    Ok((size, h.finalize().to_hex().to_string()))
}
fn copy_bounded(path: &Path, to: &Path) -> Result<()> {
    let mut source = fs::File::open(path)?;
    let meta = source.metadata()?;
    ensure!(meta.is_file() && meta.len() <= p::MAX_FILE, "invalid file");
    let mut dest = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(to)?;
    let r = (|| {
        let copied = std::io::copy(&mut source.by_ref().take(p::MAX_FILE + 1), &mut dest)?;
        ensure!(copied <= p::MAX_FILE, "file exceeds hard limit");
        dest.sync_all()?;
        Ok(())
    })();
    if r.is_err() {
        drop(dest);
        let _ = fs::remove_file(to);
    }
    r
}
fn archive_folder(root: &Path, to: &Path) -> Result<()> {
    let root = fs::canonicalize(root)?;
    let parent = to.parent().context("invalid archive path")?;
    ensure!(
        !fs::canonicalize(parent)?.starts_with(&root),
        "cannot archive a folder containing the application storage"
    );
    let mut zip = zip::ZipWriter::new(
        fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .read(true)
            .open(to)?,
    );
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .large_file(true);
    let mut total = 0u64;
    let mut count = 0usize;
    for entry in walkdir::WalkDir::new(&root)
        .follow_links(false)
        .min_depth(1)
    {
        let e = entry?;
        ensure!(
            !e.file_type().is_symlink(),
            "folders with symbolic links are unsupported"
        );
        count += 1;
        ensure!(count <= 100_000, "too many folder entries");
        let mut parts = Vec::new();
        for part in e.path().strip_prefix(&root)?.components() {
            let part = part.as_os_str().to_str().context("non UTF-8 path")?;
            ensure!(p::safe_filename(part), "nonportable folder entry");
            parts.push(part);
        }
        let name = parts.join("/");
        if e.file_type().is_dir() {
            zip.add_directory(format!("{name}/"), options)?;
        } else if e.file_type().is_file() {
            let mut f = fs::File::open(e.path())?;
            let rest = p::MAX_FILE.saturating_sub(total);
            ensure!(
                f.metadata()?.len() <= rest,
                "folder size exceeds hard limit"
            );
            zip.start_file(name, options)?;
            let n = std::io::copy(&mut f.by_ref().take(rest + 1), &mut zip)?;
            total = total.checked_add(n).context("size overflow")?;
            ensure!(total <= p::MAX_FILE, "folder size exceeds hard limit");
        } else {
            bail!("folder contains nonregular item")
        }
    }
    zip.finish()?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod deletion_tests {
    use super::*;

    #[tokio::test]
    async fn failed_unlink_keeps_history_search_and_queue_for_retry() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let config = Config {
            bind: SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0),
            discovery: false,
        };
        let a = Node::start(scratch.path().join("sender"), config.clone()).await?;
        let b = Node::start(scratch.path().join("receiver"), config).await?;
        a.confirm_pair(&b.pair_code()?, "127.0.0.1", b.id())?;
        // Keep this fixture pending: only A knows B.
        let source = scratch.path().join("example.txt");
        fs::write(&source, b"example")?;
        let id = a.send_file(b.id(), source.clone(), true).await?;
        let copy = a.local_file(&id)?;
        assert!(a.delete_message(&id, true).is_err());
        assert_eq!(fs::read(&copy)?, b"example");
        a.control_transfer(&id, b.id(), "cancel")?;

        // Windows denies unlink while held without FILE_SHARE_DELETE.
        // Elsewhere, a directory at the same path forces a portable I/O error.
        #[cfg(windows)]
        let lock = {
            use std::os::windows::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&copy)?
        };
        #[cfg(not(windows))]
        {
            fs::rename(&copy, copy.with_extension("saved"))?;
            fs::create_dir(&copy)?;
        }
        assert!(a.delete_message(&id, true).is_err());
        let rows = a.history(b.id(), None, 10, "example")?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].message.id, id);
        assert_eq!(rows[0].cancelled, 1);
        assert_eq!(a.snapshot()?.outbox.len(), 1);
        #[cfg(windows)]
        drop(lock);
        #[cfg(not(windows))]
        {
            fs::remove_dir(&copy)?;
            fs::rename(copy.with_extension("saved"), &copy)?;
        }
        a.delete_message(&id, true)?;
        assert!(!copy.exists());
        assert!(a.history(b.id(), None, 10, "example")?.is_empty());
        assert!(a.snapshot()?.outbox.is_empty());

        let linked = a.send_file(b.id(), source.clone(), false).await?;
        a.control_transfer(&linked, b.id(), "cancel")?;
        a.delete_message(&linked, true)?;
        assert_eq!(fs::read(&source)?, b"example");
        let kept = a.send_file(b.id(), source.clone(), true).await?;
        let retained = a.local_file(&kept)?;
        a.control_transfer(&kept, b.id(), "cancel")?;
        a.delete_message(&kept, false)?;
        assert_eq!(fs::read(retained)?, b"example");
        a.stop();
        b.stop();
        Ok(())
    }
}
