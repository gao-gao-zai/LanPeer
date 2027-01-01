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
// These are never sent unless both ends explicitly opted in on this connection.
pub const ACK_WRITTEN: u32 = 5;
pub const ACK_VERIFYING: u32 = 6;
pub const FRAME_DEADLINE: Duration = Duration::from_secs(25);

#[derive(Clone, PartialEq, ProstMessage)]
pub struct Envelope {
    #[prost(uint32, tag = "1")]
    pub version: u32,
    #[prost(oneof = "envelope::Payload", tags = "2,3,4,5,7")]
    pub payload: Option<envelope::Payload>,
    // Delivery requests write receipts. READY accepts. On Chunk, this flag
    // requests a checkpoint. Other version-1 peers ignore both new fields.
    #[prost(bool, tag = "6")]
    pub live: bool,
    // Orders best-effort notices and formal offers arriving on separate
    // connections. This does not affect the immutable message or its hash.
    #[prost(uint64, tag = "8")]
    pub revision: u64,
}
pub mod envelope {
    use super::{Ack, Delivery, FileChunk, GroupManifest, TransferNotice};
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
        #[prost(message, tag = "7")]
        Notice(TransferNotice),
    }
}
/// Sent on its own authenticated connection. A notice can never grant
/// approval, receive data, or satisfy a delivery acknowledgement.
#[derive(Clone, PartialEq, ProstMessage)]
pub struct TransferNotice {
    #[prost(message, optional, tag = "1")]
    pub message: Option<Message>,
    #[prost(message, optional, tag = "2")]
    pub group: Option<GroupManifest>,
    #[prost(string, tag = "3")]
    pub phase: String,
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
        self.validate_fields(false)
    }
    pub(crate) fn validate_notice(&self, phase: &str) -> Result<()> {
        ensure!(
            matches!(
                phase,
                "preparing" | "packing" | "failed" | "paused" | "cancelled" | "resume"
            ),
            "unknown transfer notice"
        );
        ensure!(
            self.is_file() && self.text.is_empty(),
            "file metadata required"
        );
        self.validate_fields(true)
    }
    fn validate_fields(&self, notice: bool) -> Result<()> {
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
                self.file_size <= MAX_FILE
                    && (valid_id(&self.file_hash) || (notice && self.file_hash.is_empty())),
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
        live: false,
        revision: 0,
    }
}
pub fn ack(status: u32, offset: u64, detail: impl Into<String>) -> Envelope {
    wrap(envelope::Payload::Ack(Ack {
        status,
        offset,
        detail: detail.into(),
    }))
}
pub(crate) fn file_ack(status: u32, offset: u64, detail: &str, live: bool) -> Envelope {
    let mut frame = ack(status, offset, detail);
    frame.live = live;
    frame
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

#[cfg(test)]
mod tests {
    use super::*;

    // Source-compatible subset of the v0.3.6 wire schema, with no notice,
    // live negotiation or revision fields. Legacy peers never receive a
    // standalone notice on a connection carrying a formal delivery.
    #[derive(Clone, PartialEq, ProstMessage)]
    struct LegacyEnvelope {
        #[prost(uint32, tag = "1")]
        version: u32,
        #[prost(oneof = "LegacyPayload", tags = "2,3,4,5")]
        payload: Option<LegacyPayload>,
    }
    #[derive(Clone, PartialEq, prost::Oneof)]
    enum LegacyPayload {
        #[prost(message, tag = "2")]
        Delivery(Delivery),
        #[prost(message, tag = "3")]
        Ack(Ack),
        #[prost(message, tag = "4")]
        Chunk(FileChunk),
        #[prost(message, tag = "5")]
        GroupInvite(GroupManifest),
    }

    fn metadata() -> Message {
        Message {
            id: Uuid::new_v4().to_string(),
            sender: "a".repeat(64),
            filename: "sample.bin".into(),
            sent_at: 1_700_000_000_000,
            ..Default::default()
        }
    }

    #[test]
    fn legacy_delivery_and_ack_never_negotiate_receipts_accidentally() {
        let mut message = metadata();
        message.file_hash = "b".repeat(64);
        let delivery = Delivery {
            message: Some(message),
            group: None,
        };
        let mut new = wrap(envelope::Payload::Delivery(delivery.clone()));
        new.live = true;
        new.revision = 42;
        let old = LegacyEnvelope::decode(new.encode_to_vec().as_slice()).unwrap();
        assert_eq!(old.version, VERSION);
        assert_eq!(old.payload, Some(LegacyPayload::Delivery(delivery)));
        let roundtrip = Envelope::decode(old.encode_to_vec().as_slice()).unwrap();
        assert!(!roundtrip.live);
        assert_eq!(roundtrip.revision, 0);
        assert_eq!(roundtrip.payload, new.payload);

        let response = file_ack(ACK_READY, 17, "", true);
        let old = LegacyEnvelope::decode(response.encode_to_vec().as_slice()).unwrap();
        let legacy_ack = Envelope::decode(old.encode_to_vec().as_slice()).unwrap();
        assert_eq!(legacy_ack, ack(ACK_READY, 17, ""));
        assert!(!legacy_ack.live);
    }

    #[test]
    fn notice_is_metadata_only_and_never_an_offer() {
        let mut m = metadata();
        assert!(m.validate_notice("preparing").is_ok());
        assert!(m.validate().is_err()); // No hash: never valid for a real transfer.
        for phase in ["received", "approved", "sent", "verifying"] {
            assert!(m.validate_notice(phase).is_err());
        }
        let frame = wrap(envelope::Payload::Notice(TransferNotice {
            message: Some(m.clone()),
            group: None,
            phase: "preparing".into(),
        }));
        assert!(LegacyEnvelope::decode(frame.encode_to_vec().as_slice())
            .unwrap()
            .payload
            .is_none());
        m.text = "not file metadata".into();
        assert!(m.validate_notice("paused").is_err());
        m.text.clear();
        m.filename = "directory/sample.bin".into();
        assert!(m.validate_notice("packing").is_err());
    }
}
