//! Version 1 wire protocol: 4-byte BE length + bounded Protobuf envelope.
//! Transport authentication is handled by TLS 1.3; no secret is sent in discovery.
use anyhow::{bail, ensure, Result};
use prost::Message as ProstMessage;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use uuid::Uuid;

pub const VERSION: u32 = 1;
pub const MAX_FRAME: usize = 512 * 1024;
pub const CHUNK: usize = 256 * 1024;
pub const MAX_TEXT: usize = 64 * 1024;
pub const MAX_FILE: u64 = 128 * 1024 * 1024 * 1024;
pub const DEFAULT_RECEIVE_MAX: u64 = 8 * 1024 * 1024 * 1024;
pub const MAX_GROUP_MEMBERS: usize = 32;
pub const ACK_READY: u32 = 1;
pub const ACK_DONE: u32 = 2;
pub const ACK_PENDING: u32 = 3;
pub const ACK_REJECTED: u32 = 4;
pub const FRAME_DEADLINE: Duration = Duration::from_secs(25);

#[derive(Clone, PartialEq, ProstMessage)]
pub struct Envelope {
    #[prost(uint32, tag = "1")]
    pub version: u32,
    #[prost(oneof = "envelope::Payload", tags = "2,3,4,5")]
    pub payload: Option<envelope::Payload>,
}
pub mod envelope {
    use super::{Ack, Delivery, FileChunk, GroupManifest};
    #[derive(Clone, PartialEq, prost::Oneof)]
    pub enum Payload {
        #[prost(message, tag = "2")]
        Delivery(Delivery),
        #[prost(message, tag = "3")]
        Ack(Ack),
        #[prost(message, tag = "4")]
        Chunk(FileChunk),
        #[prost(message, tag = "5")]
        GroupInvite(GroupManifest),
    }
}
#[derive(Clone, PartialEq, ProstMessage)]
pub struct Delivery {
    #[prost(message, optional, tag = "1")]
    pub message: Option<Message>,
    #[prost(message, optional, tag = "2")]
    pub group: Option<GroupManifest>,
}
#[derive(Clone, PartialEq, ProstMessage, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, tag = "2")]
    pub sender: String,
    #[prost(string, tag = "3")]
    pub group_id: String,
    #[prost(int64, tag = "4")]
    pub sent_at: i64,
    #[prost(string, tag = "5")]
    pub text: String,
    #[prost(string, tag = "6")]
    pub filename: String,
    #[prost(uint64, tag = "7")]
    pub file_size: u64,
    #[prost(string, tag = "8")]
    pub file_hash: String,
    #[prost(bool, tag = "9")]
    pub folder_archive: bool,
}
impl Message {
    pub fn is_file(&self) -> bool {
        !self.filename.is_empty()
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            Uuid::parse_str(&self.id).is_ok_and(|u| u.to_string() == self.id),
            "invalid message id"
        );
        ensure!(valid_id(&self.sender), "invalid sender");
        ensure!(
            self.group_id.is_empty()
                || (Uuid::parse_str(&self.group_id).is_ok_and(|u| u.to_string() == self.group_id)),
            "invalid group id"
        );
        ensure!(self.text.len() <= MAX_TEXT, "text too large");
        ensure!(
            self.sent_at > 0 && self.sent_at < 4_102_444_800_000,
            "invalid timestamp"
        );
        if self.is_file() {
            ensure!(safe_filename(&self.filename), "invalid attachment name");
            ensure!(
                self.file_size <= MAX_FILE && valid_id(&self.file_hash),
                "invalid attachment attributes"
            );
        } else {
            ensure!(
                !self.text.trim().is_empty()
                    && self.file_size == 0
                    && self.file_hash.is_empty()
                    && !self.folder_archive,
                "invalid text"
            );
        }
        Ok(())
    }
}
#[derive(Clone, PartialEq, ProstMessage)]
pub struct GroupManifest {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, tag = "2")]
    pub owner: String,
    #[prost(string, tag = "3")]
    pub title: String,
    #[prost(string, repeated, tag = "4")]
    pub members: Vec<String>,
    #[prost(uint32, tag = "5")]
    pub epoch: u32,
    #[prost(bytes = "vec", tag = "6")]
    pub signature: Vec<u8>,
}
impl GroupManifest {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            Uuid::parse_str(&self.id).is_ok_and(|u| u.to_string() == self.id),
            "invalid group id"
        );
        ensure!(
            self.title.trim() == self.title && !self.title.is_empty() && self.title.len() <= 128,
            "invalid group title"
        );
        ensure!(
            self.epoch == 1 && self.members.len() >= 2 && self.members.len() <= MAX_GROUP_MEMBERS,
            "invalid group size/epoch"
        );
        ensure!(
            valid_id(&self.owner) && self.members.contains(&self.owner),
            "invalid owner"
        );
        ensure!(
            self.members.iter().all(|s| valid_id(s))
                && self.members.windows(2).all(|p| p[0] < p[1]),
            "members must be sorted and unique"
        );
        ensure!(self.signature.len() == 64, "invalid signature length");
        Ok(())
    }
    pub fn unsigned_bytes(&self) -> Vec<u8> {
        let mut m = self.clone();
        m.signature.clear();
        let mut bytes = b"LanPeer Group Manifest v1\0".to_vec();
        bytes.extend(m.encode_to_vec());
        bytes
    }
}
#[derive(Clone, PartialEq, ProstMessage)]
pub struct Ack {
    #[prost(uint32, tag = "1")]
    pub status: u32,
    #[prost(uint64, tag = "2")]
    pub offset: u64,
    #[prost(string, tag = "3")]
    pub detail: String,
}
#[derive(Clone, PartialEq, ProstMessage)]
pub struct FileChunk {
    #[prost(uint64, tag = "1")]
    pub offset: u64,
    #[prost(bytes = "vec", tag = "2")]
    pub data: Vec<u8>,
}
pub fn valid_id(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub fn safe_filename(s: &str) -> bool {
    if s.is_empty()
        || s.len() > 240
        || s == "."
        || s == ".."
        || s.ends_with(' ')
        || s.ends_with('.')
        || s.chars()
            .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
    {
        return false;
    }
    let base = s
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches([' ', '.'])
        .to_ascii_uppercase();
    ![
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ]
    .contains(&base.as_str())
}
pub fn wrap(payload: envelope::Payload) -> Envelope {
    Envelope {
        version: VERSION,
        payload: Some(payload),
    }
}
pub fn ack(status: u32, offset: u64, detail: impl Into<String>) -> Envelope {
    wrap(envelope::Payload::Ack(Ack {
        status,
        offset,
        detail: detail.into(),
    }))
}
pub async fn read_frame<T: AsyncRead + Unpin>(io: &mut T) -> Result<Envelope> {
    tokio::time::timeout(FRAME_DEADLINE, async {
        let size = io.read_u32().await? as usize;
        ensure!(size > 0 && size <= MAX_FRAME, "invalid frame length");
        let mut bytes = vec![0; size];
        io.read_exact(&mut bytes).await?;
        let env = Envelope::decode(bytes.as_slice())?;
        ensure!(
            env.version == VERSION && env.payload.is_some(),
            "unsupported frame"
        );
        Ok(env)
    })
    .await?
}
pub async fn write_frame<T: AsyncWrite + Unpin>(io: &mut T, env: &Envelope) -> Result<()> {
    let len = env.encoded_len();
    if len == 0 || len > MAX_FRAME {
        bail!("outbound frame too large");
    }
    let bytes = env.encode_to_vec();
    tokio::time::timeout(FRAME_DEADLINE, async {
        io.write_u32(len as u32).await?;
        io.write_all(&bytes).await?;
        io.flush().await?;
        Ok(())
    })
    .await?
}
