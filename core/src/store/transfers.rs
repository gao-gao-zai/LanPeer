//! A preview owns the same chat row as its eventual verified attachment.
//! It has no local path or receipt and cannot itself authorize a download.
//! Queue/offer byte counters stay authoritative. This table carries only
//! information that the legacy queues could not represent.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferState {
    pub peer_id: String,
    pub status: String,
    pub bytes: u64,
    pub confirmed: Option<u64>,
    pub live: Option<bool>,
    pub resuming: bool,
    pub error: String,
}

const SCHEMA: &str = "
 CREATE TABLE IF NOT EXISTS transfer_state (
    id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    peer TEXT NOT NULL, phase TEXT NOT NULL,
    confirmed INTEGER, live INTEGER, resuming INTEGER NOT NULL DEFAULT 0,
    error TEXT NOT NULL DEFAULT '', revision INTEGER NOT NULL DEFAULT 0,
    updated INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(id,peer)
 );
 CREATE INDEX IF NOT EXISTS transfer_previews ON messages(id)
    WHERE local_file IS NULL AND filename!='';
 -- In-memory connection claims outlive a rapid pause / resume until the
 -- prior writer actually exits. Process death clears them automatically.
 CREATE TEMP TABLE delivery_claims(peer TEXT PRIMARY KEY,id TEXT NOT NULL);
";

pub(super) fn preview_matches(old: &Message, new: &Message) -> bool {
    old.sender == new.sender
        && old.id == new.id
        && old.group_id == new.group_id
        && old.filename == new.filename
        && old.folder_archive == new.folder_archive
        && old.sent_at == new.sent_at
        && (old.file_hash.is_empty() || new.file_hash.is_empty() || old == new)
}

fn insert_placeholder(conn: &Connection, m: &Message, chat: &str, outgoing: bool) -> Result<()> {
    conn.execute(
        "INSERT INTO messages(id,conversation,sender,payload,text,filename,at,outgoing,owned)
        VALUES(?1,?2,?3,?4,'',?5,?6,?7,0)",
        params![
            m.id,
            chat,
            m.sender,
            m.encode_to_vec(),
            m.filename,
            m.sent_at,
            outgoing
        ],
    )?;
    Ok(())
}

impl Store {
    pub(super) fn setup_transfers(&mut self) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute_batch(SCHEMA)?;
        tx.execute(
            "UPDATE transfer_state SET phase='interrupted',error='等待重新连接'
            WHERE phase IN ('receiving','verifying','sending','confirming')",
            [],
        )?;
        tx.execute(
            "UPDATE transfer_state SET phase=CASE WHEN
            (SELECT outgoing FROM messages WHERE messages.id=transfer_state.id)
            THEN 'failed' ELSE 'interrupted' END,error='准备过程已中断'
            WHERE phase IN ('preparing','packing')",
            [],
        )?;
        // Existing 0.3.6 pending offers had no row in messages. Migrate only
        // these live requests, never resurrect deleted files or old declines.
        let old = {
            let mut stmt = tx.prepare(
                "SELECT payload,status FROM offers f
                WHERE status IN ('pending','approved') AND NOT EXISTS
                (SELECT 1 FROM messages WHERE id=f.id) AND NOT EXISTS
                (SELECT 1 FROM received_receipts WHERE id=f.id)",
            )?;
            let rows = stmt
                .query_map([], |r| Ok((decode(r.get(0)?)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        };
        for (m, state) in old {
            let chat = if m.group_id.is_empty() {
                &m.sender
            } else {
                &m.group_id
            };
            insert_placeholder(&tx, &m, chat, false)?;
            let phase = if state == "pending" {
                "waiting"
            } else {
                "interrupted"
            };
            tx.execute(
                "INSERT INTO transfer_state(id,peer,phase) VALUES(?1,?2,?3)",
                params![m.id, m.sender, phase],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn notify(&self) {
        self.changes
            .send_modify(|counter| *counter = counter.wrapping_add(1));
    }
    pub fn events(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changes.subscribe()
    }

    pub fn start_file(
        &mut self,
        m: &Message,
        chat: &str,
        peers: &[String],
        phase: &str,
    ) -> Result<()> {
        ensure!(!peers.is_empty(), "no destination");
        let tx = self.conn.transaction()?;
        insert_placeholder(&tx, m, chat, true)?;
        for peer in peers {
            ensure!(
                tx.execute(
                    "INSERT INTO transfer_state(id,peer,phase,updated)
                SELECT ?1,?2,?3,?4 WHERE EXISTS(SELECT 1 FROM peers WHERE id=?2 AND trusted=1)",
                    params![m.id, peer, phase, now()]
                )? == 1,
                "recipient no longer trusted"
            );
        }
        tx.commit()?;
        self.notify();
        Ok(())
    }

    pub fn preparation_failed(&self, id: &str, discard: bool) -> Result<()> {
        if discard {
            // An invalid forwarded source or a competing reissue never won
            // permission to enqueue. Discard only this unclaimed placeholder.
            self.conn.execute(
                "DELETE FROM messages WHERE id=?1 AND outgoing=1 AND local_file IS NULL
                  AND filename!='' AND NOT EXISTS (SELECT 1 FROM outbox WHERE message_id=?1)",
                [id],
            )?;
        } else {
            self.conn.execute("UPDATE transfer_state SET phase='failed',error='准备文件失败，请检查原文件和存储空间'
                WHERE id=?1 AND phase IN ('preparing','packing')",[id])?;
        }
        self.notify();
        Ok(())
    }

    pub fn preview_active(&self, id: &str, peer: &str, phase: &str) -> Result<bool> {
        let active = self
            .conn
            .query_row(
                "SELECT CASE
            WHEN ?3 IN ('preparing','packing') THEN (t.phase IN ('preparing','packing') OR
                (o.status='queued' AND o.attempts=0))
            WHEN ?3='resume' THEN o.status IN ('queued','sending')
            WHEN ?3='failed' THEN t.phase='failed'
            ELSE o.status=?3 END FROM transfer_state t JOIN peers p ON p.id=t.peer AND p.trusted=1
            LEFT JOIN outbox o ON o.message_id=t.id AND o.peer=t.peer
            WHERE t.id=?1 AND t.peer=?2",
                params![id, peer, phase],
                |r| r.get::<_, Option<bool>>(0),
            )
            .optional()?
            .flatten()
            .unwrap_or(false);
        Ok(active)
    }

    pub fn preview_in(
        &mut self,
        m: &Message,
        chat: &str,
        phase: &str,
        revision: u64,
    ) -> Result<()> {
        ensure!(
            matches!(
                phase,
                "preparing" | "packing" | "failed" | "paused" | "cancelled" | "resume" | "rejected"
            ),
            "unknown transfer notification"
        );
        ensure!(self.cert(&m.sender)?.is_some(), "untrusted sender");
        ensure!(
            m.is_file() && m.text.is_empty() && crate::protocol::safe_filename(&m.filename),
            "invalid preview"
        );
        if self.conn.query_row("SELECT EXISTS(SELECT 1 FROM received_receipts WHERE id=?1) OR EXISTS(SELECT 1 FROM offers WHERE id=?1 AND status='declined')",[&m.id],|r|r.get::<_,bool>(0))? {return Ok(())}
        let tx = self.conn.transaction()?;
        let old=tx.query_row("SELECT payload,conversation,outgoing,local_file IS NOT NULL FROM messages WHERE id=?1",
            [&m.id],|r|Ok((decode(r.get(0)?)?,r.get::<_,String>(1)?,r.get::<_,bool>(2)?,r.get::<_,bool>(3)?))).optional()?;
        if let Some((prior, conversation, outgoing, done)) = old {
            ensure!(
                !outgoing && conversation == chat && preview_matches(&prior, m),
                "conflicting transfer preview"
            );
            if done || matches!(phase, "preparing" | "packing") {
                return Ok(());
            }
        } else {
            if phase == "resume" {
                return Ok(());
            }
            let count:i64=tx.query_row("SELECT count(*) FROM transfer_state t JOIN messages m ON m.id=t.id
                WHERE m.local_file IS NULL AND m.outgoing=0 AND t.phase IN ('packing','preparing') AND t.updated>?1",
                [now()-600_000],|r|r.get(0))?;
            ensure!(count < 256, "too many pending previews");
            insert_placeholder(&tx, m, chat, false)?;
        }
        let state = if phase == "resume" { "queued" } else { phase };
        let n=tx.execute("INSERT INTO transfer_state(id,peer,phase,revision,updated,live) VALUES(?1,?2,?3,?4,?5,?4>0)
            ON CONFLICT(id,peer) DO UPDATE SET phase=excluded.phase,revision=excluded.revision,updated=excluded.updated,
            live=excluded.live,error='' WHERE phase NOT IN ('rejected','received') AND excluded.revision>revision",
            params![m.id,m.sender,state,revision,now()])?;
        if n > 0 && phase == "rejected" {
            tx.execute(
                "UPDATE transfer_state SET error='超过接收大小上限' WHERE id=?1",
                [&m.id],
            )?;
        }
        tx.commit()?;
        if n > 0 {
            self.notify()
        }
        Ok(())
    }

    pub fn incoming_state(
        &self,
        id: &str,
        phase: &str,
        offset: Option<u64>,
        error: &str,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let n = tx.execute(
            "UPDATE transfer_state SET phase=?2,error=?3,updated=?4,
            resuming=CASE WHEN ?2='receiving' THEN COALESCE(?5,0)>0 ELSE resuming END
            WHERE id=?1 AND phase NOT IN ('paused','cancelled','rejected','received')",
            params![
                id,
                phase,
                error.chars().take(150).collect::<String>(),
                now(),
                offset
            ],
        )?;
        if let Some(bytes) = offset {
            tx.execute(
                "UPDATE offers SET received=?2 WHERE id=?1 AND status='approved'",
                params![id, bytes],
            )?;
        }
        tx.commit()?;
        if n > 0 {
            self.notify()
        }
        Ok(())
    }

    pub fn outgoing_state(
        &self,
        id: &str,
        peer: &str,
        phase: &str,
        confirmed: Option<u64>,
        live: Option<bool>,
    ) -> Result<()> {
        let n = self.conn.execute(
            "INSERT INTO transfer_state(id,peer,phase,confirmed,live,updated,resuming)
            SELECT ?1,?2,?3,?4,?5,?6,(?3='sending' AND COALESCE(?4,0)>0)
            WHERE EXISTS(SELECT 1 FROM outbox WHERE message_id=?1 AND peer=?2 AND status='sending')
            AND EXISTS(SELECT 1 FROM messages WHERE id=?1 AND filename!='')
            ON CONFLICT(id,peer) DO UPDATE SET phase=?3,confirmed=COALESCE(?4,confirmed),
            live=COALESCE(?5,live),updated=?6,error='',resuming=CASE WHEN ?3='sending'
            AND phase!='sending' THEN COALESCE(?4,0)>0 ELSE resuming END",
            params![id, peer, phase, confirmed, live, now()],
        )?;
        if n > 0 {
            self.notify()
        }
        Ok(())
    }

    pub fn enrich(&self, row: &mut MessageView) -> Result<()> {
        if !row.message.is_file() {
            return Ok(());
        }
        let m = &row.message;
        if row.outgoing {
            // Read all children, including delivered group members that are
            // intentionally absent from the actionable outbox snapshot.
            let mut stmt = self.conn.prepare_cached(
                "SELECT peer,status,sent,error FROM outbox
                WHERE message_id=?1 ORDER BY seq",
            )?;
            let items = stmt.query_map([&m.id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, u64>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            for item in items {
                let (peer, status, sent, error) = item?;
                row.transfers
                    .push(self.state(&m.id, &peer, &status, sent, m.file_size, &error)?);
            }
            if row.transfers.is_empty() && row.local_file.is_none() {
                let mut stmt = self
                    .conn
                    .prepare_cached("SELECT peer FROM transfer_state WHERE id=?1 ORDER BY peer")?;
                for peer in stmt.query_map([&m.id], |r| r.get::<_, String>(0))? {
                    row.transfers
                        .push(self.state(&m.id, &peer?, "preview", 0, m.file_size, "")?);
                }
                row.recipients = row.transfers.len() as u32;
            }
        } else {
            let (status, bytes) = if row.local_file.is_some() {
                ("received".to_owned(), m.file_size)
            } else {
                self.conn
                    .query_row(
                        "SELECT status,received FROM offers WHERE id=?1",
                        [&m.id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?
                    .unwrap_or(("preview".to_owned(), 0))
            };
            row.transfers
                .push(self.state(&m.id, &m.sender, &status, bytes, m.file_size, "")?);
        }
        Ok(())
    }

    fn state(
        &self,
        id: &str,
        peer: &str,
        status: &str,
        bytes: u64,
        total: u64,
        err: &str,
    ) -> Result<TransferState> {
        let mut t = self
            .conn
            .prepare_cached(
                "SELECT phase,confirmed,live,resuming,error,updated
                FROM transfer_state WHERE id=?1 AND peer=?2",
            )?
            .query_row(params![id, peer], |r| {
                let mut phase = r.get::<_, String>(0)?;
                let mut error = r.get::<_, String>(4)?;
                if matches!(phase.as_str(), "preparing" | "packing")
                    && r.get::<_, i64>(5)? < now() - 600_000
                    && r.get::<_, Option<bool>>(2)? == Some(true)
                {
                    phase = "interrupted".into();
                    error = "等待发送方重新连接".into();
                }
                Ok(TransferState {
                    peer_id: peer.into(),
                    status: phase,
                    bytes,
                    confirmed: r.get(1)?,
                    live: r.get(2)?,
                    resuming: r.get(3)?,
                    error,
                })
            })
            .optional()?
            .unwrap_or_else(|| TransferState {
                peer_id: peer.into(),
                status: status.into(),
                bytes,
                confirmed: None,
                live: None,
                resuming: false,
                error: String::new(),
            });
        let phase = t.status.as_str();
        t.status = match status {
            "sent" => {
                t.bytes = total;
                t.confirmed = Some(total);
                "sent"
            }
            "received" => {
                t.bytes = total;
                "received"
            }
            "declined" if phase == "failed" => "failed",
            "declined" => "rejected",
            "rejected" if err.contains("content hash mismatch") => "failed",
            "preview" => phase,
            "pending" | "approved"
                if matches!(phase, "paused" | "cancelled" | "failed" | "rejected") =>
            {
                phase
            }
            "pending" => "waiting",
            "approved" if matches!(phase, "interrupted" | "receiving" | "verifying") => phase,
            "approved" => "approved",
            "queued" if err == "awaiting receiver approval" => "waiting",
            "queued"
                if err.contains("outgoing file")
                    || err.contains("No such file")
                    || err.contains("系统找不到") =>
            {
                "failed"
            }
            "queued" if !err.is_empty() => "interrupted",
            "queued" => "queued",
            "sending" if matches!(phase, "confirming" | "verifying" | "sending" | "waiting") => {
                phase
            }
            "sending" => "queued",
            s => s,
        }
        .to_owned();
        if !err.is_empty() && t.status != "waiting" {
            t.error = err.into()
        }
        if matches!(t.status.as_str(), "sent" | "received" | "reissued") {
            t.error.clear()
        }
        Ok(t)
    }

    pub fn task_states(&self, offers: &mut Vec<Offer>, outbox: &mut Vec<OutboxView>) -> Result<()> {
        for o in offers.iter_mut() {
            o.transfer = Some(self.state(&o.id, &o.sender, &o.status, o.received, o.size, "")?);
        }
        for o in outbox.iter_mut() {
            if o.is_file {
                o.transfer = Some(self.state(
                    &o.message_id,
                    &o.peer_id,
                    &o.status,
                    o.sent,
                    o.total,
                    &o.error,
                )?)
            }
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT m.payload,m.outgoing,t.peer FROM messages m
            JOIN transfer_state t ON t.id=m.id WHERE m.local_file IS NULL AND m.filename!=''
            AND NOT EXISTS (SELECT 1 FROM offers f WHERE f.id=m.id)
            AND t.phase IN ('preparing','packing','failed','paused','queued','interrupted')
            ORDER BY m.rowid DESC",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let m = decode(row.get(0)?)?;
            let peer: String = row.get(2)?;
            let transfer = Some(self.state(&m.id, &peer, "preview", 0, m.file_size, "")?);
            if row.get::<_, bool>(1)? {
                outbox.push(OutboxView {
                    message_id: m.id,
                    peer_id: peer,
                    status: "preview".into(),
                    sent: 0,
                    error: String::new(),
                    name: m.filename,
                    total: m.file_size,
                    transfer,
                    is_file: true,
                });
            } else {
                offers.push(Offer {
                    id: m.id,
                    sender: peer,
                    name: m.filename,
                    size: m.file_size,
                    received: 0,
                    status: "preview".into(),
                    transfer,
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (Store, Message) {
        let db = Store::open(Path::new(":memory:")).unwrap();
        let sender = "ab".repeat(32);
        db.add_peer(
            &Peer {
                id: sender.clone(),
                name: "接收端测试".into(),
                address: "127.0.0.1:1".into(),
                trusted: true,
            },
            b"fixture",
        )
        .unwrap();
        let m = Message {
            id: uuid::Uuid::new_v4().to_string(),
            sender,
            filename: "归档.zip".into(),
            sent_at: now(),
            file_size: 10,
            folder_archive: true,
            file_hash: "cd".repeat(32),
            ..Default::default()
        };
        (db, m)
    }
    #[test]
    fn preview_has_no_permission_or_receipt_and_uses_one_searchable_row() -> Result<()> {
        let (mut db, m) = fixture();
        let mut early = m.clone();
        early.file_size = 0;
        early.file_hash.clear();
        db.preview_in(&early, &m.sender, "packing", 1)?;
        let base = db.messages(&m.sender, None, 20, "归档")?.pop().unwrap();
        assert_eq!(base.transfers[0].status, "packing");
        assert!(base.local_file.is_none() && !db.existing(&m, &m.sender)?);
        assert!(db.offer_set(&m.id, true, Path::new("unused")).is_err());
        assert_eq!(db.offer(&m, false, 3)?, "pending");
        db.preview_in(&early, &m.sender, "packing", 1)?;
        db.preview_in(&m, &m.sender, "cancelled", 2)?;
        let card = db.messages(&m.sender, None, 20, "")?.pop().unwrap();
        assert_eq!(card.row_id, base.row_id);
        assert_eq!(card.transfers[0].status, "waiting");
        assert_eq!(card.message.file_size, 10);
        assert!(card.local_file.is_none());
        db.offer_set(&m.id, true, Path::new("unused"))?;
        db.incoming_state(&m.id, "receiving", Some(4), "")?;
        db.preview_in(&m, &m.sender, "paused", 5)?;
        db.incoming_state(&m.id, "interrupted", None, "closed")?;
        assert_eq!(
            db.messages(&m.sender, None, 20, "")?[0].transfers[0].status,
            "paused"
        );
        assert!(db.offer(&m, true, 4).is_err());
        assert_eq!(db.offer(&m, false, 6)?, "approved");
        db.incoming_state(&m.id, "verifying", Some(10), "")?;
        assert!(!db.existing(&m, &m.sender)?);
        assert!(db.find_message(&m.id)?.unwrap().local_file.is_none());
        db.put_incoming(&m, &m.sender, Some("test-fixture"))?;
        db.preview_in(&m, &m.sender, "cancelled", 7)?;
        let rows = db.messages(&m.sender, None, 20, "归档")?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].row_id, base.row_id);
        assert_eq!(rows[0].transfers[0].status, "received");
        assert!(db.existing(&m, &m.sender)?);
        db.delete_message(&m.id, |_| Ok(()))?;
        db.preview_in(&early, &m.sender, "packing", 9)?;
        assert!(db.messages(&m.sender, None, 20, "")?.is_empty());
        Ok(())
    }

    #[test]
    fn damaged_payload_cannot_be_opened_and_does_not_claim_user_declined() -> Result<()> {
        let (mut db, m) = fixture();
        let folder = tempfile::tempdir()?;
        let part = folder.path().join("fixture.part");
        std::fs::write(&part, b"bad")?;
        db.offer(&m, true, 1)?;
        db.reject_corrupt(&m.id, &part)?;
        assert!(!part.exists());
        let card = db.messages(&m.sender, None, 20, "")?.pop().unwrap();
        assert_eq!(card.transfers[0].status, "failed");
        assert!(card.local_file.is_none() && !db.existing(&m, &m.sender)?);
        assert_eq!(db.offer(&m, true, 2)?, "declined");
        Ok(())
    }

    #[test]
    fn live_writer_claim_outlasts_quick_pause_resume() -> Result<()> {
        let db = Store::open(Path::new(":memory:"))?;
        db.conn.execute("INSERT INTO outbox(message_id,peer,envelope) VALUES('first','a',X''),('second','a',X''),('other','b',X'')",[])?;
        let q = db.next()?.unwrap();
        db.control("first", "a", "pause")?;
        db.control("first", "a", "resume")?;
        assert_eq!(db.next()?.unwrap().id, "other");
        assert!(db.next()?.is_none());
        db.finish(&q, "queued", "stopped")?;
        assert_eq!(db.next()?.unwrap().id, "first");
        Ok(())
    }
}
