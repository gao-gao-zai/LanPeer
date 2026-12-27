//! Independent filesystem roots, sockets and certificates; no mocked transport.
use lanpeer_core::{Config, Node, PairSession};
use std::{net::{Ipv4Addr, SocketAddr}, time::{Duration, Instant}};
use tempfile::TempDir;
use tokio::{io::AsyncWriteExt, net::TcpStream, time::sleep};

async fn node(root: &TempDir) -> Node {
    Node::start(root.path(), Config { bind: SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0), discovery: false }).await.unwrap()
}
fn start(a: &Node, b: &Node) -> PairSession {
    a.start_pairing(b.id(), "127.0.0.1", b.address().port()).unwrap()
}
async fn wait_session(n: &Node, id: Option<&str>, status: &[&str]) -> PairSession {
    let deadline = Instant::now() + Duration::from_secs(18);
    loop {
        if let Some(s) = n.pairing_sessions().into_iter().find(|s| id.map_or(true, |id| s.id == id) && status.contains(&s.status)) { return s; }
        assert!(Instant::now() < deadline, "state {:?} not seen; got {:?}", status, n.pairing_sessions());
        sleep(Duration::from_millis(20)).await;
    }
}
fn trusted(n: &Node, p: &Node) -> bool {
    n.snapshot().unwrap().peers.iter().any(|x| x.id == p.id() && x.trusted)
}
async fn observe_text(n: &Node, id: &str, message: &str) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !n.history(id, None, 30, "").unwrap().iter().any(|m| m.message.id == message) {
        assert!(Instant::now() < deadline, "message not delivered over trusted mTLS");
        sleep(Duration::from_millis(50)).await;
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_nodes_match_sas_require_bilateral_votes_and_persist_trust() {
    let ar = TempDir::new().unwrap(); let br = TempDir::new().unwrap();
    let a = node(&ar).await; let b = node(&br).await;
    let s = start(&a,&b);
    assert!(!trusted(&a,&b) && !trusted(&b,&a));
    let sa = wait_session(&a,Some(&s.id),&["compare"]).await;
    let sb = wait_session(&b,None,&["compare"]).await;
    assert_eq!(sa.peer_id,b.id()); assert_eq!(sb.peer_id,a.id());
    assert!(!sa.incoming && sb.incoming);
    assert_eq!(sa.code,sb.code);
    let code = sa.code.unwrap(); assert_eq!(code.len(),6); assert!(code.bytes().all(|c| c.is_ascii_digit()));
    assert!(a.send_text(b.id(),"must not send before trust").is_err());
    a.decide_pairing(&sa.id,true).unwrap();
    wait_session(&a,Some(&sa.id),&["waiting"]).await;
    sleep(Duration::from_millis(100)).await;
    assert!(!trusted(&a,&b) && !trusted(&b,&a));
    assert!(a.decide_pairing(&sa.id,true).is_err());
    b.decide_pairing(&sb.id,true).unwrap();
    let a_done = wait_session(&a,Some(&sa.id),&["paired"]).await;
    let b_done = wait_session(&b,Some(&sb.id),&["paired"]).await;
    assert!(a_done.code.is_none() && b_done.code.is_none());
    assert!(trusted(&a,&b) && trusted(&b,&a));
    assert!(a.decide_pairing(&sa.id,true).is_err());
    let msg = a.send_text(b.id(),"authenticated after SAS").unwrap();
    observe_text(&b,a.id(),&msg).await;
    let id = a.id().to_owned(); let bp = b.address().port();
    b.stop(); sleep(Duration::from_millis(150)).await;
    let b2 = Node::start(br.path(),Config{bind:SocketAddr::new(Ipv4Addr::LOCALHOST.into(),bp),discovery:false}).await.unwrap();
    assert!(trusted(&b2,&a)); assert!(b2.pairing_sessions().is_empty());
    let next = a.send_text(b2.id(),"reconnect without repeated pairing").unwrap();
    observe_text(&b2,&id,&next).await;
    a.stop(); b2.stop();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mismatched_code_rejection_and_competing_request_never_grant_trust() {
    let ar = TempDir::new().unwrap(); let br = TempDir::new().unwrap(); let cr = TempDir::new().unwrap();
    let a = node(&ar).await; let b = node(&br).await; let c = node(&cr).await;
    let s = start(&a,&b);
    let sa = wait_session(&a,Some(&s.id),&["compare"]).await;
    let sb = wait_session(&b,None,&["compare"]).await;
    // a competing request on either side can't open another confirmation window.
    assert!(a.start_pairing(c.id(),"127.0.0.1",c.address().port()).is_err());
    let c_req = start(&c,&b);
    wait_session(&c,Some(&c_req.id),&["failed","rejected"]).await;
    a.decide_pairing(&sa.id,true).unwrap();
    b.decide_pairing(&sb.id,false).unwrap();
    wait_session(&a,Some(&sa.id),&["rejected"]).await;
    wait_session(&b,Some(&sb.id),&["rejected"]).await;
    assert!(!trusted(&a,&b) && !trusted(&b,&a) && !trusted(&b,&c) && !trusted(&c,&b));
    assert!(a.decide_pairing(&sa.id,true).is_err());
    assert!(a.start_pairing(b.id(),"127.0.0.1",b.address().port()).is_err());
    a.stop(); b.stop(); c.stop();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn discovered_identity_mismatch_and_stop_fail_closed() {
    let ar = TempDir::new().unwrap(); let br = TempDir::new().unwrap(); let cr = TempDir::new().unwrap();
    let a = node(&ar).await; let b = node(&br).await; let c = node(&cr).await;
    let s = a.start_pairing(c.id(),"127.0.0.1",b.address().port()).unwrap();
    wait_session(&a,Some(&s.id),&["failed"]).await;
    wait_session(&b,None,&["failed"]).await;
    assert!(!trusted(&a,&b) && !trusted(&a,&c) && !trusted(&b,&a));
    assert!(a.decide_pairing(&s.id,true).is_err());
    assert!(b.pairing_sessions().iter().all(|s| s.code.is_none()));
    a.stop(); b.stop(); c.stop();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn copied_certificate_without_private_key_cannot_display_or_authorize() {
    let ar = TempDir::new().unwrap(); let br = TempDir::new().unwrap();
    let a = node(&ar).await; let b = node(&br).await;
    // Present a legitimate public LP1 identity card from another test node,
    // then disconnect before TLS proof of possession. Neither card nor discovery
    // can create a compare code or confer any trust without mutual TLS.
    let card = a.pair_code().unwrap();
    let mut stream = TcpStream::connect(b.address()).await.unwrap();
    stream.write_all(b"LPPAIR1\n").await.unwrap();
    stream.write_u16(card.len() as u16).await.unwrap();
    stream.write_all(card.as_bytes()).await.unwrap();
    drop(stream);
    wait_session(&b,None,&["failed"]).await;
    assert!(b.pairing_sessions().iter().all(|s| s.code.is_none()));
    assert!(!trusted(&b,&a));
    a.stop(); b.stop();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn advanced_manual_numeric_address_can_pair_and_cancel_before_confirmation() {
    let ar = TempDir::new().unwrap(); let br = TempDir::new().unwrap();
    let a = node(&ar).await; let b = node(&br).await;
    assert!(a.start_pairing("","example.com",b.address().port()).is_err());
    let s = a.start_pairing("","127.0.0.1",b.address().port()).unwrap();
    let sa = wait_session(&a,Some(&s.id),&["compare"]).await;
    let sb = wait_session(&b,None,&["compare"]).await;
    assert_eq!(sa.peer_id,b.id()); assert_eq!(sa.code,sb.code);
    a.decide_pairing(&sa.id,false).unwrap();
    wait_session(&b,Some(&sb.id),&["rejected"]).await;
    assert!(!trusted(&a,&b) && !trusted(&b,&a));
    assert!(a.decide_pairing(&sa.id,true).is_err());
    a.stop(); b.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn incompatible_certificate_private_key_is_rejected_in_real_tls_handshake() {
    use lanpeer_core::identity::{Identity, parse_pair_code};
    use rustls::{ClientConfig, RootCertStore, pki_types::ServerName};
    use std::sync::Arc;
    use tokio::io::AsyncReadExt;
    use tokio_rustls::TlsConnector;
    let ar = TempDir::new().unwrap(); let br = TempDir::new().unwrap(); let wrong = TempDir::new().unwrap();
    let a = node(&ar).await; let b = node(&br).await;
    let identity = Identity::load_or_create(wrong.path()).unwrap();
    let card = a.pair_code().unwrap();
    let mut stream = TcpStream::connect(b.address()).await.unwrap();
    stream.write_all(b"LPPAIR1\n").await.unwrap();
    stream.write_u16(card.len() as u16).await.unwrap();
    stream.write_all(card.as_bytes()).await.unwrap();
    let len = stream.read_u16().await.unwrap() as usize;
    let mut bytes=vec![0;len]; stream.read_exact(&mut bytes).await.unwrap();
    let (_, server_cert)=parse_pair_code(&String::from_utf8(bytes).unwrap()).unwrap();
    let mut roots=RootCertStore::empty(); roots.add(server_cert.into()).unwrap();
    #[allow(deprecated)]
    let mut config=ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_protocol_versions(&[&rustls::version::TLS13]).unwrap().with_root_certificates(roots).with_client_auth_cert(vec![identity.certificate()],identity.private_key()).unwrap();
    config.alpn_protocols=vec![b"lanpeer-pair-v1".to_vec()];
    // The public card belongs to A, but this real TLS client possesses C's key.
    // Server must reject the connection before any SAS comparison or trust.
    if let Ok(mut tls)=TlsConnector::from(Arc::new(config)).connect(ServerName::try_from("lanpeer.local").unwrap(),stream).await {
        let mut challenge=[0;32];
        assert!(tls.read_exact(&mut challenge).await.is_err());
    }
    wait_session(&b,None,&["failed"]).await;
    assert!(b.pairing_sessions().iter().all(|s| s.code.is_none()));
    assert!(!trusted(&b,&a));
    a.stop(); b.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn simultaneous_outgoing_connections_fail_cleanly_without_trust() {
    let ar = TempDir::new().unwrap(); let br = TempDir::new().unwrap();
    let a = node(&ar).await; let b = node(&br).await;
    // Both calls enqueue locally before either network task can create an
    // incoming session. If the scheduler does let one incoming request win,
    // the other local start is rejected rather than creating a second prompt.
    let sa=start(&a,&b);
    match b.start_pairing(a.id(),"127.0.0.1",a.address().port()) {
        Ok(sb)=> {
            wait_session(&a,Some(&sa.id),&["failed"]).await;
            wait_session(&b,Some(&sb.id),&["failed"]).await;
        },
        Err(_) => {
            let sb=wait_session(&b,None,&["compare"]).await;
            b.decide_pairing(&sb.id,false).unwrap();
            wait_session(&a,Some(&sa.id),&["rejected"]).await;
        }
    }
    assert!(!trusted(&a,&b) && !trusted(&b,&a));
    a.stop(); b.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn revoking_existing_peer_while_pairing_waits_cannot_regrant_local_trust() {
    let ar=TempDir::new().unwrap();let br=TempDir::new().unwrap();
    let a=node(&ar).await;let b=node(&br).await;
    // Existing trust is established through the retained old full-fingerprint flow.
    a.confirm_pair(&b.pair_code().unwrap(),"127.0.0.1",b.id()).unwrap();
    b.confirm_pair(&a.pair_code().unwrap(),"127.0.0.1",a.id()).unwrap();
    let s=start(&a,&b);
    let sa=wait_session(&a,Some(&s.id),&["compare"]).await;
    let sb=wait_session(&b,None,&["compare"]).await;
    a.decide_pairing(&sa.id,true).unwrap();
    a.revoke_peer(b.id()).unwrap();
    let _=b.decide_pairing(&sb.id,true);
    wait_session(&a,Some(&sa.id),&["rejected"]).await;
    wait_session(&b,Some(&sb.id),&["failed","rejected"]).await;
    assert!(!trusted(&a,&b));
    assert!(a.send_text(b.id(),"must remain revoked").is_err());
    a.stop(); b.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stalled_card_preflight_times_out_without_trust() {
    let br=TempDir::new().unwrap();let b=node(&br).await;
    let mut stream=TcpStream::connect(b.address()).await.unwrap();
    stream.write_all(b"LPPAIR1\n").await.unwrap();
    let pending=wait_session(&b,None,&["connecting"]).await;
    assert!(b.decide_pairing(&pending.id,true).is_err());
    let failed=wait_session(&b,Some(&pending.id),&["failed"]).await;
    assert!(failed.code.is_none());
    assert!(failed.error.as_deref().unwrap_or_default().contains("超时"));
    assert!(b.snapshot().unwrap().peers.is_empty());
    b.stop();
}
