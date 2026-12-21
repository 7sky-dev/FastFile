//! Application messages exchanged inside the encrypted channel.
//!
//! Encoding: `u8 type || payload`. Control messages carry JSON (easy to evolve and debug, and
//! validated after parsing). DATA carries a compact binary header, because it is sent thousands
//! of times per second.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};

use crate::compression;
use crate::constants::{MAX_PREVIEW_BYTES, MAX_PREVIEWS, MAX_TEXT_BYTES};
use crate::error::{Error, Result};

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceType {
    Desktop,
    Laptop,
    Mobile,
    Tablet,
    Server,
    Other,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub alias: String,
    pub device_type: DeviceType,
    pub platform: String,
    pub app_version: String,
}

impl DeviceInfo {
    pub(crate) fn validate(&self) -> Result<()> {
        check_len("alias", &self.alias, 1, 64)?;
        check_displayable("alias", &self.alias)?;
        check_len("platform", &self.platform, 0, 32)?;
        check_len("appVersion", &self.app_version, 0, 32)
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMeta {
    pub index: u32,
    pub name: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    /// Last modification time of the source, in milliseconds since the Unix epoch. Senders that
    /// support resuming always set it; together with name and size it identifies a partial file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<u64>,
}

/// Where the sender should continue a file the receiver already has the beginning of.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumePoint {
    pub file_index: u32,
    pub offset: u64,
}

/// A small JPEG of an offered photo, shown before the receiver decides.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub file_index: u32,
    /// The JPEG, base64-encoded (it goes straight into a `data:` URL).
    pub jpeg: String,
}

/// One protocol message. See `docs/PROTOCOL.md` §4.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum Message {
    Auth {
        identity_key: String,
        signature: String,
        device: DeviceInfo,
    },
    Offer {
        transfer_id: String,
        files: Vec<FileMeta>,
        /// Chunk compression the sender can use, best first. Older senders send none.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        compression: Vec<String>,
        /// A DETAILS message follows (a text, photo previews). Without files, it must.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        details: bool,
    },
    /// What the offer has besides file names: a text message and photo thumbnails. A new
    /// device gets it only once the sender's user has confirmed the pairing code, so a
    /// machine in the middle never sees it.
    Details {
        transfer_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        previews: Vec<Preview>,
    },
    Accept {
        transfer_id: String,
        /// Files to continue instead of sending from the start. Empty for a fresh transfer.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        resume: Vec<ResumePoint>,
        /// The offered compression the receiver picked; without it, every chunk is plain DATA.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        compression: Option<String>,
    },
    Reject {
        transfer_id: String,
        reason: String,
    },
    /// A chunk of file data. On the wire it is DATA, or DATA_ZSTD when compressed; it is
    /// always decoded to the original bytes.
    #[serde(skip)]
    Data {
        file_index: u32,
        chunk: Vec<u8>,
    },
    FileEnd {
        file_index: u32,
        sha256: String,
    },
    FileResult {
        file_index: u32,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    Cancel {
        reason: String,
    },
    /// Instead of OFFER: "pair with me", proving the initiator scanned the receiver's QR code.
    Pair {
        token: String,
    },
    /// The token matched; both sides now trust each other.
    Paired {},
}

const TYPE_AUTH: u8 = 0x02;
const TYPE_OFFER: u8 = 0x10;
const TYPE_ACCEPT: u8 = 0x11;
const TYPE_REJECT: u8 = 0x12;
const TYPE_DATA: u8 = 0x13;
const TYPE_FILE_END: u8 = 0x14;
const TYPE_FILE_RESULT: u8 = 0x15;
const TYPE_CANCEL: u8 = 0x16;
const TYPE_PAIR: u8 = 0x17;
const TYPE_PAIRED: u8 = 0x18;
const TYPE_DATA_ZSTD: u8 = 0x19;
const TYPE_DETAILS: u8 = 0x1a;

const DATA_HEADER_LENGTH: usize = 5;

impl Message {
    fn type_code(&self) -> u8 {
        match self {
            Self::Auth { .. } => TYPE_AUTH,
            Self::Offer { .. } => TYPE_OFFER,
            Self::Details { .. } => TYPE_DETAILS,
            Self::Accept { .. } => TYPE_ACCEPT,
            Self::Reject { .. } => TYPE_REJECT,
            Self::Data { .. } => TYPE_DATA,
            Self::FileEnd { .. } => TYPE_FILE_END,
            Self::FileResult { .. } => TYPE_FILE_RESULT,
            Self::Cancel { .. } => TYPE_CANCEL,
            Self::Pair { .. } => TYPE_PAIR,
            Self::Paired {} => TYPE_PAIRED,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Auth { .. } => "AUTH",
            Self::Offer { .. } => "OFFER",
            Self::Details { .. } => "DETAILS",
            Self::Accept { .. } => "ACCEPT",
            Self::Reject { .. } => "REJECT",
            Self::Data { .. } => "DATA",
            Self::FileEnd { .. } => "FILE_END",
            Self::FileResult { .. } => "FILE_RESULT",
            Self::Cancel { .. } => "CANCEL",
            Self::Pair { .. } => "PAIR",
            Self::Paired {} => "PAIRED",
        }
    }

    /// Appends the encoded message to `buffer` (lets the channel encrypt in place, without copies).
    pub fn encode_into(&self, buffer: &mut Vec<u8>) {
        if let Self::Data { file_index, chunk } = self {
            Self::encode_data_into(buffer, *file_index, chunk);
        } else {
            buffer.push(self.type_code());
            serde_json::to_writer(buffer, self).expect("control messages always serialize");
        }
    }

    /// Appends a DATA message without first building a [`Message`] (and copying the chunk).
    pub fn encode_data_into(buffer: &mut Vec<u8>, file_index: u32, chunk: &[u8]) {
        Self::encode_chunk_into(buffer, TYPE_DATA, file_index, chunk);
    }

    /// Appends a DATA_ZSTD message: a chunk already compressed as one zstd frame.
    pub(crate) fn encode_compressed_data_into(buffer: &mut Vec<u8>, file_index: u32, frame: &[u8]) {
        Self::encode_chunk_into(buffer, TYPE_DATA_ZSTD, file_index, frame);
    }

    fn encode_chunk_into(buffer: &mut Vec<u8>, code: u8, file_index: u32, bytes: &[u8]) {
        buffer.push(code);
        buffer.extend_from_slice(&file_index.to_be_bytes());
        buffer.extend_from_slice(bytes);
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut buffer = Vec::new();
        self.encode_into(&mut buffer);
        buffer
    }

    pub fn decode(mut bytes: Vec<u8>) -> Result<Self> {
        let Some(&code) = bytes.first() else {
            return Err(Error::violation("empty message"));
        };
        if code == TYPE_DATA || code == TYPE_DATA_ZSTD {
            if bytes.len() < DATA_HEADER_LENGTH {
                return Err(Error::violation("truncated DATA message"));
            }
            let file_index = u32::from_be_bytes(bytes[1..5].try_into().expect("4 bytes"));
            let chunk = if code == TYPE_DATA {
                bytes.drain(..DATA_HEADER_LENGTH); // Reuses the allocation: no copy of the chunk.
                bytes
            } else {
                // Done here, on the connection's reader task, in parallel with writing to disk.
                compression::decompress(&bytes[DATA_HEADER_LENGTH..])?
            };
            return Ok(Self::Data { file_index, chunk });
        }
        let message: Self = serde_json::from_slice(&bytes[1..])
            .map_err(|error| Error::violation(format!("invalid message: {error}")))?;
        if message.type_code() != code {
            return Err(Error::violation("message type does not match its code"));
        }
        message.validate()?;
        Ok(message)
    }

    /// Bounds that serde's types alone do not express.
    fn validate(&self) -> Result<()> {
        match self {
            Self::Auth { identity_key, signature, device } => {
                check_hex("identityKey", identity_key, 32)?;
                check_hex("signature", signature, 64)?;
                device.validate()
            }
            Self::Offer { transfer_id, files, compression, details } => {
                check_len("transferId", transfer_id, 1, 64)?;
                if compression.len() > 8 || compression.iter().any(|name| name.len() > 32) {
                    return Err(Error::violation("too many or too long compression names"));
                }
                if (files.is_empty() && !details) || files.len() > 10_000 {
                    return Err(Error::violation("an offer must contain details or 1 to 10000 files"));
                }
                for (position, file) in files.iter().enumerate() {
                    if file.index as usize != position {
                        return Err(Error::violation("files must be numbered 0..n-1 in order"));
                    }
                    check_len("file name", &file.name, 1, 1024)?;
                    check_displayable("file name", &file.name)?;
                    if file.mime_type.as_ref().is_some_and(|mime| mime.len() > 128) {
                        return Err(Error::violation("mimeType is too long"));
                    }
                }
                Ok(())
            }
            Self::Details { transfer_id, text, previews } => {
                check_len("transferId", transfer_id, 1, 64)?;
                if text.as_ref().is_some_and(|text| text.is_empty() || text.len() > MAX_TEXT_BYTES) {
                    return Err(Error::violation(format!("text must be 1..={MAX_TEXT_BYTES} bytes")));
                }
                // Whether the indices fit the offer is checked by the receiver, which knows it.
                if previews.len() > MAX_PREVIEWS || previews.windows(2).any(|p| p[0].file_index >= p[1].file_index) {
                    return Err(Error::violation("previews must be few, unique and in file order"));
                }
                previews.iter().try_for_each(Preview::validate)
            }
            Self::Accept { transfer_id, resume, compression } => {
                check_len("transferId", transfer_id, 1, 64)?;
                if compression.as_ref().is_some_and(|name| name.len() > 32) {
                    return Err(Error::violation("compression name is too long"));
                }
                // Indices must be strictly increasing; whether they fit the offer is checked by
                // the sender, which knows it.
                if resume.len() > 10_000 || resume.windows(2).any(|pair| pair[0].file_index >= pair[1].file_index) {
                    return Err(Error::violation("resume points must be unique and in file order"));
                }
                Ok(())
            }
            Self::Reject { transfer_id, reason } => {
                check_len("transferId", transfer_id, 1, 64)?;
                check_len("reason", reason, 0, 256)
            }
            Self::FileEnd { sha256, .. } => check_hex("sha256", sha256, 32),
            Self::FileResult { error, .. } => error.as_deref().map_or(Ok(()), |e| check_len("error", e, 0, 256)),
            Self::Cancel { reason } => check_len("reason", reason, 0, 256),
            Self::Pair { token } => check_hex("token", token, 16),
            Self::Paired {} | Self::Data { .. } => Ok(()),
        }
    }
}

impl Preview {
    /// The JPEG bytes. Checked on arrival: decodes, is small, and starts like a JPEG.
    pub fn bytes(&self) -> Result<Vec<u8>> {
        if self.jpeg.len() > MAX_PREVIEW_BYTES.div_ceil(3) * 4 {
            return Err(Error::violation("preview is too large"));
        }
        let bytes = BASE64.decode(&self.jpeg).map_err(|_| Error::violation("preview is not base64"))?;
        if !bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            return Err(Error::violation("preview is not a JPEG"));
        }
        Ok(bytes)
    }

    pub fn new(file_index: u32, jpeg: &[u8]) -> Self {
        Self { file_index, jpeg: BASE64.encode(jpeg) }
    }

    fn validate(&self) -> Result<()> {
        self.bytes().map(drop)
    }
}

fn check_len(field: &str, value: &str, min: usize, max: usize) -> Result<()> {
    let length = value.chars().count();
    if (min..=max).contains(&length) {
        Ok(())
    } else {
        Err(Error::violation(format!("{field} must be {min}..={max} characters")))
    }
}

/// Characters that make text look like something else: control characters, and the bidi
/// controls behind "invoice<U+202E>fdp.exe" showing as "invoiceexe.pdf".
pub fn is_deceptive(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// `text` with every [`is_deceptive`] character replaced by `_`, for names we send.
pub fn neutralize(text: &str) -> String {
    text.chars().map(|c| if is_deceptive(c) { '_' } else { c }).collect()
}

/// Names shown to the user must look like what they are.
fn check_displayable(field: &str, value: &str) -> Result<()> {
    if value.chars().any(is_deceptive) {
        return Err(Error::violation(format!("{field} contains control or bidi characters")));
    }
    Ok(())
}

fn check_hex(field: &str, value: &str, bytes: usize) -> Result<()> {
    let valid = value.len() == bytes * 2 && value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if valid { Ok(()) } else { Err(Error::violation(format!("{field} must be {bytes} bytes of lowercase hex"))) }
}

/// Truncates a human-readable reason to what the protocol allows.
pub(crate) fn reason(text: &str) -> String {
    text.chars().take(256).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(message: &Message) -> Message {
        Message::decode(message.encode()).unwrap()
    }

    #[test]
    fn control_messages_round_trip_with_the_documented_json() {
        let offer = Message::Offer {
            transfer_id: "abc".into(),
            files: vec![FileMeta { index: 0, name: "a.txt".into(), size: 3, mime_type: None, modified: None }],
            compression: vec![],
            details: false,
        };
        assert_eq!(round_trip(&offer), offer);
        let json = String::from_utf8(offer.encode()[1..].to_vec()).unwrap();
        assert_eq!(json, r#"{"type":"offer","transferId":"abc","files":[{"index":0,"name":"a.txt","size":3}]}"#);

        for message in [
            Message::Offer {
                transfer_id: "abc".into(),
                files: vec![FileMeta { index: 0, name: "a".into(), size: 1, mime_type: None, modified: Some(5) }],
                compression: vec!["zstd".into()],
                details: false,
            },
            Message::Offer { transfer_id: "abc".into(), files: vec![], compression: vec![], details: true },
            Message::Details { transfer_id: "abc".into(), text: Some("https://example.com".into()), previews: vec![] },
            Message::Details {
                transfer_id: "abc".into(),
                text: None,
                previews: vec![Preview::new(0, &[0xff, 0xd8, 0xff, 0xe0]), Preview::new(3, &[0xff, 0xd8, 0xff, 0xdb])],
            },
            Message::Accept { transfer_id: "abc".into(), resume: vec![], compression: None },
            Message::Accept {
                transfer_id: "abc".into(),
                resume: vec![ResumePoint { file_index: 0, offset: 7 }, ResumePoint { file_index: 2, offset: 1 }],
                compression: Some("zstd".into()),
            },
            Message::Reject { transfer_id: "abc".into(), reason: "busy".into() },
            Message::FileEnd { file_index: 0, sha256: "ab".repeat(32) },
            Message::FileResult { file_index: 0, ok: false, error: Some("SHA-256 mismatch".into()) },
            Message::Cancel { reason: "user".into() },
            Message::Pair { token: "0f".repeat(16) },
            Message::Paired {},
        ] {
            assert_eq!(round_trip(&message), message);
        }
    }

    #[test]
    fn data_is_a_compact_binary_frame() {
        let message = Message::Data { file_index: 258, chunk: vec![9, 8, 7] };
        assert_eq!(message.encode(), vec![TYPE_DATA, 0, 0, 1, 2, 9, 8, 7]);
        assert_eq!(round_trip(&message), message);
    }

    #[test]
    fn compressed_data_decodes_to_the_original_chunk() {
        let chunk = b"hello hello hello hello ".repeat(100);
        let frame = zstd::bulk::compress(&chunk, 1).unwrap();
        let mut bytes = Vec::new();
        Message::encode_compressed_data_into(&mut bytes, 7, &frame);
        assert_eq!(bytes[0], TYPE_DATA_ZSTD);
        assert_eq!(Message::decode(bytes).unwrap(), Message::Data { file_index: 7, chunk });
        let mut garbage = vec![TYPE_DATA_ZSTD, 0, 0, 0, 7];
        garbage.extend_from_slice(b"not zstd");
        assert!(matches!(Message::decode(garbage), Err(Error::ProtocolViolation(_))));
    }

    #[test]
    fn rejects_malformed_messages() {
        let cases: Vec<Vec<u8>> = vec![
            vec![],
            vec![0xff],
            [&[TYPE_ACCEPT][..], b"{oops"].concat(),
            [&[TYPE_OFFER][..], br#"{"type":"offer"}"#].concat(),
            [&[TYPE_ACCEPT][..], br#"{"type":"cancel","reason":"x"}"#].concat(),
            [&[TYPE_OFFER][..], br#"{"type":"offer","transferId":"x","files":[{"index":0,"name":"a","size":-1}]}"#]
                .concat(),
            [&[TYPE_OFFER][..], br#"{"type":"offer","transferId":"x","files":[{"index":1,"name":"a","size":1}]}"#]
                .concat(),
            [&[TYPE_FILE_END][..], br#"{"type":"file-end","fileIndex":0,"sha256":"zz"}"#].concat(),
            [&[TYPE_OFFER][..], br#"{"type":"offer","transferId":"x","files":[]}"#].concat(),
            [&[TYPE_DETAILS][..], br#"{"type":"details","transferId":"x","text":""}"#].concat(),
            // "photo<RLO>gpj.exe" would show as "photoexe.jpg".
            [
                &[TYPE_OFFER][..],
                "{\"type\":\"offer\",\"transferId\":\"x\",\"files\":[{\"index\":0,\"name\":\"photo\u{202e}gpj.exe\",\"size\":1}]}".as_bytes(),
            ]
            .concat(),
            // Not a JPEG ("GIF8"), not base64, out of order.
            [&[TYPE_DETAILS][..], br#"{"type":"details","transferId":"x","previews":[{"fileIndex":0,"jpeg":"R0lGOA=="}]}"#]
                .concat(),
            [&[TYPE_DETAILS][..], br#"{"type":"details","transferId":"x","previews":[{"fileIndex":0,"jpeg":"!!"}]}"#]
                .concat(),
            [
                &[TYPE_DETAILS][..],
                br#"{"type":"details","transferId":"x","previews":[{"fileIndex":1,"jpeg":"/9j/"},{"fileIndex":0,"jpeg":"/9j/"}]}"#,
            ]
            .concat(),
            [
                &[TYPE_ACCEPT][..],
                br#"{"type":"accept","transferId":"x","resume":[{"fileIndex":1,"offset":1},{"fileIndex":1,"offset":2}]}"#,
            ]
            .concat(),
        ];
        for bytes in cases {
            assert!(matches!(Message::decode(bytes.clone()), Err(Error::ProtocolViolation(_))), "accepted {bytes:?}");
        }
    }
}
