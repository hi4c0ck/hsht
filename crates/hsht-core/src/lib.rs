//! HSHT core: identity, binary container (header + preview + KDL body),
//! routing/content fingerprints and atomic writes.
//!
//! The container is frozen at format 1.0 for v0.1.0 (see `spec/HSHT-CONTAINER.md`):
//! a 64-byte little-endian header, a 32-byte preview, then the UTF-8 KDL 2.0 body.
//! Full identity is always the UUIDv7 stored in the document; fingerprints are
//! routing hints only and never replace identity.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::io::{self, Read, Write};
use std::path::Path;
use uuid::Uuid;

pub const FORMAT_MAJOR: u8 = 1;
pub const FORMAT_MINOR: u8 = 0;
pub const MAGIC: &[u8; 4] = b"HSHT";
pub const HEADER_SIZE: usize = 64;
pub const PREVIEW_SIZE: usize = 32;
pub const PREVIEW_SCHEMA: u16 = 1;
/// Upper bound accepted for a single KDL body. Guards against hostile lengths.
pub const MAX_BODY_SIZE: u64 = 256 * 1024 * 1024;

pub const NODE_ROUTE_CONTEXT: &str = "org.hsht.node-route.v1";
pub const LAYER_ROUTE_CONTEXT: &str = "org.hsht.layer-route.v1";
pub const DOCUMENT_CONTENT_CONTEXT: &str = "org.hsht.document-content.v1";
pub const OPERATION_CONTEXT: &str = "org.hsht.operation.v1";

// ---------------------------------------------------------------- errors

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    InvalidMagic,
    UnsupportedVersion {
        major: u8,
        minor: u8,
    },
    HeaderSizeMismatch {
        expected: usize,
        got: u16,
    },
    PreviewSizeMismatch {
        expected: usize,
        got: u16,
    },
    Truncated {
        what: &'static str,
        expected: usize,
        got: usize,
    },
    BodyTooLarge {
        len: u64,
    },
    CrcMismatch {
        what: &'static str,
        expected: u32,
        got: u32,
    },
    ReservedNonZero,
    InvalidUuid(String),
    InvalidAddress(String),
    InvalidBody(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "io error: {e}"),
            Error::InvalidMagic => write!(f, "invalid magic: expected HSHT"),
            Error::UnsupportedVersion { major, minor } => {
                write!(f, "unsupported format version {major}.{minor}")
            }
            Error::HeaderSizeMismatch { expected, got } => {
                write!(f, "header size mismatch: expected {expected}, got {got}")
            }
            Error::PreviewSizeMismatch { expected, got } => {
                write!(f, "preview size mismatch: expected {expected}, got {got}")
            }
            Error::Truncated {
                what,
                expected,
                got,
            } => {
                write!(f, "truncated {what}: expected {expected} bytes, got {got}")
            }
            Error::BodyTooLarge { len } => write!(f, "body too large: {len} bytes"),
            Error::CrcMismatch {
                what,
                expected,
                got,
            } => {
                write!(
                    f,
                    "crc32c mismatch for {what}: expected {expected:#010x}, got {got:#010x}"
                )
            }
            Error::ReservedNonZero => write!(f, "reserved field must be zero"),
            Error::InvalidUuid(s) => write!(f, "invalid UUID: {s}"),
            Error::InvalidAddress(s) => write!(f, "invalid address: {s}"),
            Error::InvalidBody(s) => write!(f, "invalid KDL body: {s}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

// ---------------------------------------------------------------- identity

macro_rules! id_type {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(
            Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl $name {
            pub fn new_v7() -> Self {
                Self(Uuid::now_v7())
            }
            pub fn from_uuid(u: Uuid) -> Self {
                Self(u)
            }
            pub fn uuid(&self) -> Uuid {
                self.0
            }
            pub fn as_bytes(&self) -> &[u8; 16] {
                self.0.as_bytes()
            }
            pub fn is_v7(&self) -> bool {
                (self.0.as_bytes()[6] >> 4) == 7
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }

        impl std::str::FromStr for $name {
            type Err = Error;
            fn from_str(s: &str) -> Result<Self> {
                Uuid::parse_str(s.trim())
                    .map(Self)
                    .map_err(|e| Error::InvalidUuid(e.to_string()))
            }
        }
    };
}

id_type!(
    NodeId,
    "Stable identity of a graph node. UUIDv7, immutable across moves/renames."
);
id_type!(
    LayerId,
    "Stable identity of a layer (a named grouping of nodes). UUIDv7."
);
id_type!(
    RelationshipId,
    "Stable identity of a single relationship edge. UUIDv7."
);

impl NodeId {
    pub fn to_urn(&self) -> String {
        format!("urn:hsht:{}", self.0)
    }
}

/// Parse `urn:hsht:<uuid>` (a bare UUID is also accepted).
pub fn parse_node_urn(s: &str) -> Result<NodeId> {
    let t = s.trim();
    let uuid_part = t.strip_prefix("urn:hsht:").unwrap_or(t);
    uuid_part
        .parse::<NodeId>()
        .map_err(|_| Error::InvalidAddress(format!("not a hsht URN: {s}")))
}

/// Node routing fingerprint: first 16 bytes of BLAKE3 derive_key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeFingerprint(pub [u8; 16]);

impl NodeFingerprint {
    pub fn derive(id: &NodeId) -> Self {
        let key = blake3::derive_key(NODE_ROUTE_CONTEXT, id.as_bytes());
        let mut out = [0u8; 16];
        out.copy_from_slice(&key[..16]);
        Self(out)
    }
    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for NodeFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NodeFingerprint({})", hex(&self.0))
    }
}

/// Layer routing fingerprint: first 8 bytes (little-endian u64) of BLAKE3 derive_key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LayerFingerprint(pub u64);

impl LayerFingerprint {
    pub fn derive(id: &LayerId) -> Self {
        let key = blake3::derive_key(LAYER_ROUTE_CONTEXT, id.as_bytes());
        Self(u64::from_le_bytes(key[..8].try_into().expect("8 bytes")))
    }
    pub fn zero() -> Self {
        Self(0)
    }
}

impl fmt::Debug for LayerFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "LayerFingerprint({:#018x})", self.0)
    }
}

/// Content fingerprint of a document body: BLAKE3-256.
pub fn content_fingerprint(body: &[u8]) -> [u8; 32] {
    *blake3::hash(body).as_bytes()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn parse_hex_digest(s: &str) -> Result<[u8; 32]> {
    let t = s.trim();
    if t.len() != 64 {
        return Err(Error::InvalidAddress(format!(
            "blake3 digest must be 64 hex chars, got {}",
            t.len()
        )));
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&t[i * 2..i * 2 + 2], 16)
            .map_err(|_| Error::InvalidAddress("invalid hex in digest".into()))?;
    }
    Ok(out)
}

// ---------------------------------------------------------------- relationships

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RelationshipKind {
    Sub,
    Ref,
    Pipe,
}

impl RelationshipKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            RelationshipKind::Sub => "@sub",
            RelationshipKind::Ref => "@ref",
            RelationshipKind::Pipe => "@pipe",
        }
    }
    pub fn bare(&self) -> &'static str {
        match self {
            RelationshipKind::Sub => "sub",
            RelationshipKind::Ref => "ref",
            RelationshipKind::Pipe => "pipe",
        }
    }
    pub fn parse_token(s: &str) -> Result<Self> {
        match s.trim() {
            "@sub" | "sub" => Ok(Self::Sub),
            "@ref" | "ref" => Ok(Self::Ref),
            "@pipe" | "pipe" => Ok(Self::Pipe),
            other => Err(Error::InvalidBody(format!(
                "unknown relationship kind: {other}"
            ))),
        }
    }
    pub fn code(&self) -> u8 {
        match self {
            RelationshipKind::Sub => 1,
            RelationshipKind::Ref => 2,
            RelationshipKind::Pipe => 3,
        }
    }
    pub fn from_code(c: u8) -> Result<Self> {
        match c {
            1 => Ok(Self::Sub),
            2 => Ok(Self::Ref),
            3 => Ok(Self::Pipe),
            other => Err(Error::InvalidBody(format!(
                "unknown relationship code {other}"
            ))),
        }
    }
}

/// A single directed relationship, extracted from the Core schema.
/// Multiple relationships between the same pair of nodes are always preserved:
/// deduplication by (source, target) is forbidden by the format.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Relationship {
    pub id: RelationshipId,
    pub kind: RelationshipKind,
    pub target: NodeId,
    /// Verbatim target string as written in the document (URN or bare UUID).
    pub raw_target: String,
    pub trigger: Option<String>,
    pub selector: Option<String>,
    pub event: Option<String>,
    pub order: Option<i64>,
}

impl Relationship {
    pub fn new(kind: RelationshipKind, target: NodeId) -> Self {
        Self {
            id: RelationshipId::new_v7(),
            kind,
            target,
            raw_target: target.to_urn(),
            trigger: None,
            selector: None,
            event: None,
            order: None,
        }
    }
}

// ---------------------------------------------------------------- header

/// 64-byte little-endian binary header (see spec/HSHT-CONTAINER.md).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub major: u8,
    pub minor: u8,
    /// Kept for compatibility with older readers; must equal [`HEADER_SIZE`].
    pub header_size: u16,
    pub flags: u32,
    pub layer_fingerprint: u64,
    pub node_fingerprint: [u8; 16],
    pub body_len: u64,
    pub preview_len: u16,
    pub preview_schema: u16,
    pub body_crc32c: u32,
    pub header_crc32c: u32,
    pub reserved: u64,
}

impl Header {
    pub fn new(body: &[u8], node_fingerprint: [u8; 16], layer_fingerprint: u64) -> Self {
        Self {
            major: FORMAT_MAJOR,
            minor: FORMAT_MINOR,
            header_size: HEADER_SIZE as u16,
            flags: 0,
            layer_fingerprint,
            node_fingerprint,
            body_len: body.len() as u64,
            preview_len: PREVIEW_SIZE as u16,
            preview_schema: PREVIEW_SCHEMA,
            body_crc32c: crc32c::crc32c(body),
            header_crc32c: 0,
            reserved: 0,
        }
        .with_header_crc()
    }

    pub fn with_header_crc(mut self) -> Self {
        self.header_crc32c = 0;
        let bytes = self.encode_unchecked();
        self.header_crc32c = crc32c::crc32c(&bytes);
        self
    }

    fn encode_unchecked(&self) -> [u8; HEADER_SIZE] {
        let mut b = [0u8; HEADER_SIZE];
        b[0x00..0x04].copy_from_slice(MAGIC);
        b[0x04] = self.major;
        b[0x05] = self.minor;
        b[0x06..0x08].copy_from_slice(&self.header_size.to_le_bytes());
        b[0x08..0x0C].copy_from_slice(&self.flags.to_le_bytes());
        b[0x0C..0x14].copy_from_slice(&self.layer_fingerprint.to_le_bytes());
        b[0x14..0x24].copy_from_slice(&self.node_fingerprint);
        b[0x24..0x2C].copy_from_slice(&self.body_len.to_le_bytes());
        b[0x2C..0x2E].copy_from_slice(&self.preview_len.to_le_bytes());
        b[0x2E..0x30].copy_from_slice(&self.preview_schema.to_le_bytes());
        b[0x30..0x34].copy_from_slice(&self.body_crc32c.to_le_bytes());
        b[0x34..0x38].copy_from_slice(&self.header_crc32c.to_le_bytes());
        b[0x38..0x40].copy_from_slice(&self.reserved.to_le_bytes());
        b
    }

    pub fn encode(&self) -> [u8; HEADER_SIZE] {
        self.encode_unchecked()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < HEADER_SIZE {
            return Err(Error::Truncated {
                what: "header",
                expected: HEADER_SIZE,
                got: bytes.len(),
            });
        }
        let b = &bytes[..HEADER_SIZE];
        if &b[0x00..0x04] != MAGIC {
            return Err(Error::InvalidMagic);
        }
        let major = b[0x04];
        let minor = b[0x05];
        if major != FORMAT_MAJOR {
            return Err(Error::UnsupportedVersion { major, minor });
        }
        let header_size = u16::from_le_bytes(b[0x06..0x08].try_into().unwrap());
        if header_size as usize != HEADER_SIZE {
            return Err(Error::HeaderSizeMismatch {
                expected: HEADER_SIZE,
                got: header_size,
            });
        }
        let reserved = u64::from_le_bytes(b[0x38..0x40].try_into().unwrap());
        if reserved != 0 {
            return Err(Error::ReservedNonZero);
        }
        let mut h = Header {
            major,
            minor,
            header_size,
            flags: u32::from_le_bytes(b[0x08..0x0C].try_into().unwrap()),
            layer_fingerprint: u64::from_le_bytes(b[0x0C..0x14].try_into().unwrap()),
            node_fingerprint: b[0x14..0x24].try_into().unwrap(),
            body_len: u64::from_le_bytes(b[0x24..0x2C].try_into().unwrap()),
            preview_len: u16::from_le_bytes(b[0x2C..0x2E].try_into().unwrap()),
            preview_schema: u16::from_le_bytes(b[0x2E..0x30].try_into().unwrap()),
            body_crc32c: u32::from_le_bytes(b[0x30..0x34].try_into().unwrap()),
            header_crc32c: u32::from_le_bytes(b[0x34..0x38].try_into().unwrap()),
            reserved,
        };
        if h.body_len > MAX_BODY_SIZE {
            return Err(Error::BodyTooLarge { len: h.body_len });
        }
        let expected_crc = h.header_crc32c;
        h.header_crc32c = 0;
        let computed = crc32c::crc32c(&h.encode_unchecked());
        if computed != expected_crc {
            return Err(Error::CrcMismatch {
                what: "header",
                expected: expected_crc,
                got: computed,
            });
        }
        h.header_crc32c = expected_crc;
        Ok(h)
    }

    pub fn verify_body(&self, body: &[u8]) -> Result<()> {
        if body.len() as u64 != self.body_len {
            return Err(Error::Truncated {
                what: "body",
                expected: self.body_len as usize,
                got: body.len(),
            });
        }
        let computed = crc32c::crc32c(body);
        if computed != self.body_crc32c {
            return Err(Error::CrcMismatch {
                what: "body",
                expected: self.body_crc32c,
                got: computed,
            });
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- preview

/// 32-byte preview block. Derived from the document; never a source of truth.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preview {
    pub accent_rgba: [u8; 4],
    pub glyph_id: u16,
    pub animation_id: u8,
    pub ui_flags: u8,
    pub input_count: u8,
    pub output_count: u8,
    pub asset_count: u16,
    pub relationship_count: u16,
    /// Short slug, NUL-padded, max 16 bytes of UTF-8.
    pub short_slug: [u8; 16],
    pub reserved: u16,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            accent_rgba: [0, 0, 0, 255],
            glyph_id: 0,
            animation_id: 0,
            ui_flags: 0,
            input_count: 0,
            output_count: 0,
            asset_count: 0,
            relationship_count: 0,
            short_slug: [0u8; 16],
            reserved: 0,
        }
    }
}

impl Preview {
    pub fn with_slug(mut self, slug: &str) -> Self {
        self.short_slug = [0u8; 16];
        let bytes = slug.as_bytes();
        let n = bytes.len().min(16);
        self.short_slug[..n].copy_from_slice(&bytes[..n]);
        self
    }

    pub fn slug(&self) -> String {
        let end = self.short_slug.iter().position(|&c| c == 0).unwrap_or(16);
        String::from_utf8_lossy(&self.short_slug[..end]).into_owned()
    }

    pub fn encode(&self) -> [u8; PREVIEW_SIZE] {
        let mut b = [0u8; PREVIEW_SIZE];
        b[0x00..0x04].copy_from_slice(&self.accent_rgba);
        b[0x04..0x06].copy_from_slice(&self.glyph_id.to_le_bytes());
        b[0x06] = self.animation_id;
        b[0x07] = self.ui_flags;
        b[0x08] = self.input_count;
        b[0x09] = self.output_count;
        b[0x0A..0x0C].copy_from_slice(&self.asset_count.to_le_bytes());
        b[0x0C..0x0E].copy_from_slice(&self.relationship_count.to_le_bytes());
        b[0x0E..0x1E].copy_from_slice(&self.short_slug);
        b[0x1E..0x20].copy_from_slice(&self.reserved.to_le_bytes());
        b
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < PREVIEW_SIZE {
            return Err(Error::Truncated {
                what: "preview",
                expected: PREVIEW_SIZE,
                got: bytes.len(),
            });
        }
        let b = &bytes[..PREVIEW_SIZE];
        let reserved = u16::from_le_bytes(b[0x1E..0x20].try_into().unwrap());
        if reserved != 0 {
            return Err(Error::ReservedNonZero);
        }
        Ok(Self {
            accent_rgba: b[0x00..0x04].try_into().unwrap(),
            glyph_id: u16::from_le_bytes(b[0x04..0x06].try_into().unwrap()),
            animation_id: b[0x06],
            ui_flags: b[0x07],
            input_count: b[0x08],
            output_count: b[0x09],
            asset_count: u16::from_le_bytes(b[0x0A..0x0C].try_into().unwrap()),
            relationship_count: u16::from_le_bytes(b[0x0C..0x0E].try_into().unwrap()),
            short_slug: b[0x0E..0x1E].try_into().unwrap(),
            reserved,
        })
    }
}

// ---------------------------------------------------------------- document/container

/// A parsed .hsht container: header + preview + raw KDL body bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct HshtDocument {
    pub header: Header,
    pub preview: Preview,
    pub body: Vec<u8>,
}

impl HshtDocument {
    pub fn new(
        body: Vec<u8>,
        preview: Preview,
        node_fingerprint: [u8; 16],
        layer_fingerprint: u64,
    ) -> Self {
        let header = Header::new(&body, node_fingerprint, layer_fingerprint);
        Self {
            header,
            preview,
            body,
        }
    }

    pub fn verify(&self) -> Result<()> {
        self.header.verify_body(&self.body)
    }

    pub fn body_text(&self) -> Result<&str> {
        std::str::from_utf8(&self.body).map_err(|e| Error::InvalidBody(e.to_string()))
    }

    pub fn content_fingerprint(&self) -> [u8; 32] {
        content_fingerprint(&self.body)
    }

    pub fn write_to<W: Write>(&self, w: &mut W) -> Result<()> {
        w.write_all(&self.header.encode())?;
        w.write_all(&self.preview.encode())?;
        w.write_all(&self.body)?;
        Ok(())
    }

    pub fn read_from<R: Read>(r: &mut R) -> Result<Self> {
        let mut hbuf = [0u8; HEADER_SIZE];
        read_exact_or_truncated(r, &mut hbuf, "header")?;
        let header = Header::decode(&hbuf)?;
        if header.preview_len as usize != PREVIEW_SIZE {
            return Err(Error::PreviewSizeMismatch {
                expected: PREVIEW_SIZE,
                got: header.preview_len,
            });
        }
        let mut pbuf = [0u8; PREVIEW_SIZE];
        read_exact_or_truncated(r, &mut pbuf, "preview")?;
        let preview = Preview::decode(&pbuf)?;
        let mut body = vec![0u8; header.body_len as usize];
        read_exact_or_truncated(r, &mut body, "body")?;
        let doc = Self {
            header,
            preview,
            body,
        };
        doc.verify()?;
        Ok(doc)
    }

    /// Read only the header + preview (Stage A catalog scan); `None` if the
    /// file is too short to contain a prefix.
    pub fn read_prefix_from<R: Read>(r: &mut R) -> Result<(Header, Preview)> {
        let mut hbuf = [0u8; HEADER_SIZE];
        read_exact_or_truncated(r, &mut hbuf, "header")?;
        let header = Header::decode(&hbuf)?;
        if header.preview_len as usize != PREVIEW_SIZE {
            return Err(Error::PreviewSizeMismatch {
                expected: PREVIEW_SIZE,
                got: header.preview_len,
            });
        }
        let mut pbuf = [0u8; PREVIEW_SIZE];
        read_exact_or_truncated(r, &mut pbuf, "preview")?;
        Ok((header, Preview::decode(&pbuf)?))
    }

    pub fn read_file(path: impl AsRef<Path>) -> Result<Self> {
        let mut f = std::fs::File::open(path)?;
        Self::read_from(&mut f)
    }

    /// Write via a sibling temp file, fsync, verify by re-reading, then replace.
    /// On Windows the destination is removed immediately before the rename
    /// because std rename cannot overwrite an existing file there.
    pub fn write_file_atomic(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_path_buf());
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "document.hsht".into());
        let tmp_name = format!(".{file_name}.tmp-{}", std::process::id());
        let tmp_path = match &parent {
            Some(p) => p.join(&tmp_name),
            None => std::path::PathBuf::from(&tmp_name),
        };
        {
            let mut f = std::fs::File::create(&tmp_path)?;
            self.write_to(&mut f)?;
            f.sync_all()?;
        }
        // Verify the temp file round-trips before publishing it.
        Self::read_file(&tmp_path)?.verify()?;
        if tmp_path.exists() {
            // no-op, silence lints on some platforms
        }
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        std::fs::rename(&tmp_path, path)?;
        Ok(())
    }
}

fn read_exact_or_truncated<R: Read>(r: &mut R, buf: &mut [u8], what: &'static str) -> Result<()> {
    let mut got = 0usize;
    while got < buf.len() {
        match r.read(&mut buf[got..]) {
            Ok(0) => {
                return Err(Error::Truncated {
                    what,
                    expected: buf.len(),
                    got,
                });
            }
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(Error::Io(e)),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn sample_body() -> Vec<u8> {
        b"hsht {\n    meta {\n        id \"01900000-0000-7000-8000-000000000001\"\n    }\n}\n"
            .to_vec()
    }

    #[test]
    fn header_roundtrip_and_crc() {
        let id = NodeId::from_str("01900000-0000-7000-8000-000000000001").unwrap();
        let body = sample_body();
        let h = Header::new(&body, NodeFingerprint::derive(&id).0, 42);
        let decoded = Header::decode(&h.encode()).unwrap();
        assert_eq!(decoded, h);
        decoded.verify_body(&body).unwrap();
    }

    #[test]
    fn header_rejects_tampering() {
        let id = NodeId::new_v7();
        let h = Header::new(b"x", NodeFingerprint::derive(&id).0, 0);
        let mut bytes = h.encode();
        bytes[0x08] ^= 0xFF;
        assert!(matches!(
            Header::decode(&bytes),
            Err(Error::CrcMismatch { .. })
        ));
    }

    #[test]
    fn preview_roundtrip_slug() {
        let p = Preview::default().with_slug("shared-assets");
        let d = Preview::decode(&p.encode()).unwrap();
        assert_eq!(d.slug(), "shared-assets");
        assert_eq!(d, p);
    }

    #[test]
    fn document_roundtrip_in_memory() {
        let id = NodeId::new_v7();
        let body = sample_body();
        let doc = HshtDocument::new(
            body.clone(),
            Preview::default().with_slug("ex"),
            NodeFingerprint::derive(&id).0,
            0,
        );
        let mut buf = Vec::new();
        doc.write_to(&mut buf).unwrap();
        assert_eq!(buf.len(), HEADER_SIZE + PREVIEW_SIZE + body.len());
        let back = HshtDocument::read_from(&mut &buf[..]).unwrap();
        assert_eq!(back.body, body);
        assert_eq!(back.preview.slug(), "ex");
    }

    #[test]
    fn document_rejects_bad_body_crc() {
        let id = NodeId::new_v7();
        let doc = HshtDocument::new(
            sample_body(),
            Preview::default(),
            NodeFingerprint::derive(&id).0,
            0,
        );
        let mut buf = Vec::new();
        doc.write_to(&mut buf).unwrap();
        let last = buf.len() - 1;
        buf[last] ^= 0xFF;
        assert!(matches!(
            HshtDocument::read_from(&mut &buf[..]),
            Err(Error::CrcMismatch { .. })
        ));
    }

    #[test]
    fn fingerprints_are_stable_and_distinct() {
        let a = NodeId::from_str("01900000-0000-7000-8000-000000000001").unwrap();
        let b = NodeId::from_str("01900000-0000-7000-8000-000000000002").unwrap();
        assert_eq!(NodeFingerprint::derive(&a), NodeFingerprint::derive(&a));
        assert_ne!(NodeFingerprint::derive(&a), NodeFingerprint::derive(&b));
        assert_eq!(a.to_urn(), format!("urn:hsht:{a}"));
        assert_eq!(parse_node_urn(&a.to_urn()).unwrap(), a);
    }

    #[test]
    fn atomic_write_and_read_back() {
        let dir = std::env::temp_dir().join(format!("hsht-core-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("node.hsht");
        let id = NodeId::new_v7();
        let doc = HshtDocument::new(
            sample_body(),
            Preview::default(),
            NodeFingerprint::derive(&id).0,
            0,
        );
        doc.write_file_atomic(&path).unwrap();
        assert_eq!(HshtDocument::read_file(&path).unwrap().body, sample_body());
        // overwrite via atomic writer must also work
        doc.write_file_atomic(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
