use lanpeer_core::{Config, Node};
use std::{
    fs,
    net::{Ipv4Addr, SocketAddr},
    time::{Duration, Instant},
};
use tempfile::TempDir;
use tokio::time::sleep;
async fn node(root: &TempDir, port: u16) -> Node {
    Node::start(
        root.path(),
        Config {
            bind: SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port),
            discovery: false,
        },
    )
    .await
    .unwrap()
}
fn pair_one(a: &Node, b: &Node) {
    let code = b.pair_code().unwrap();
    let preview = a.pairing_preview(&code, "127.0.0.1").unwrap();
    assert!(a.confirm_pair(&code, "127.0.0.1", "not-confirmed").is_err());
    a.confirm_pair(&code, "127.0.0.1", &preview.id).unwrap();
}
fn pair(a: &Node, b: &Node) {
    pair_one(a, b);
    pair_one(b, a);
}
async fn eventually(mut check: impl FnMut() -> bool) {
    let start = Instant::now();
    while !check() {
        if start.elapsed() > Duration::from_secs(20) {
            panic!("condition not observed within deadline")
        }
        sleep(Duration::from_millis(100)).await;
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn authenticated_text_persists_and_searches() {
    let ar = TempDir::new().unwrap();
    let br = TempDir::new().unwrap();
    let a = node(&ar, 0).await;
    let b = node(&br, 0).await;
    let ida = a.id().to_owned();
    let idb = b.id().to_owned();
    pair(&a, &b);
    let m = a.send_text(&idb, "局域网 hello world").unwrap();
    eventually(|| {
        b.history(&ida, None, 30, "")
            .is_ok_and(|ms| ms.iter().any(|x| x.message.id == m))
    })
    .await;
    eventually(|| {
        a.history(&idb, None, 30, "")
            .is_ok_and(|ms| ms.iter().any(|x| x.message.id == m && x.delivered == 1))
    })
    .await;
    for query in ["hello", "局域网", "hello world"] {
        assert_eq!(b.history(&ida, None, 30, query).unwrap().len(), 1);
    }
    let bp = b.address().port();
    b.stop();
    sleep(Duration::from_millis(200)).await;
    let b2 = node(&br, bp).await;
    assert_eq!(b2.id(), idb);
    assert_eq!(
        b2.history(&ida, None, 30, "").unwrap()[0].message.text,
        "局域网 hello world"
    );
    a.stop();
    b2.stop();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unpaired_inbound_cannot_insert_and_offline_queue_retries() {
    let ar = TempDir::new().unwrap();
    let br = TempDir::new().unwrap();
    let a = node(&ar, 0).await;
    let b = node(&br, 0).await;
    pair_one(&a, &b);
    let ida = a.id().to_owned();
    let idb = b.id().to_owned();
    let m = a.send_text(&idb, "before reciprocal trust").unwrap();
    sleep(Duration::from_secs(2)).await;
    assert!(b.history(&ida, None, 20, "").unwrap().is_empty());
    pair_one(&b, &a);
    eventually(|| {
        b.history(&ida, None, 20, "")
            .is_ok_and(|ms| ms.iter().any(|x| x.message.id == m))
    })
    .await;
    let port = b.address().port();
    b.stop();
    sleep(Duration::from_millis(200)).await;
    let m2 = a.send_text(&idb, "queued offline").unwrap();
    sleep(Duration::from_millis(600)).await;
    assert!(a
        .history(&idb, None, 20, "")
        .unwrap()
        .iter()
        .any(|x| x.message.id == m2 && x.delivered == 0));
    let b2 = node(&br, port).await;
    eventually(|| {
        b2.history(&ida, None, 20, "")
            .is_ok_and(|ms| ms.iter().any(|x| x.message.id == m2))
    })
    .await;
    a.stop();
    b2.stop();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn group_chat_works_without_creator_online() {
    let ar = TempDir::new().unwrap();
    let br = TempDir::new().unwrap();
    let cr = TempDir::new().unwrap();
    let a = node(&ar, 0).await;
    let b = node(&br, 0).await;
    let c = node(&cr, 0).await;
    pair(&a, &b);
    pair(&a, &c);
    pair(&b, &c);
    let group = a
        .create_group("Three devices", vec![b.id().into(), c.id().into()])
        .unwrap();
    eventually(|| {
        b.snapshot().unwrap().groups.iter().any(|g| g.id == group)
            && c.snapshot().unwrap().groups.iter().any(|g| g.id == group)
    })
    .await;
    let ap = a.address().port();
    a.stop();
    sleep(Duration::from_millis(200)).await;
    let m = b.send_text(&group, "creator offline").unwrap();
    eventually(|| {
        c.history(&group, None, 20, "")
            .is_ok_and(|ms| ms.iter().any(|x| x.message.id == m))
    })
    .await;
    let a2 = node(&ar, ap).await;
    eventually(|| {
        a2.history(&group, None, 20, "")
            .is_ok_and(|ms| ms.iter().any(|x| x.message.id == m))
    })
    .await;
    eventually(|| {
        b.history(&group, None, 20, "")
            .is_ok_and(|ms| ms.iter().any(|x| x.message.id == m && x.delivered == 2))
    })
    .await;
    a2.stop();
    b.stop();
    c.stop();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn streaming_file_resume_approval_and_keep_copy() {
    let ar = TempDir::new().unwrap();
    let br = TempDir::new().unwrap();
    let a = node(&ar, 0).await;
    let b = node(&br, 0).await;
    pair(&a, &b);
    let ida = a.id().to_owned();
    let idb = b.id().to_owned();
    let mut cfg = b.snapshot().unwrap().settings;
    cfg.auto_receive = false;
    b.settings(cfg).unwrap();
    let data: Vec<u8> = (0..1_800_000).map(|i| (i % 251) as u8).collect();
    let source = ar.path().join("payload.bin");
    fs::write(&source, &data).unwrap();
    let m = a.send_file(&idb, source.clone(), true).await.unwrap();
    fs::remove_file(&source).unwrap();
    eventually(|| {
        b.snapshot()
            .unwrap()
            .offers
            .iter()
            .any(|x| x.id == m && x.status == "pending")
    })
    .await;
    // Reconstruct a legitimate interrupted prefix at the durable receive location, then
    // accept. This exercises real network offset negotiation, streaming and final hash.
    fs::write(
        br.path().join("partials").join(format!("{m}.part")),
        &data[..333_333],
    )
    .unwrap();
    b.decide_offer(&m, true).unwrap();
    eventually(|| {
        b.history(&ida, None, 20, "")
            .is_ok_and(|ms| ms.iter().any(|x| x.message.id == m && x.local_file.is_some()))
    })
    .await;
    assert_eq!(fs::read(b.local_file(&m).unwrap()).unwrap(), data);
    assert_eq!(fs::read(a.local_file(&m).unwrap()).unwrap(), data);
    let saved = br.path().join("saved.bin");
    b.save_as(&m, saved.clone()).await.unwrap();
    assert_eq!(fs::read(&saved).unwrap(), data);
    assert!(b.save_as(&m, saved).await.is_err());
    eventually(|| {
        a.history(&idb, None, 20, "")
            .is_ok_and(|ms| ms.iter().any(|x| x.message.id == m && x.delivered == 1))
    })
    .await;
    b.delete_message(&m, true).unwrap();
    assert!(b.local_file(&m).is_err());
    a.stop();
    b.stop();
}
#[test]
fn unsafe_paths_rejected() {
    use lanpeer_core::protocol::safe_filename;
    for name in [
        "../x", "a/b", "a\\b", "CON", "CON .txt", "LPT1.doc", "a:stream", "a.", "a ", "",
    ] {
        assert!(!safe_filename(name), "{name}")
    }
    assert!(safe_filename("你好.pdf"));
    assert!(lanpeer_core::identity::parse_address("8.8.8.8", 45455).is_err());
    assert!(lanpeer_core::identity::parse_address("100.88.2.3", 45455).is_ok());
}
#[test]
fn signed_group_manifest_rejects_tampering() {
    use lanpeer_core::{
        identity::{verify_group, Identity},
        protocol::GroupManifest,
    };
    let a = TempDir::new().unwrap();
    let b = TempDir::new().unwrap();
    let a = Identity::load_or_create(a.path()).unwrap();
    let b = Identity::load_or_create(b.path()).unwrap();
    let mut peers = vec![a.id.clone(), b.id.clone()];
    peers.sort();
    let mut g = GroupManifest {
        id: uuid::Uuid::new_v4().to_string(),
        owner: a.id.clone(),
        title: "group".into(),
        members: peers,
        epoch: 1,
        signature: vec![],
    };
    a.sign_group(&mut g).unwrap();
    verify_group(&g, &a.cert).unwrap();
    g.title = "tampered".into();
    assert!(verify_group(&g, &a.cert).is_err());
    g.title = "group".into();
    assert!(verify_group(&g, &b.cert).is_err());
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn revoke_preserves_history_but_denies_new_delivery_and_repair_recovers() {
    let ar = TempDir::new().unwrap();
    let br = TempDir::new().unwrap();
    let a = node(&ar, 0).await;
    let b = node(&br, 0).await;
    pair(&a, &b);
    let ida = a.id().to_owned();
    let idb = b.id().to_owned();
    let m = a.send_text(&idb, "old history").unwrap();
    eventually(|| {
        b.history(&ida, None, 20, "")
            .is_ok_and(|ms| ms.iter().any(|x| x.message.id == m))
    })
    .await;
    b.revoke_peer(&ida).unwrap();
    assert_eq!(
        b.history(&ida, None, 20, "").unwrap()[0].message.text,
        "old history"
    );
    assert!(b.send_text(&ida, "cannot send").is_err());
    let newer = a.send_text(&idb, "blocked until repair").unwrap();
    sleep(Duration::from_secs(1)).await;
    assert!(!b
        .history(&ida, None, 20, "")
        .unwrap()
        .iter()
        .any(|x| x.message.id == newer));
    pair_one(&b, &a);
    eventually(|| {
        b.history(&ida, None, 20, "")
            .is_ok_and(|ms| ms.iter().any(|x| x.message.id == newer))
    })
    .await;
    a.stop();
    b.stop();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn folder_archive_clipboard_and_backup_without_private_key() {
    let ar = TempDir::new().unwrap();
    let br = TempDir::new().unwrap();
    let outside = TempDir::new().unwrap();
    let a = node(&ar, 0).await;
    let b = node(&br, 0).await;
    pair(&a, &b);
    let ida = a.id().to_owned();
    let idb = b.id().to_owned();
    let folder = outside.path().join("directory");
    fs::create_dir_all(folder.join("sub")).unwrap();
    fs::write(folder.join("sub").join("text.txt"), "test").unwrap();
    fs::write(folder.join("empty.txt"), []).unwrap();
    let folder_id = a.send_file(&idb, folder, true).await.unwrap();
    let pasted_id = a
        .send_pasted(&idb, "note.txt".into(), b"paste".to_vec())
        .await
        .unwrap();
    eventually(|| {
        b.history(&ida, None, 20, "").is_ok_and(|ms| {
            ms.iter().any(|x| x.message.id == folder_id && x.local_file.is_some())
                && ms.iter().any(|x| x.message.id == pasted_id && x.local_file.is_some())
        })
    })
    .await;
    let mut zip =
        zip::ZipArchive::new(fs::File::open(b.local_file(&folder_id).unwrap()).unwrap()).unwrap();
    let mut contents = String::new();
    use std::io::Read;
    zip.by_name("sub/text.txt")
        .unwrap()
        .read_to_string(&mut contents)
        .unwrap();
    assert_eq!(contents, "test");
    assert_eq!(zip.by_name("empty.txt").unwrap().size(), 0);
    assert_eq!(
        fs::read(b.local_file(&pasted_id).unwrap()).unwrap(),
        b"paste"
    );
    let dest = outside.path().join("backup");
    b.export_backup(dest.clone()).await.unwrap();
    assert!(dest.join("history.sqlite").is_file());
    assert!(dest.join("manifest.json").is_file());
    assert!(!dest.join("identity-v1.json").exists());
    assert_eq!(
        fs::read(dest.join("files").join(&pasted_id).join("note.txt")).unwrap(),
        b"paste"
    );
    assert!(b.export_backup(dest).await.is_err());
    a.stop();
    b.stop();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn forward_attachments_preserves_original_bytes_and_rejects_changed_sources() {
    let ar = TempDir::new().unwrap();
    let br = TempDir::new().unwrap();
    let cr = TempDir::new().unwrap();
    let outside = TempDir::new().unwrap();
    let a = node(&ar, 0).await;
    let b = node(&br, 0).await;
    let c = node(&cr, 0).await;
    pair(&a, &b);
    pair(&b, &c);
    let folder = outside.path().join("相册");
    fs::create_dir(&folder).unwrap();
    let image = folder.join("原图.png");
    fs::write(&image, b"original").unwrap();
    let archive = a.send_file(b.id(), folder, true).await.unwrap();
    let linked = b.send_file(a.id(), image.clone(), false).await.unwrap();
    eventually(|| b.local_file(&archive).is_ok() && a.local_file(&linked).is_ok()).await;

    let original = fs::read(b.local_file(&archive).unwrap()).unwrap();
    let zip = b.forward_attachment(&archive, c.id()).await.unwrap();
    let photo = b.forward_attachment(&linked, c.id()).await.unwrap();
    assert_ne!(zip, archive);
    assert_ne!(photo, linked);
    b.delete_message(&archive, true).unwrap();
    let copies = || fs::read_dir(br.path().join("files")).unwrap().count();
    let before = copies();
    // Same length, different contents. Verify the copy before queueing it.
    fs::write(&image, b"modified").unwrap();
    assert!(b.forward_attachment(&linked, c.id()).await.is_err());
    assert_eq!(copies(), before);
    fs::remove_file(&image).unwrap();
    assert!(b.forward_attachment(&linked, c.id()).await.is_err());
    assert!(b.forward_attachment(&archive, c.id()).await.is_err());
    let sent = b.history(c.id(), None, 20, "").unwrap();
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|m| m.owned));

    eventually(|| c.local_file(&zip).is_ok() && c.local_file(&photo).is_ok()).await;
    let received = c.history(b.id(), None, 20, "").unwrap();
    let folder = &received
        .iter()
        .find(|m| m.message.id == zip)
        .unwrap()
        .message;
    assert!(folder.folder_archive);
    assert_eq!(folder.filename, "相册.zip");
    assert_eq!(fs::read(c.local_file(&zip).unwrap()).unwrap(), original);
    assert_eq!(
        fs::read(c.local_file(&photo).unwrap()).unwrap(),
        b"original"
    );
    a.stop();
    b.stop();
    c.stop();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_import_and_export_adapters_preserve_bytes() {
    let ar = TempDir::new().unwrap();
    let br = TempDir::new().unwrap();
    let a = node(&ar, 0).await;
    let b = node(&br, 0).await;
    pair(&a, &b);
    let ida = a.id().to_owned();
    let idb = b.id().to_owned();
    let data: Vec<u8> = (0..1_000_000).map(|i| (i % 233) as u8).collect();
    let reader = std::io::Cursor::new(data.clone());
    let id = a
        .send_reader(&idb, "document.dat".into(), reader)
        .await
        .unwrap();
    eventually(|| {
        b.history(&ida, None, 20, "")
            .is_ok_and(|m| m.iter().any(|x| x.message.id == id && x.local_file.is_some()))
    })
    .await;
    let to = br.path().join("export.dat");
    let writer = fs::File::create(&to).unwrap();
    b.save_to_writer(&id, writer).await.unwrap();
    assert_eq!(fs::read(&to).unwrap(), data);
    a.stop();
    b.stop();
}


#[cfg(windows)]
#[test]
fn windows_clipboard_flush_regression() {
    use std::io::Write;
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("clipboard-image.png");
    let mut writable = fs::OpenOptions::new().create_new(true).write(true).open(&path).unwrap();
    writable.write_all(b"pasted bytes").unwrap();
    writable.sync_all().unwrap();
    drop(writable);
    // Reproduce the former read-only reopen on the Windows runner.
    let read_only = fs::File::open(&path).unwrap();
    let error = read_only.sync_all().expect_err("FlushFileBuffers requires GENERIC_WRITE");
    assert_eq!(error.raw_os_error(), Some(5));
    assert_eq!(fs::read(&path).unwrap(), b"pasted bytes");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn receiver_can_discard_an_abandoned_approved_offer_and_its_partial() {
    let ar = TempDir::new().unwrap();
    let br = TempDir::new().unwrap();
    let a = node(&ar, 0).await;
    let b = node(&br, 0).await;
    pair(&a, &b);
    let mut cfg = b.snapshot().unwrap().settings;
    cfg.auto_receive = false;
    b.settings(cfg).unwrap();
    let id = a
        .send_reader(b.id(), "sample.dat".into(), &b"test"[..])
        .await
        .unwrap();
    eventually(|| b.snapshot().unwrap().offers.iter().any(|o| o.id == id && o.status=="pending")).await;
    a.control_transfer(&id, b.id(), "cancel").unwrap();
    b.decide_offer(&id, true).unwrap();
    let partial = br.path().join("partials").join(format!("{id}.part"));
    fs::write(&partial, b"te").unwrap();
    b.decide_offer(&id, false).unwrap();
    assert!(!partial.exists());
    assert!(b.snapshot().unwrap().offers.is_empty());
    assert!(b.decide_offer(&id, true).is_err());
    let rows=b.history(a.id(),None,10,"").unwrap();
    assert_eq!(rows.len(),1);
    assert_eq!(rows[0].transfers[0].status,"rejected");
    assert!(rows[0].local_file.is_none() && b.local_file(&id).is_err());
    a.stop();
    b.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rejected_group_attachment_requires_one_new_request_to_the_declining_peer() {
    let ar = TempDir::new().unwrap();
    let br = TempDir::new().unwrap();
    let cr = TempDir::new().unwrap();
    let a = node(&ar, 0).await;
    let b = node(&br, 0).await;
    let c = node(&cr, 0).await;
    pair(&a, &b);
    pair(&a, &c);
    pair(&b, &c);
    let mut cfg = b.snapshot().unwrap().settings;
    cfg.auto_receive = false;
    b.settings(cfg).unwrap();
    let group = a
        .create_group("test group", vec![b.id().into(), c.id().into()])
        .unwrap();
    let source = ar.path().join("draft");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("file.txt"), b"one version").unwrap();
    let old = a.send_file(&group, source, true).await.unwrap();
    eventually(|| b.snapshot().unwrap().offers.iter().any(|o| o.id == old && o.status=="pending")).await;
    b.decide_offer(&old, false).unwrap();
    eventually(|| {
        a.snapshot()
            .unwrap()
            .outbox
            .iter()
            .any(|t| t.message_id == old && t.peer_id == b.id() && t.status == "rejected")
    })
    .await;
    assert!(a.control_transfer(&old, b.id(), "resume").is_err());
    assert!(a.control_transfer(&old, b.id(), "cancel").is_err());
    assert!(a.resend_rejected(&old, c.id()).await.is_err());
    let prior = a.history(&group, None, 10, "").unwrap().pop().unwrap();
    assert_eq!(
        (prior.delivered, prior.rejected, prior.recipients),
        (1, 1, 2)
    );
    // The original approval cannot be revived. Even simultaneous retries
    // create only one new ID and a separate, independently owned file.
    assert!(b.decide_offer(&old, true).is_err());
    let (first, second) = tokio::join!(
        a.resend_rejected(&old, b.id()),
        a.resend_rejected(&old, b.id())
    );
    assert_ne!(first.is_ok(), second.is_ok());
    let new_id = first.or(second).unwrap();
    assert_ne!(old, new_id);
    let rows = a.history(&group, None, 10, "").unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (rows[0].delivered, rows[0].reissued, rows[0].rejected),
        (1, 1, 0)
    );
    assert_eq!(rows[1].recipients, 1);
    assert!(rows[1].message.folder_archive);
    assert_ne!(rows[0].local_file, rows[1].local_file);
    assert_eq!(fs::read_dir(ar.path().join("files")).unwrap().count(), 2);
    a.delete_message(&old, true).unwrap();
    eventually(|| {
        b.snapshot()
            .unwrap()
            .offers
            .iter()
            .any(|o| o.id == new_id && o.status == "pending")
    })
    .await;
    b.decide_offer(&new_id, true).unwrap();
    eventually(|| {
        let rows = a.history(&group, None, 10, "").unwrap();
        rows.len() == 1 && rows[0].delivered == 1
    })
    .await;
    let bytes = fs::read(c.local_file(&old).unwrap()).unwrap();
    assert_eq!(fs::read(b.local_file(&new_id).unwrap()).unwrap(), bytes);
    assert_eq!(c.history(&group, None, 10, "").unwrap().len(), 1);
    let accepted=b.history(&group,None,10,"").unwrap();
    assert_eq!(accepted.len(),2);
    assert_eq!(accepted[0].message.id,old);
    assert_eq!(accepted[0].transfers[0].status,"rejected");
    assert!(accepted[0].local_file.is_none());
    assert_eq!(accepted[1].message.id,new_id);
    assert!(accepted[1].local_file.is_some());
    assert!(a.snapshot().unwrap().outbox.is_empty());
    a.stop();
    b.stop();
    c.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejection_survives_restart_and_reissue_checks_the_original_bytes() {
    let ar = TempDir::new().unwrap();
    let br = TempDir::new().unwrap();
    let a = node(&ar, 0).await;
    let b = node(&br, 0).await;
    pair(&a, &b);
    let mut cfg = b.snapshot().unwrap().settings;
    cfg.auto_receive = false;
    b.settings(cfg).unwrap();
    let path = ar.path().join("linked.txt");
    fs::write(&path, b"original").unwrap();
    let id = a.send_file(b.id(), path.clone(), false).await.unwrap();
    eventually(|| b.snapshot().unwrap().offers.iter().any(|o| o.id == id && o.status=="pending")).await;
    b.decide_offer(&id, false).unwrap();
    eventually(|| {
        a.snapshot()
            .unwrap()
            .outbox
            .iter()
            .any(|o| o.status == "rejected")
    })
    .await;
    a.stop();
    sleep(Duration::from_millis(350)).await;
    let a = node(&ar, 0).await;
    fs::write(&path, b"modified").unwrap();
    assert!(a.resend_rejected(&id, b.id()).await.is_err());
    assert_eq!(a.snapshot().unwrap().outbox[0].status, "rejected");
    assert_eq!(a.history(b.id(), None, 5, "").unwrap().len(), 1);
    assert_eq!(fs::read_dir(ar.path().join("files")).unwrap().count(), 0);
    assert!(b.snapshot().unwrap().offers.is_empty());
    fs::write(&path, b"original").unwrap();
    let new_id = a.resend_rejected(&id, b.id()).await.unwrap();
    assert_ne!(new_id, id);
    fs::remove_file(&path).unwrap();
    eventually(|| b.snapshot().unwrap().offers.iter().any(|o| o.id == new_id && o.status=="pending")).await;
    b.decide_offer(&new_id, true).unwrap();
    eventually(|| b.local_file(&new_id).is_ok()).await;
    assert_eq!(
        fs::read(b.local_file(&new_id).unwrap()).unwrap(),
        b"original"
    );
    a.stop();
    b.stop();
}
