//! The test harness controls three real device processes over stdin. Their
//! app traffic uses mutually authenticated loopback connections. No UI mocks.
#[path = "support/live_process.rs"]
mod fixture;

use fixture::*;
use serde_json::{json, Value};

fn state<'a>(row: &'a Value, peer: &str) -> &'a Value {
    row["transfers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["peerId"] == peer)
        .expect("missing recipient")
}

// Query the same serialized view model as the native history command.
// Every transition must update the existing card, never append a duplicate.
fn card(
    node: &mut Device,
    conversation: &str,
    name: &str,
    check: impl Fn(&Value) -> bool,
) -> Value {
    let rows = node.wait(json!(["history", conversation]), |rows| {
        let mut matching = rows
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["message"]["filename"] == name);
        let Some(row) = matching.next() else {
            return false;
        };
        assert!(matching.next().is_none(), "duplicate card");
        assert_eq!(row["conversation"], conversation);
        check(row)
    });
    rows.as_array()
        .unwrap()
        .iter()
        .find(|r| r["message"]["filename"] == name)
        .unwrap()
        .clone()
}

fn pending(node: &mut Device, conversation: &str, name: &str, peer: &str, phase: &str) -> Value {
    let row = card(node, conversation, name, |row| {
        state(row, peer)["status"] == phase
    });
    if !row["outgoing"].as_bool().unwrap() || phase == "preparing" {
        assert!(row["localFile"].is_null());
        assert_eq!(node.call(json!(["available", row["message"]["id"]])), false);
    }
    row
}

fn same_card(before: &Value, after: &Value) {
    assert_eq!(before["message"]["id"], after["message"]["id"]);
    assert_eq!(before["rowId"], after["rowId"]);
}

fn in_flight(
    sender: &mut Device,
    receiver: &mut Device,
    first: &Value,
    id: &Value,
    resume_from: u64,
) {
    let (a, b) = (sender.id(), receiver.id());
    let sent = card(sender, &b, "sample.bin", |m| {
        let t = state(m, &b);
        t["status"] == "sending"
            && t["confirmed"]
                .as_u64()
                .is_some_and(|n| n > resume_from && n < SIZE as u64)
    });
    let t = state(&sent, &b);
    assert_eq!(sent["delivered"], 0);
    assert_eq!(sent["message"]["id"], *id);
    assert_eq!(t["live"], true);
    assert!(t["bytes"].as_u64().unwrap() >= t["confirmed"].as_u64().unwrap());
    if resume_from > 0 {
        assert_eq!(t["resuming"], true);
    }
    let incoming = pending(receiver, &a, "sample.bin", &a, "receiving");
    same_card(first, &incoming);
    let received = state(&incoming, &a)["bytes"].as_u64().unwrap();
    assert!(received >= t["confirmed"].as_u64().unwrap() && received < SIZE as u64);
    eprintln!("in flight: sender bytes={}, confirmed={}, receiver bytes={}, total={}, resumed from={resume_from}",t["bytes"],t["confirmed"],received,SIZE);
}

fn direct(a: &mut Device, b: &mut Device, c: &Device, network: &tokio::sync::watch::Sender<bool>) {
    let (aid, bid) = (a.id(), b.id());
    b.call(json!(["manual", true]));
    a.call(json!(["prepare", bid, "sample.bin"]));
    let sent = pending(a, &bid, "sample.bin", &bid, "preparing");
    let recv = pending(b, &aid, "sample.bin", &aid, "preparing");
    let id = sent["message"]["id"].clone();
    assert_eq!(recv["message"]["id"], id);
    assert_eq!(recv["message"]["sender"], aid);
    assert_eq!(sent["recipients"], 1);
    assert_eq!(a.call(json!(["release"])), id);
    let waiting = pending(b, &aid, "sample.bin", &aid, "waiting");
    same_card(&recv, &waiting);
    same_card(&sent, &pending(a, &bid, "sample.bin", &bid, "waiting"));
    assert_eq!(waiting["message"]["fileSize"], SIZE);
    let snapshot = b.call(json!(["snapshot"]));
    let offer = &snapshot["offers"][0];
    assert_eq!(offer["id"], id);
    assert_eq!(offer["status"], "pending");
    assert_eq!(offer["transfer"]["status"], "waiting");
    assert_eq!(offer["received"], 0);
    // Reading a different conversation cannot remove the original offer.
    assert_eq!(b.call(json!(["history", c.id()])), json!([]));
    same_card(&recv, &pending(b, &aid, "sample.bin", &aid, "waiting"));
    eprintln!(
        "before approval: preparation and waiting visible to both, no local file on receiver"
    );
    b.call(json!(["approve", id, true]));
    in_flight(a, b, &recv, &id, 0);

    a.call(json!(["control", id, bid, "pause"]));
    let paused = pending(b, &aid, "sample.bin", &aid, "paused");
    same_card(&recv, &paused);
    same_card(&sent, &pending(a, &bid, "sample.bin", &bid, "paused"));
    let offset = state(&paused, &aid)["bytes"].as_u64().unwrap();
    assert!(offset > 0 && offset < SIZE as u64);

    // A separate attachment can be declined without unpausing the first.
    let second = a.call(json!(["file", bid]));
    assert!(second.is_string() && second != id);
    let other = pending(b, &aid, "second.bin", &aid, "waiting");
    assert_eq!(other["message"]["id"], second);
    b.call(json!(["approve", second, false]));
    same_card(&other, &pending(b, &aid, "second.bin", &aid, "rejected"));
    pending(a, &bid, "second.bin", &bid, "rejected");
    same_card(&recv, &pending(b, &aid, "sample.bin", &aid, "paused"));
    eprintln!("paused at {offset}, second request rejected independently");

    a.call(json!(["control", id, bid, "resume"]));
    in_flight(a, b, &recv, &id, offset);
    network.send(true).unwrap();
    let dropped = pending(b, &aid, "sample.bin", &aid, "interrupted");
    same_card(&recv, &dropped);
    let prefix = state(&dropped, &aid)["bytes"].as_u64().unwrap();
    assert!(prefix >= offset && prefix < SIZE as u64);
    let retry = card(a, &bid, "sample.bin", |row| {
        let t = state(row, &bid);
        matches!(
            t["status"].as_str(),
            Some("interrupted" | "failed" | "queued")
        ) && t["error"].as_str().is_some_and(|s| !s.is_empty())
    });
    assert_eq!(retry["delivered"], 0);
    eprintln!(
        "link cut at {prefix}, receiver interrupted, sender status={}",
        state(&retry, &bid)["status"]
    );
    network.send(false).unwrap();
    in_flight(a, b, &recv, &id, prefix);

    let received = card(b, &aid, "sample.bin", |row| {
        state(row, &aid)["status"] == "received"
    });
    let complete = card(a, &bid, "sample.bin", |row| {
        state(row, &bid)["status"] == "sent"
    });
    same_card(&recv, &received);
    same_card(&sent, &complete);
    assert_eq!(state(&complete, &bid)["confirmed"], SIZE);
    assert_eq!(complete["delivered"], 1);
    assert_eq!(received["message"], complete["message"]);
    assert_eq!(b.call(json!(["matches", id])), true);
    assert_eq!(b.call(json!(["history", aid])).as_array().unwrap().len(), 2);
    eprintln!("after verification: both original row IDs, 1/1 delivered, byte equality");
}

fn group(a: &mut Device, b: &mut Device, c: &mut Device) {
    let (aid, bid, cid) = (a.id(), b.id(), c.id());
    c.call(json!(["manual", true]));
    let target = a.call(json!(["group", bid, cid]));
    let conversation = target.as_str().unwrap();
    a.call(json!(["prepare", target, "shared.bin"]));
    let sending = pending(a, conversation, "shared.bin", &bid, "preparing");
    let first = pending(b, conversation, "shared.bin", &aid, "preparing");
    let second = pending(c, conversation, "shared.bin", &aid, "preparing");
    assert_eq!(sending["transfers"].as_array().unwrap().len(), 2);
    assert_eq!(state(&sending, &cid)["status"], "preparing");
    let id = a.call(json!(["release"]));
    for row in [&first, &second, &sending] {
        assert_eq!(row["message"]["id"], id);
    }
    pending(b, conversation, "shared.bin", &aid, "waiting");
    pending(c, conversation, "shared.bin", &aid, "waiting");
    b.call(json!(["approve", id, true]));
    let receiving = pending(b, conversation, "shared.bin", &aid, "receiving");
    same_card(&first, &receiving);
    same_card(
        &second,
        &pending(c, conversation, "shared.bin", &aid, "waiting"),
    );
    let partial = card(a, conversation, "shared.bin", |row| {
        state(row, &bid)["status"] == "sent" && state(row, &cid)["status"] == "waiting"
    });
    same_card(&sending, &partial);
    assert_eq!(partial["delivered"], 1);
    assert_eq!(partial["recipients"], 2);
    assert_eq!(b.call(json!(["matches", id])), true);
    a.call(json!(["control", id, cid, "cancel"]));
    same_card(
        &second,
        &pending(c, conversation, "shared.bin", &aid, "cancelled"),
    );
    let cancelled = pending(a, conversation, "shared.bin", &cid, "cancelled");
    assert_eq!(cancelled["delivered"], 1);
    assert_eq!(cancelled["cancelled"], 1);
    assert_eq!(state(&cancelled, &bid)["status"], "sent");
    assert_eq!(state(&cancelled, &bid)["confirmed"], SIZE);
    assert_eq!(c.call(json!(["available", id])), false);
    eprintln!("group: same ID on 3 devices, 1/2 complete + waiting, 1/2 complete + cancelled");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_transfer() {
    if let Some(root) = child_path() {
        return child(root).await.unwrap();
    }
    let mut a = Device::spawn();
    let mut b = Device::spawn();
    let mut c = Device::spawn();
    let (port, link) = slow_link(b.port()).await;
    a.pair(&b, Some(port));
    b.pair(&a, None);
    assert!(a.call(json!(["file", c.id()])).is_null());
    assert_eq!(c.call(json!(["history", a.id()])), json!([]));
    direct(&mut a, &mut b, &c, &link);
    a.pair(&c, None);
    c.pair(&a, None);
    b.pair(&c, None);
    c.pair(&b, None);
    group(&mut a, &mut b, &mut c);
    // A document provider fails while the preview is already visible.
    let (aid, bid) = (a.id(), b.id());
    a.call(json!(["prepare", bid, "unavailable.dat"]));
    let preview = pending(&mut b, &aid, "unavailable.dat", &aid, "preparing");
    a.call(json!(["fail"]));
    let failed = pending(&mut a, &bid, "unavailable.dat", &bid, "failed");
    same_card(
        &preview,
        &pending(&mut b, &aid, "unavailable.dat", &aid, "failed"),
    );
    assert_eq!(preview["message"]["id"], failed["message"]["id"]);
    assert!(failed["localFile"].is_null());
    eprintln!(
        "provider failure: both devices retain the same failed attachment without a local path"
    );
}
