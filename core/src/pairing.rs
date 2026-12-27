//! Pairing is a separate, bounded protocol branch on the existing local TCP listener.
//! The preflight card is not trust: both sides prove possession of the exact card
//! certificate in TLS 1.3, then compare a fresh short authentication string (SAS).
//! SAS derives from the RFC 8446 TLS exporter and ordered commit/reveal nonces,
//! with the exact two cards bound into the exporter context. No six-digit code
//! is transmitted or used as a password/key. Both local and remote explicit votes
//! must be observed before any peer trust can be written.
use crate::{
    identity::{fingerprint, parse_pair_code, Identity, PairCard},
    store::{now, Peer},
};
use anyhow::{anyhow, ensure, Context, Result};
use ring::{digest, hmac, rand::{SecureRandom, SystemRandom}};
use rustls::{pki_types::ServerName, server::WebPkiClientVerifier, ClientConfig, RootCertStore, ServerConfig};
use serde::Serialize;
use std::{collections::HashMap, net::{IpAddr, SocketAddr}, sync::{Arc, Mutex}, time::{Duration, Instant}};
use tokio::{io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt}, net::TcpStream, sync::watch};
use tokio_rustls::{TlsAcceptor, TlsConnector};
use uuid::Uuid;

pub(crate) const MAGIC: &[u8; 8] = b"LPPAIR1\n";
pub(crate) const SESSION_TTL: Duration = Duration::from_secs(90);
pub(crate) const HANDSHAKE_TTL: Duration = Duration::from_secs(10);
const COOLDOWN: Duration = Duration::from_secs(10);
const GLOBAL_COOLDOWN: Duration = Duration::from_secs(3);
const ALPN: &[u8] = b"lanpeer-pair-v1";
const MAX_CARD: usize = 8192;
const EXPORTER_LABEL: &[u8] = b"EXPORTER-LanPeer-pair-v1";

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairSession {
    pub id: String,
    pub peer_id: String,
    pub peer_name: String,
    pub address: String,
    pub incoming: bool,
    pub status: &'static str,
    pub code: Option<String>,
    pub error: Option<String>,
    pub expires_at: i64,
}
impl std::fmt::Debug for PairSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairSession").field("id", &self.id).field("peer_id", &self.peer_id)
            .field("incoming", &self.incoming).field("status", &self.status)
            .field("has_code", &self.code.is_some()).field("error", &self.error).finish()
    }
}
impl PairSession {
    fn active(&self) -> bool { matches!(self.status, "connecting" | "compare" | "waiting") }
}
struct Entry {
    session: PairSession,
    decision: watch::Sender<Option<bool>>,
    created: Instant,
}
#[derive(Default)]
struct Book {
    entries: Vec<Entry>,
    sources: HashMap<IpAddr, Instant>,
    peers: HashMap<String, Instant>,
    last: Option<Instant>,
}
#[derive(Default)]
pub(crate) struct PairingBook(Mutex<Book>);
impl PairingBook {
    pub(crate) fn begin(&self, expected_id: String, source: SocketAddr, incoming: bool) -> Result<(PairSession, watch::Receiver<Option<bool>>)> {
        let mut b = self.0.lock().map_err(|_| anyhow!("配对状态不可用"))?;
        b.entries.retain(|e| e.session.active() || e.created.elapsed() < Duration::from_secs(180));
        b.sources.retain(|_, t| t.elapsed() < COOLDOWN);
        b.peers.retain(|_, t| t.elapsed() < COOLDOWN);
        ensure!(!b.entries.iter().any(|e| e.session.active()), "已有一个配对请求，请先完成或取消");
        ensure!(b.last.map_or(true, |t| t.elapsed() >= GLOBAL_COOLDOWN), "配对操作过于频繁，请稍后重试");
        ensure!(!b.sources.contains_key(&source.ip()) && (expected_id.is_empty() || !b.peers.contains_key(&expected_id)), "请等待十秒后再尝试配对");
        let created = Instant::now();
        b.last = Some(created);
        b.sources.insert(source.ip(), created);
        // Bound retained state independently from connection and timing limits.
        if b.entries.len() >= 16 { b.entries.remove(0); }
        let session = PairSession { id: Uuid::new_v4().to_string(), peer_id: expected_id, peer_name: String::new(), address: source.to_string(), incoming, status: "connecting", code: None, error: None, expires_at: now().saturating_add(SESSION_TTL.as_millis() as i64) };
        let (decision, rx) = watch::channel(None);
        b.entries.push(Entry { session: session.clone(), decision, created });
        Ok((session, rx))
    }
    pub(crate) fn sessions(&self) -> Vec<PairSession> {
        self.0.lock().map(|b| b.entries.iter().filter(|e| e.session.active() || e.created.elapsed() < Duration::from_secs(180)).map(|e| e.session.clone()).collect()).unwrap_or_default()
    }
    pub(crate) fn compare(&self, id: &str, peer: &Peer, code: String) -> Result<()> {
        let mut b = self.0.lock().map_err(|_| anyhow!("配对状态不可用"))?;
        b.peers.retain(|_, t| t.elapsed() < COOLDOWN);
        ensure!(!b.peers.contains_key(&peer.id), "此设备配对操作过于频繁，请稍后重试");
        let entry = b.entries.iter_mut().find(|e| e.session.id == id).context("配对请求不存在")?;
        ensure!(entry.session.status == "connecting" && entry.created.elapsed() < SESSION_TTL, "配对已取消或超时");
        ensure!(entry.session.peer_id.is_empty() || entry.session.peer_id == peer.id, "设备身份已改变，请重新扫描");
        entry.session.peer_id = peer.id.clone();
        entry.session.peer_name = peer.name.clone();
        entry.session.address = peer.address.clone();
        entry.session.code = Some(code);
        entry.session.status = "compare";
        b.peers.insert(peer.id.clone(), Instant::now());
        Ok(())
    }
    pub(crate) fn decide(&self, id: &str, accept: bool) -> Result<()> {
        let mut b = self.0.lock().map_err(|_| anyhow!("配对状态不可用"))?;
        let entry = b.entries.iter_mut().find(|e| e.session.id == id).context("配对请求不存在")?;
        ensure!(entry.created.elapsed() < SESSION_TTL, "配对已超时");
        if accept {
            ensure!(entry.session.status == "compare", "仅能确认正在显示配对码的请求");
            entry.session.status = "waiting";
        } else {
            // Once a positive vote has been made it is final. Remote may already
            // have observed both decisions, so do not offer a misleading undo.
            ensure!(matches!(entry.session.status, "connecting" | "compare"), "该请求已确认或结束");
            entry.session.status = "rejected";
            entry.session.code = None;
        }
        entry.decision.send_replace(Some(accept));
        Ok(())
    }
    /// Keep durable trust persistence ordered with any explicit revocation.
    /// A revoke before the commit rejects this session; a revoke after it removes
    /// the just-saved trust, and neither ordering can silently re-grant trust.
    pub(crate) fn persist_if_waiting(&self, id: &str, save: impl FnOnce() -> Result<()>) -> Result<()> {
        let b = self.0.lock().map_err(|_| anyhow!("配对状态不可用"))?;
        let entry = b.entries.iter().find(|e| e.session.id == id).context("配对请求不存在")?;
        ensure!(entry.session.status == "waiting" && entry.created.elapsed() < SESSION_TTL, "配对已被撤销或超时");
        save()
    }
    pub(crate) fn revoke_with(&self, peer_id: &str, revoke: impl FnOnce() -> Result<()>) -> Result<()> {
        let mut b = self.0.lock().map_err(|_| anyhow!("配对状态不可用"))?;
        revoke()?;
        for e in &mut b.entries {
            if e.session.active() && (e.session.peer_id == peer_id || (e.session.incoming && e.session.peer_id.is_empty())) {
                e.session.status = "rejected";
                e.session.error = Some("已撤销此设备的信任".into());
                e.session.code = None;
                e.decision.send_replace(Some(false));
            }
        }
        Ok(())
    }
    pub(crate) fn finish(&self, id: &str, status: &'static str, error: Option<String>) {
        if let Ok(mut b) = self.0.lock() {
            if let Some(e) = b.entries.iter_mut().find(|e| e.session.id == id) {
                if e.session.active() {
                    e.session.status = status;
                    e.session.error = error;
                    e.session.code = None;
                }
            }
        }
    }
}

pub(crate) struct Remote {
    pub peer: Peer,
    pub cert: Vec<u8>,
}
fn remote(card_text: &str, source: SocketAddr, own_id: &str, expected: &str, expected_port: Option<u16>) -> Result<Remote> {
    let (card, cert) = parse_pair_code(card_text).context("对方设备身份无效")?;
    let PairCard { id, name, port, .. } = card;
    ensure!(id != own_id, "不能连接到本机");
    ensure!(expected.is_empty() || id == expected, "对方身份与扫描结果不同，请重新扫描");
    ensure!(expected_port.map_or(true, |p| p == port), "对方端口已经变化，请重新扫描");
    Ok(Remote { peer: Peer { id, name, address: SocketAddr::new(source.ip(), port).to_string(), trusted: true }, cert })
}
async fn write_card(io: &mut TcpStream, card: &str) -> Result<()> {
    ensure!(!card.is_empty() && card.len() <= MAX_CARD, "本机身份卡过长");
    io.write_u16(card.len() as u16).await?;
    io.write_all(card.as_bytes()).await?;
    io.flush().await?;
    Ok(())
}
async fn read_card(io: &mut TcpStream) -> Result<String> {
    let len = io.read_u16().await? as usize;
    ensure!(len > 0 && len <= MAX_CARD, "身份卡长度无效");
    let mut bytes = vec![0; len];
    io.read_exact(&mut bytes).await?;
    Ok(String::from_utf8(bytes).context("身份卡格式无效")?)
}
#[allow(deprecated)]
fn provider() -> Arc<rustls::crypto::CryptoProvider> { Arc::new(rustls::crypto::ring::default_provider()) }
fn roots(cert: &[u8]) -> Result<RootCertStore> {
    let mut roots = RootCertStore::empty();
    roots.add(cert.to_vec().into()).context("对方证书无效")?;
    Ok(roots)
}
fn client_config(identity: &Identity, remote: &Remote) -> Result<ClientConfig> {
    let mut config = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots(&remote.cert)?)
        .with_client_auth_cert(vec![identity.certificate()], identity.private_key())?;
    config.alpn_protocols = vec![ALPN.to_vec()];
    config.resumption = rustls::client::Resumption::disabled();
    Ok(config)
}
fn server_config(identity: &Identity, remote: &Remote) -> Result<ServerConfig> {
    let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots(&remote.cert)?), provider()).build()?;
    let mut config = ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(verifier)
        .with_single_cert(vec![identity.certificate()], identity.private_key())?;
    config.alpn_protocols = vec![ALPN.to_vec()];
    config.send_tls13_tickets = 0;
    Ok(config)
}
fn transcript(first: &str, second: &str) -> [u8; 32] {
    let mut h = digest::Context::new(&digest::SHA256);
    h.update(b"LanPeer Pairing transcript v1\0");
    for card in [first, second] {
        h.update(&(card.len() as u32).to_be_bytes());
        h.update(card.as_bytes());
    }
    h.finish().as_ref().try_into().expect("SHA-256 length")
}
fn binding_commit(key: &hmac::Key, role: u8, nonce: &[u8; 32]) -> hmac::Tag {
    let mut ctx = hmac::Context::with_key(key);
    ctx.update(b"LanPeer pairing commitment v1\0");
    ctx.update(&[role]);
    ctx.update(nonce);
    ctx.sign()
}
fn check_commit(key: &hmac::Key, role: u8, nonce: &[u8; 32], commitment: &[u8; 32]) -> Result<()> {
    let mut message = b"LanPeer pairing commitment v1\0".to_vec();
    message.push(role);
    message.extend_from_slice(nonce);
    hmac::verify(key, &message, commitment).map_err(|_| anyhow!("配对握手验证失败，请重试"))
}
fn sas(key: &hmac::Key, client_nonce: &[u8; 32], server_nonce: &[u8; 32]) -> String {
    let mut ctx = hmac::Context::with_key(key);
    ctx.update(b"LanPeer pairing SAS v1\0");
    ctx.update(client_nonce);
    ctx.update(server_nonce);
    let tag = ctx.sign();
    // 128 bits before reduction keeps decimal bias negligible (< 3e-33).
    let n = u128::from_be_bytes(tag.as_ref()[..16].try_into().expect("HMAC-SHA256 length"));
    format!("{:06}", n % 1_000_000)
}
async fn compare_code<T: AsyncRead + AsyncWrite + Unpin>(io: &mut T, exporter: [u8; 32], client: bool) -> Result<String> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, &exporter);
    let mut nonce = [0; 32];
    SystemRandom::new().fill(&mut nonce).map_err(|_| anyhow!("安全随机数不可用"))?;
    let role = if client { 0 } else { 1 };
    let commit = binding_commit(&key, role, &nonce);
    let mut remote_commit = [0; 32];
    let mut remote_nonce = [0; 32];
    // Both commitments must be exchanged before either nonce is revealed.
    io.write_all(commit.as_ref()).await?;
    io.flush().await?;
    io.read_exact(&mut remote_commit).await?;
    io.write_all(&nonce).await?;
    io.flush().await?;
    io.read_exact(&mut remote_nonce).await?;
    check_commit(&key, 1-role, &remote_nonce, &remote_commit)?;
    Ok(if client { sas(&key, &nonce, &remote_nonce) } else { sas(&key, &remote_nonce, &nonce) })
}
fn check_leaf(certificates: Option<&[rustls::pki_types::CertificateDer<'_>]>, alpn: Option<&[u8]>, remote: &Remote) -> Result<()> {
    ensure!(alpn == Some(ALPN), "对方不支持安全配对协议");
    let leaf = certificates.and_then(|c| c.first()).context("对方未证明设备身份")?;
    ensure!(leaf.as_ref() == remote.cert.as_slice() && fingerprint(leaf.as_ref()) == remote.peer.id, "对方未证明身份卡对应的证书");
    Ok(())
}
pub(crate) async fn prepare_client(mut io: TcpStream, identity: &Identity, card: &str, source: SocketAddr, expected: &str) -> Result<(tokio_rustls::TlsStream<TcpStream>, Remote, String)> {
    io.write_all(MAGIC).await?;
    write_card(&mut io, card).await?;
    let other = read_card(&mut io).await.context("对方未响应安全配对，可能正在配对或需要升级 LanPeer，请稍后重试")?;
    let remote = remote(&other, source, &identity.id, expected, Some(source.port()))?;
    let connector = TlsConnector::from(Arc::new(client_config(identity, &remote)?));
    let mut tls = connector.connect(ServerName::try_from("lanpeer.local")?, io).await.context("对方证书握手失败")?;
    check_leaf(tls.get_ref().1.peer_certificates(), tls.get_ref().1.alpn_protocol(), &remote)?;
    let key = tls.get_ref().1.export_keying_material([0u8;32], EXPORTER_LABEL, Some(&transcript(card, &other)))?;
    let code = compare_code(&mut tls, key, true).await?;
    Ok((tls.into(), remote, code))
}
pub(crate) async fn prepare_server(mut io: TcpStream, identity: &Identity, card: &str, source: SocketAddr) -> Result<(tokio_rustls::TlsStream<TcpStream>, Remote, String)> {
    let mut magic = [0;8];
    io.read_exact(&mut magic).await?;
    ensure!(&magic == MAGIC, "无效的配对协议");
    let other = read_card(&mut io).await?;
    let remote = remote(&other, source, &identity.id, "", None)?;
    write_card(&mut io, card).await?;
    let acceptor = TlsAcceptor::from(Arc::new(server_config(identity, &remote)?));
    let mut tls = acceptor.accept(io).await.context("对方证书握手失败")?;
    check_leaf(tls.get_ref().1.peer_certificates(), tls.get_ref().1.alpn_protocol(), &remote)?;
    let key = tls.get_ref().1.export_keying_material([0u8;32], EXPORTER_LABEL, Some(&transcript(&other, card)))?;
    let code = compare_code(&mut tls, key, false).await?;
    Ok((tls.into(), remote, code))
}
const VOTE_NO: u8 = 0;
const VOTE_YES: u8 = 1;
const REJECT_ACK: u8 = 3;
const REJECT_GRACE: Duration = Duration::from_secs(2);
async fn read_vote<T: AsyncRead + Unpin>(io: &mut T) -> Result<u8> {
    let byte = io.read_u8().await.context("对方已断开连接")?;
    ensure!(matches!(byte, VOTE_NO | VOTE_YES), "对方配对响应无效");
    Ok(byte)
}
async fn send_vote<T: AsyncWrite + Unpin>(io: &mut T, vote: u8) -> Result<()> {
    io.write_u8(vote).await?;
    io.flush().await?;
    Ok(())
}
async fn acknowledge_rejection<T: AsyncWrite + Unpin>(io: &mut T) {
    // Once we have authenticated the negative vote, its meaning is definitive.
    // Flush the acknowledgement and send TLS close_notify before dropping TCP.
    // Failure to acknowledge cannot change a rejection into an acceptance.
    let _ = tokio::time::timeout(REJECT_GRACE, async {
        send_vote(io, REJECT_ACK).await?;
        io.shutdown().await?;
        Ok::<(),anyhow::Error>(())
    }).await;
}
async fn reject_and_close<T: AsyncRead + AsyncWrite + Unpin>(io: &mut T, remote_accepted: bool) {
    // On Windows a dropped socket with unread peer data may reset TCP and discard
    // our negative vote. Hold the TLS channel until the peer acknowledges it,
    // consuming a concurrently sent positive/negative vote first if necessary.
    // The wait is strictly bounded and cannot commit trust.
    let _ = tokio::time::timeout(REJECT_GRACE, async {
        send_vote(io, VOTE_NO).await?;
        let mut saw_vote = remote_accepted;
        // At most one peer vote and one acknowledgement can appear here.
        for _ in 0..2 {
            match io.read_u8().await? {
                REJECT_ACK => return Ok::<(),anyhow::Error>(()),
                VOTE_NO if !saw_vote => {
                    saw_vote = true;
                    send_vote(io, REJECT_ACK).await?;
                }
                VOTE_YES if !saw_vote => saw_vote = true,
                _ => return Err(anyhow!("对方配对响应无效")),
            }
        }
        Ok(())
    }).await;
    let _ = tokio::time::timeout(REJECT_GRACE, io.shutdown()).await;
}
pub(crate) async fn exchange_votes<T: AsyncRead + AsyncWrite + Unpin>(io: &mut T, mut decisions: watch::Receiver<Option<bool>>) -> Result<bool> {
    let mut accepted = false;
    let local = loop {
        let decision = *decisions.borrow_and_update();
        if let Some(vote) = decision { break vote; }
        // A one-byte read either completes with its entire result or is still
        // pending, so selecting the local decision cannot discard a partial vote.
        tokio::select! {
            vote = read_vote(io), if !accepted => {
                if vote? == VOTE_NO { acknowledge_rejection(io).await; return Ok(false); }
                accepted = true;
            }
            changed = decisions.changed() => { changed.context("配对会话已关闭")?; }
        }
    };
    if !local { reject_and_close(io, accepted).await; return Ok(false); }
    send_vote(io, VOTE_YES).await?;
    if accepted { return Ok(true); }
    // A subsequent negative value can only be an explicit trust revocation,
    // not an ordinary undo of a positive comparison vote. It aborts locally;
    // persist_if_waiting also serializes that revocation with durable trust.
    tokio::select! {
        vote = read_vote(io) => {
            if vote? == VOTE_NO { acknowledge_rejection(io).await; Ok(false) } else { Ok(true) }
        }
        _ = decisions.changed() => { let _=tokio::time::timeout(REJECT_GRACE,io.shutdown()).await; Ok(false) },
    }
}
pub(crate) async fn exchange_saved<T: AsyncRead + AsyncWrite + Unpin>(io: &mut T) -> Result<()> {
    io.write_u8(2).await?;
    io.flush().await?;
    ensure!(io.read_u8().await? == 2, "对方未完成保存可信设备");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transcript_is_ordered_and_bound() {
        assert_ne!(transcript("ab", "c"), transcript("a", "bc"));
        assert_ne!(transcript("a", "b"), transcript("b", "a"));
        assert_ne!(transcript("a", "b"), transcript("a", "c"));
    }
    #[test]
    fn commitment_rejects_wrong_role_nonce_and_binding() {
        let key = hmac::Key::new(hmac::HMAC_SHA256, &[1;32]);
        let wrong_key = hmac::Key::new(hmac::HMAC_SHA256, &[2;32]);
        let nonce = [3;32];
        let commit = binding_commit(&key, 0, &nonce);
        let tag: &[u8;32] = commit.as_ref().try_into().unwrap();
        assert!(check_commit(&key, 0, &nonce, tag).is_ok());
        assert!(check_commit(&key, 1, &nonce, tag).is_err());
        assert!(check_commit(&key, 0, &[4;32], tag).is_err());
        assert!(check_commit(&wrong_key, 0, &nonce, tag).is_err());
        let code = sas(&key, &nonce, &[4;32]);
        assert_eq!(code.len(), 6);
        assert!(code.bytes().all(|b| b.is_ascii_digit()));
    }
    #[tokio::test]
    async fn commitment_exchange_agrees_both_roles() {
        let (mut client, mut server) = tokio::io::duplex(1024);
        let (a,b) = tokio::join!(compare_code(&mut client,[7;32],true),compare_code(&mut server,[7;32],false));
        assert_eq!(a.unwrap(),b.unwrap());
    }
    #[tokio::test]
    async fn tampered_commitment_is_rejected_before_sas() {
        let (mut a,mut b)=tokio::io::duplex(1024);
        let peer=async move {
            let mut commitment=[0;32]; let mut nonce=[0;32];
            b.write_all(&[0;32]).await.unwrap();
            b.read_exact(&mut commitment).await.unwrap();
            b.write_all(&[7;32]).await.unwrap();
            b.read_exact(&mut nonce).await.unwrap();
        };
        let (result,())=tokio::join!(compare_code(&mut a,[7;32],true),peer);
        assert!(result.is_err());
    }
    #[tokio::test]
    async fn pairing_only_tls_channel_cannot_deliver_message_frames() {
        use crate::{Config,Node,protocol::{self as p,Delivery,Message,envelope::Payload}};
        use tempfile::tempdir;
        let local=tempdir().unwrap();let remote_root=tempdir().unwrap();
        let identity=Identity::load_or_create(local.path()).unwrap();
        let node=Node::start(remote_root.path(),Config{bind:"127.0.0.1:0".parse().unwrap(),discovery:false}).await.unwrap();
        let card=identity.pair_code("test sender",12345).unwrap();
        let source=node.address();let tcp=TcpStream::connect(source).await.unwrap();
        let (mut stream,_,_)=prepare_client(tcp,&identity,&card,source,node.id()).await.unwrap();
        let message=Message{id:Uuid::new_v4().to_string(),sender:identity.id.clone(),group_id:String::new(),sent_at:now(),text:"must not reach message store".into(),filename:String::new(),file_size:0,file_hash:String::new(),folder_archive:false};
        p::write_frame(&mut stream,&p::wrap(Payload::Delivery(Delivery{message:Some(message),group:None}))).await.unwrap();
        let deadline=Instant::now()+Duration::from_secs(3);
        while !node.pairing_sessions().iter().any(|s| s.status=="rejected" || s.status=="failed") {
            assert!(Instant::now()<deadline,"pairing-only socket failed to terminate on application frame");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(!node.snapshot().unwrap().peers.iter().any(|peer|peer.id==identity.id && peer.trusted));
        assert!(node.history(&identity.id,None,30,"").unwrap().is_empty());
        node.stop();
    }
    #[tokio::test]
    async fn early_rejection_ends_without_local_confirmation() {
        let (mut a,mut b) = tokio::io::duplex(64);
        let (_tx, rx) = watch::channel(None);
        b.write_u8(0).await.unwrap();
        assert!(!exchange_votes(&mut a,rx).await.unwrap());
    }
    #[tokio::test]
    async fn graceful_rejection_handles_concurrent_positive_and_negative_votes() {
        for (a_vote,b_vote) in [(true,false),(false,true),(false,false)] {
            for _ in 0..32 {
                let (mut a,mut b)=tokio::io::duplex(64);
                let (_a_tx,a_rx)=watch::channel(Some(a_vote));
                let (_b_tx,b_rx)=watch::channel(Some(b_vote));
                let (a_result,b_result)=tokio::join!(exchange_votes(&mut a,a_rx),exchange_votes(&mut b,b_rx));
                assert!(!a_result.unwrap());assert!(!b_result.unwrap());
            }
        }
    }
    #[test]
    fn book_blocks_duplicate_provisional_approval_and_replay() {
        let book = PairingBook::default();
        let source = "127.0.0.1:9100".parse().unwrap();
        let (session, _rx) = book.begin("".into(),source,true).unwrap();
        assert!(book.begin("".into(),source,true).is_err());
        assert!(book.decide(&session.id,true).is_err());
        assert!(book.decide(&session.id,false).is_ok());
        assert!(book.decide(&session.id,true).is_err());
        assert!(book.begin("".into(),source,true).is_err());
    }
    #[test]
    fn expiry_rejects_late_local_confirmation() {
        let book = PairingBook::default();
        let source = "127.0.0.1:9101".parse().unwrap();
        let (session, _rx) = book.begin("".into(),source,true).unwrap();
        let peer = Peer { id:"0".repeat(64),name:"test".into(),address:source.to_string(),trusted:true };
        book.compare(&session.id,&peer,"123456".into()).unwrap();
        book.0.lock().unwrap().entries[0].created -= SESSION_TTL;
        assert!(book.decide(&session.id,true).is_err());
        book.finish(&session.id,"expired",Some("expired".into()));
        assert_eq!(book.sessions()[0].status,"expired");
        assert!(book.sessions()[0].code.is_none());
    }
}
