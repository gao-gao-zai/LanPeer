use crate::protocol::{Envelope, GroupManifest, Message, DEFAULT_RECEIVE_MAX, MAX_FILE};
use anyhow::{ensure, Result};
use prost::Message as _;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub address: String,
    pub trusted: bool,
}
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: String,
    pub title: String,
    pub owner: String,
    pub members: Vec<String>,
}
impl From<GroupManifest> for Group {
    fn from(g: GroupManifest) -> Self {
        Self {
            id: g.id,
            title: g.title,
            owner: g.owner,
            members: g.members,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageView {
    pub row_id: i64,
    pub conversation: String,
    pub message: Message,
    pub local_file: Option<String>,
    pub owned: bool,
    pub outgoing: bool,
    pub delivered: u32,
    pub recipients: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub id: String,
    pub sender: String,
    pub name: String,
    pub size: u64,
    pub received: u64,
    pub status: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxView {
    pub message_id: String,
    pub peer_id: String,
    pub status: String,
    pub sent: u64,
    pub error: String,
    pub name: String,
    pub total: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub name: String,
    pub auto_receive: bool,
    pub max_receive_bytes: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub group: bool,
    pub last: String,
    pub updated: i64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub id: String,
    pub port: u16,
    pub settings: Settings,
    pub peers: Vec<Peer>,
    pub groups: Vec<Group>,
    pub conversations: Vec<Conversation>,
    pub offers: Vec<Offer>,
    pub outbox: Vec<OutboxView>,
}
pub(crate) struct Store {
    conn: Connection,
}
pub(crate) struct Queued {
    pub id: String,
    pub peer: String,
    pub envelope: Envelope,
    pub path: Option<PathBuf>,
    pub attempts: u32,
}
fn decode(blob: Vec<u8>) -> rusqlite::Result<Message> {
    Message::decode(blob.as_slice()).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            blob.len(),
            rusqlite::types::Type::Blob,
            Box::new(e),
        )
    })
}
fn read_view(row: &Row<'_>) -> rusqlite::Result<MessageView> {
    Ok(MessageView {
        row_id: row.get(0)?,
        conversation: row.get(1)?,
        message: decode(row.get(2)?)?,
        local_file: row.get(3)?,
        owned: row.get(4)?,
        outgoing: row.get(5)?,
        delivered: row.get(6)?,
        recipients: row.get(7)?,
    })
}
const VIEW_SQL: &str = "SELECT m.rowid,m.conversation,m.payload,m.local_file,m.owned,m.outgoing,
 (SELECT count(*) FROM outbox o WHERE o.message_id=m.id AND o.status='sent'),
 (SELECT count(*) FROM outbox o WHERE o.message_id=m.id) FROM messages m";
impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch("
            PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;
            CREATE TABLE IF NOT EXISTS settings(id INTEGER PRIMARY KEY CHECK(id=1), name TEXT NOT NULL, auto_receive INTEGER NOT NULL, max_receive INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS peers(id TEXT PRIMARY KEY,name TEXT NOT NULL,address TEXT NOT NULL,cert BLOB NOT NULL,trusted INTEGER NOT NULL DEFAULT 1);
            CREATE TABLE IF NOT EXISTS groups(id TEXT PRIMARY KEY,manifest BLOB NOT NULL);
            CREATE TABLE IF NOT EXISTS messages(id TEXT PRIMARY KEY, conversation TEXT NOT NULL, sender TEXT NOT NULL, payload BLOB NOT NULL, text TEXT NOT NULL, filename TEXT NOT NULL,
                at INTEGER NOT NULL, outgoing INTEGER NOT NULL, local_file TEXT, owned INTEGER NOT NULL);
            CREATE INDEX IF NOT EXISTS messages_conversation ON messages(conversation, at);
            CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(text, filename, content='messages', content_rowid='rowid');
            CREATE TRIGGER IF NOT EXISTS message_insert AFTER INSERT ON messages BEGIN
                INSERT INTO messages_fts(rowid,text,filename) VALUES(new.rowid,new.text,new.filename); END;
            CREATE TRIGGER IF NOT EXISTS message_delete AFTER DELETE ON messages BEGIN
                INSERT INTO messages_fts(messages_fts,rowid,text,filename) VALUES('delete',old.rowid,old.text,old.filename); END;
            CREATE TABLE IF NOT EXISTS outbox(seq INTEGER PRIMARY KEY AUTOINCREMENT,message_id TEXT NOT NULL,peer TEXT NOT NULL, envelope BLOB NOT NULL, path TEXT,
                status TEXT NOT NULL DEFAULT 'queued',sent INTEGER NOT NULL DEFAULT 0,error TEXT NOT NULL DEFAULT '', attempts INTEGER NOT NULL DEFAULT 0,next_attempt INTEGER NOT NULL DEFAULT 0,
                UNIQUE(message_id,peer));
            CREATE INDEX IF NOT EXISTS outbox_schedule ON outbox(status,next_attempt,seq);
            CREATE TABLE IF NOT EXISTS received_receipts(id TEXT PRIMARY KEY, conversation TEXT NOT NULL, payload_hash TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS offers(id TEXT PRIMARY KEY, sender TEXT NOT NULL,payload BLOB NOT NULL,name TEXT NOT NULL,size INTEGER NOT NULL,received INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL);
        ")?;
        conn.execute(
            "INSERT OR IGNORE INTO settings VALUES (1,'My device',1,?1)",
            [DEFAULT_RECEIVE_MAX],
        )?;
        // No item is lost by an interrupted connection. A pending item will restart/resume.
        conn.execute(
            "UPDATE outbox SET status='queued' WHERE status='sending'",
            [],
        )?;
        Ok(Self { conn })
    }
    pub fn settings(&self) -> Result<Settings> {
        Ok(self.conn.query_row(
            "SELECT name,auto_receive,max_receive FROM settings WHERE id=1",
            [],
            |r| {
                Ok(Settings {
                    name: r.get(0)?,
                    auto_receive: r.get(1)?,
                    max_receive_bytes: r.get(2)?,
                })
            },
        )?)
    }
    pub fn set_settings(&self, s: &Settings) -> Result<()> {
        ensure!(
            crate::identity::valid_name(&s.name) && s.max_receive_bytes <= MAX_FILE,
            "invalid settings"
        );
        self.conn.execute(
            "UPDATE settings SET name=?1,auto_receive=?2,max_receive=?3 WHERE id=1",
            params![s.name, s.auto_receive, s.max_receive_bytes],
        )?;
        Ok(())
    }
    pub fn add_peer(&self, p: &Peer, cert: &[u8]) -> Result<()> {
        if let Some(known) = self.cert(&p.id)? {
            ensure!(known == cert, "peer certificate changed");
        }
        self.conn.execute("INSERT INTO peers(id,name,address,cert,trusted) VALUES(?1,?2,?3,?4,1) ON CONFLICT(id) DO UPDATE SET name=excluded.name,address=excluded.address,trusted=1",params![p.id,p.name,p.address,cert])?;
        Ok(())
    }
    pub fn revoke_peer(&self, id: &str) -> Result<()> {
        ensure!(
            self.conn
                .execute("UPDATE peers SET trusted=0 WHERE id=?1 AND trusted=1", [id])?
                == 1,
            "peer already revoked or unknown"
        );
        self.conn.execute("UPDATE outbox SET status='cancelled',error='trust revoked' WHERE peer=?1 AND status!='sent'",[id])?;
        Ok(())
    }
    pub fn set_address(&self, id: &str, addr: &str) -> Result<()> {
        self.conn
            .execute("UPDATE peers SET address=?2 WHERE id=?1", params![id, addr])?;
        Ok(())
    }
    pub fn peer(&self, id: &str) -> Result<Option<Peer>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id,name,address,trusted FROM peers WHERE id=?1",
                [id],
                |r| {
                    Ok(Peer {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        address: r.get(2)?,
                        trusted: r.get(3)?,
                    })
                },
            )
            .optional()?)
    }
    pub fn peers(&self) -> Result<Vec<Peer>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id,name,address,trusted FROM peers ORDER BY name COLLATE NOCASE,id")?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Peer {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    address: r.get(2)?,
                    trusted: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
    pub fn cert(&self, id: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn
            .query_row(
                "SELECT cert FROM peers WHERE id=?1 AND trusted=1",
                [id],
                |r| r.get(0),
            )
            .optional()?)
    }
    pub fn certs(&self) -> Result<Vec<Vec<u8>>> {
        let mut stmt = self
            .conn
            .prepare("SELECT cert FROM peers WHERE trusted=1")?;
        let rows = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
    pub fn group(&self, id: &str) -> Result<Option<GroupManifest>> {
        let data: Option<Vec<u8>> = self
            .conn
            .query_row("SELECT manifest FROM groups WHERE id=?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        data.map(|d| GroupManifest::decode(d.as_slice()).map_err(Into::into))
            .transpose()
    }
    pub fn put_group(&self, g: &GroupManifest) -> Result<()> {
        let body = g.encode_to_vec();
        if let Some(old) = self.group(&g.id)? {
            ensure!(old == *g, "group manifest conflict");
            return Ok(());
        }
        self.conn
            .execute("INSERT INTO groups VALUES(?1,?2)", params![g.id, body])?;
        Ok(())
    }
    pub fn groups(&self) -> Result<Vec<Group>> {
        let mut stmt = self.conn.prepare("SELECT manifest FROM groups")?;
        let data = stmt
            .query_map([], |r| r.get::<_, Vec<u8>>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        data.iter()
            .map(|d| Ok(GroupManifest::decode(d.as_slice())?.into()))
            .collect()
    }
    pub fn add_group_and_queue(
        &mut self,
        g: &GroupManifest,
        self_id: &str,
        env: &Envelope,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO groups VALUES(?1,?2)",
            params![g.id, g.encode_to_vec()],
        )?;
        for peer in &g.members {
            if peer != self_id {
                tx.execute(
                    "INSERT INTO outbox(message_id,peer,envelope,path) VALUES(?1,?2,?3,NULL)",
                    params![format!("group:{}", g.id), peer, env.encode_to_vec()],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn put_outgoing(
        &mut self,
        msg: &Message,
        conversation: &str,
        path: Option<&str>,
        owned: bool,
        env: &Envelope,
        recipients: &[String],
    ) -> Result<()> {
        ensure!(!recipients.is_empty(), "no recipients");
        let tx = self.conn.transaction()?;
        tx.execute("INSERT INTO messages(id,conversation,sender,payload,text,filename,at,outgoing,local_file,owned) VALUES(?1,?2,?3,?4,?5,?6,?7,1,?8,?9)",
            params![msg.id,conversation,msg.sender,msg.encode_to_vec(),msg.text,msg.filename,msg.sent_at,path,owned])?;
        for peer in recipients {
            tx.execute(
                "INSERT INTO outbox(message_id,peer,envelope,path) VALUES(?1,?2,?3,?4)",
                params![msg.id, peer, env.encode_to_vec(), path],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn existing(&self, m: &Message, conversation: &str) -> Result<bool> {
        let receipt: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT conversation,payload_hash FROM received_receipts WHERE id=?1",
                [&m.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((chat, hash)) = receipt {
            ensure!(
                chat == conversation && hash == blake3::hash(&m.encode_to_vec()).to_hex().as_str(),
                "message id conflict"
            );
            return Ok(true);
        }
        let old: Option<(Vec<u8>, String, bool)> = self
            .conn
            .query_row(
                "SELECT payload,conversation,outgoing FROM messages WHERE id=?1",
                [&m.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        if let Some((body, chat, outgoing)) = old {
            ensure!(
                !outgoing && chat == conversation && body == m.encode_to_vec(),
                "message id conflict"
            );
            return Ok(true);
        }
        Ok(false)
    }
    pub fn put_incoming(
        &mut self,
        m: &Message,
        conversation: &str,
        path: Option<&str>,
    ) -> Result<()> {
        if self.existing(m, conversation)? {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        tx.execute("INSERT INTO messages(id,conversation,sender,payload,text,filename,at,outgoing,local_file,owned) VALUES(?1,?2,?3,?4,?5,?6,?7,0,?8,1)",
            params![m.id,conversation,m.sender,m.encode_to_vec(),m.text,m.filename,m.sent_at,path])?;
        tx.execute(
            "INSERT OR IGNORE INTO received_receipts VALUES(?1,?2,?3)",
            params![
                m.id,
                conversation,
                blake3::hash(&m.encode_to_vec()).to_hex().to_string()
            ],
        )?;
        tx.execute("DELETE FROM offers WHERE id=?1", [&m.id])?;
        tx.commit()?;
        Ok(())
    }
    pub fn offer(&self, m: &Message, auto: bool) -> Result<String> {
        let existing: Option<(Vec<u8>, String)> = self
            .conn
            .query_row(
                "SELECT payload,status FROM offers WHERE id=?1",
                [&m.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((body, status)) = existing {
            ensure!(body == m.encode_to_vec(), "offer id conflict");
            return Ok(status);
        }
        let count: i64 = self.conn.query_row(
            "SELECT count(*) FROM offers WHERE status!='declined'",
            [],
            |r| r.get(0),
        )?;
        ensure!(count < 256, "too many pending file offers");
        let state = if auto { "approved" } else { "pending" };
        self.conn.execute(
            "INSERT INTO offers(id,sender,payload,name,size,status) VALUES(?1,?2,?3,?4,?5,?6)",
            params![
                m.id,
                m.sender,
                m.encode_to_vec(),
                m.filename,
                m.file_size,
                state
            ],
        )?;
        Ok(state.into())
    }
    pub fn offer_set(&self, id: &str, approve: bool) -> Result<()> {
        let state = if approve { "approved" } else { "declined" };
        ensure!(
            self.conn.execute(
                "UPDATE offers SET status=?2 WHERE id=?1 AND status='pending'",
                params![id, state]
            )? == 1,
            "offer is not pending"
        );
        Ok(())
    }
    pub fn progress_in(&self, id: &str, got: u64) -> Result<()> {
        self.conn.execute(
            "UPDATE offers SET received=?2 WHERE id=?1",
            params![id, got],
        )?;
        Ok(())
    }
    pub fn next(&self) -> Result<Option<Queued>> {
        let item=self.conn.query_row("SELECT message_id,peer,envelope,path,attempts FROM outbox WHERE status='queued' AND next_attempt<=?1 ORDER BY seq LIMIT 1",[now()],
            |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Vec<u8>>(2)?,r.get::<_,Option<String>>(3)?,r.get::<_,u32>(4)?))).optional()?;
        if let Some((id, peer, bytes, path, attempts)) = item {
            self.conn.execute(
                "UPDATE outbox SET status='sending' WHERE message_id=?1 AND peer=?2",
                params![id, peer],
            )?;
            return Ok(Some(Queued {
                id,
                peer,
                envelope: Envelope::decode(bytes.as_slice())?,
                path: path.map(PathBuf::from),
                attempts,
            }));
        }
        Ok(None)
    }
    pub fn is_sending(&self, id: &str, peer: &str) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT status='sending' FROM outbox WHERE message_id=?1 AND peer=?2",
                params![id, peer],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(false))
    }
    pub fn progress_out(&self, id: &str, peer: &str, sent: u64) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE outbox SET sent=?3 WHERE message_id=?1 AND peer=?2 AND status='sending'",
            params![id, peer, sent],
        )?;
        Ok(n == 1)
    }
    pub fn finish(&self, q: &Queued, state: &str, error: &str) -> Result<()> {
        let delay = 2_i64.pow((q.attempts + 1).min(5)) * 1000;
        self.conn.execute("UPDATE outbox SET status=?3,error=?4,attempts=attempts+1,next_attempt=?5 WHERE message_id=?1 AND peer=?2 AND status='sending'",
            params![q.id,q.peer,state,error.chars().take(240).collect::<String>(),now()+delay])?;
        Ok(())
    }
    pub fn control(&self, id: &str, peer: &str, action: &str) -> Result<()> {
        let sql= match action { "pause"=>"UPDATE outbox SET status='paused' WHERE message_id=?1 AND peer=?2 AND status IN ('sending','queued')",
          "resume"=>"UPDATE outbox SET status='queued',next_attempt=0,attempts=0,error='' WHERE message_id=?1 AND peer=?2 AND status IN ('paused','rejected','queued','cancelled')",
          "cancel"=>"UPDATE outbox SET status='cancelled' WHERE message_id=?1 AND peer=?2 AND status IN ('paused','queued','sending','rejected')",
          _=>anyhow::bail!("unknown transfer action") };
        ensure!(
            self.conn.execute(sql, params![id, peer])? == 1,
            "transfer unavailable"
        );
        Ok(())
    }
    pub fn messages(
        &self,
        conversation: &str,
        before: Option<i64>,
        limit: usize,
        query: &str,
    ) -> Result<Vec<MessageView>> {
        // The substring path handles CJK text; FTS5 provides word-indexed search as well.
        let lim = limit.clamp(1, 200);
        let phrase = format!("\"{}\"", query.replace('"', "\"\""));
        let sql=format!("{VIEW_SQL} WHERE m.conversation=?1 AND m.rowid<?2 AND (?3='' OR instr(lower(m.text),lower(?3))>0 OR instr(lower(m.filename),lower(?3))>0 OR m.rowid IN(SELECT rowid FROM messages_fts WHERE messages_fts MATCH ?4)) ORDER BY m.rowid DESC LIMIT ?5");
        let mut s = self.conn.prepare(&sql)?;
        let rows = s
            .query_map(
                params![conversation, before.unwrap_or(i64::MAX), query, phrase, lim],
                read_view,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().rev().collect())
    }
    pub fn find_message(&self, id: &str) -> Result<Option<MessageView>> {
        let sql = format!("{VIEW_SQL} WHERE m.id=?1");
        Ok(self.conn.query_row(&sql, [id], read_view).optional()?)
    }
    pub fn delete_message(&mut self, id: &str) -> Result<Option<MessageView>> {
        let Some(row) = self.find_message(id)? else {
            return Ok(None);
        };
        let tx = self.conn.transaction()?;
        let count:i64=tx.query_row("SELECT count(*) FROM outbox WHERE message_id=?1 AND status IN('sending','queued','paused')",[id],|r|r.get(0))?;
        ensure!(
            count == 0,
            "cancel pending transfers before deleting their message"
        );
        tx.execute("DELETE FROM outbox WHERE message_id=?1", [id])?;
        tx.execute("DELETE FROM messages WHERE id=?1", [id])?;
        tx.commit()?;
        Ok(Some(row))
    }
    pub fn snapshot(&self, id: &str, port: u16) -> Result<Snapshot> {
        let peers = self.peers()?;
        let groups = self.groups()?;
        let mut conversations: Vec<Conversation> = peers
            .iter()
            .map(|p| Conversation {
                id: p.id.clone(),
                title: p.name.clone(),
                group: false,
                last: String::new(),
                updated: 0,
            })
            .collect();
        conversations.extend(groups.iter().map(|g| Conversation {
            id: g.id.clone(),
            title: g.title.clone(),
            group: true,
            last: String::new(),
            updated: 0,
        }));
        for c in &mut conversations {
            let p:Option<(String,String,i64)>=self.conn.query_row("SELECT text,filename,at FROM messages WHERE conversation=?1 ORDER BY rowid DESC LIMIT 1",[&c.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
            if let Some((text, file, at)) = p {
                c.last = if file.is_empty() {
                    text.chars().take(90).collect()
                } else {
                    format!("📎 {file}")
                };
                c.updated = at;
            }
        }
        conversations.sort_by(|a, b| b.updated.cmp(&a.updated).then(a.title.cmp(&b.title)));
        let mut stmt=self.conn.prepare("SELECT id,sender,name,size,received,status FROM offers WHERE status!='declined' LIMIT 256")?;
        let offers = stmt
            .query_map([], |r| {
                Ok(Offer {
                    id: r.get(0)?,
                    sender: r.get(1)?,
                    name: r.get(2)?,
                    size: r.get(3)?,
                    received: r.get(4)?,
                    status: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut stmt=self.conn.prepare("SELECT o.message_id,o.peer,o.status,o.sent,o.error,m.payload FROM outbox o LEFT JOIN messages m ON m.id=o.message_id WHERE o.status!='sent' ORDER BY o.seq DESC LIMIT 256")?;
        let outbox = stmt
            .query_map([], |r| {
                let msg: Option<Vec<u8>> = r.get(5)?;
                let msg = msg.map(decode).transpose()?;
                let (name, total) = match msg {
                    Some(m) if m.is_file() => (m.filename, m.file_size),
                    Some(_) => (String::from("文本消息"), 0),
                    None => (String::from("群组邀请"), 0),
                };
                Ok(OutboxView {
                    message_id: r.get(0)?,
                    peer_id: r.get(1)?,
                    status: r.get(2)?,
                    sent: r.get(3)?,
                    error: r.get(4)?,
                    name,
                    total,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Snapshot {
            id: id.into(),
            port,
            settings: self.settings()?,
            peers,
            groups,
            conversations,
            offers,
            outbox,
        })
    }
    pub fn backup_paths(&self) -> Result<Vec<PathBuf>> {
        let mut stmt = self
            .conn
            .prepare("SELECT local_file FROM messages WHERE owned=1 AND local_file IS NOT NULL")?;
        let paths = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(paths.into_iter().map(PathBuf::from).collect())
    }
    pub fn backup_db(&self, to: &Path) -> Result<()> {
        self.conn.backup(rusqlite::DatabaseName::Main, to, None)?;
        Ok(())
    }
}
