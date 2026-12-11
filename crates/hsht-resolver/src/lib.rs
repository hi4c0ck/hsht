//! HSHT resolver: URN/CAS/locator addressing and a local-filesystem source.
//!
//! v0.1.0 is synchronous (the async `NodeSource` sketch in the plan becomes
//! real when a remote source lands). Identity is `urn:hsht:<uuid>`; a
//! `file://` locator is never identity, only a place to look.

use hsht_core::{
    HshtDocument, NodeId, Relationship, Result, content_fingerprint, hex, parse_hex_digest,
    parse_node_urn,
};
use hsht_kdl::{CoreDocument, ValidatedDocument};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- addressing

#[derive(Clone, Debug, PartialEq)]
pub enum Address {
    Identity(NodeId),
    Content([u8; 32]),
    Locator { scheme: String, rest: String },
}

impl Address {
    pub fn parse(s: &str) -> Result<Self> {
        let t = s.trim();
        if let Some(digest) = t.strip_prefix("cas:blake3:") {
            return Ok(Self::Content(parse_hex_digest(digest)?));
        }
        if t.starts_with("urn:hsht:") || UuidLooksLike::new(t) {
            return Ok(Self::Identity(parse_node_urn(t)?));
        }
        if let Some((scheme, rest)) = t.split_once("://") {
            return Ok(Self::Locator {
                scheme: scheme.to_owned(),
                rest: rest.to_owned(),
            });
        }
        Ok(Self::Identity(parse_node_urn(t)?))
    }
}

struct UuidLooksLike;
impl UuidLooksLike {
    fn new(t: &str) -> bool {
        t.len() == 36 && t.as_bytes().get(8) == Some(&b'-')
    }
}

// ---------------------------------------------------------------- source

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResolveStatus {
    Resolved,
    Unresolved,
    Ambiguous,
    Stale,
    Unavailable,
}

impl std::fmt::Display for ResolveStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::Resolved => "RESOLVED",
            Self::Unresolved => "UNRESOLVED",
            Self::Ambiguous => "AMBIGUOUS",
            Self::Stale => "STALE",
            Self::Unavailable => "UNAVAILABLE",
        };
        f.write_str(s)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeHandle {
    pub mount_id: String,
    pub source_id: String,
    pub path: PathBuf,
    pub id: NodeId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LookupResult {
    pub status: ResolveStatus,
    pub handles: Vec<NodeHandle>,
    /// Distinct content fingerprints (hex) among handles; >1 distinct = conflict.
    pub content_fingerprints: Vec<String>,
}

impl LookupResult {
    pub fn is_resolved(&self) -> bool {
        self.status == ResolveStatus::Resolved
    }
}

pub trait NodeSourceSync {
    fn source_id(&self) -> &str;
    fn lookup(&self, id: NodeId) -> LookupResult;
    fn read_document(&self, id: NodeId) -> Result<Option<HshtDocument>>;
    fn get_outgoing(&self, id: NodeId) -> Result<Vec<Relationship>>;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceEntry {
    pub path: PathBuf,
    pub id: NodeId,
    pub content_fingerprint: String,
    pub type_name: String,
    pub name: Option<String>,
    pub relationship_count: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScanError {
    pub path: PathBuf,
    pub message: String,
}

/// A local directory tree of `.hsht` files, scanned into an identity catalog.
#[derive(Clone, Debug)]
pub struct LocalSource {
    source_id: String,
    root: PathBuf,
    entries: Vec<SourceEntry>,
    errors: Vec<ScanError>,
}

impl LocalSource {
    pub fn new(source_id: impl Into<String>, root: impl AsRef<Path>) -> Result<Self> {
        let mut s = Self {
            source_id: source_id.into(),
            root: root.as_ref().to_path_buf(),
            entries: Vec::new(),
            errors: Vec::new(),
        };
        s.rescan()?;
        Ok(s)
    }

    pub fn rescan(&mut self) -> Result<()> {
        self.entries.clear();
        self.errors.clear();
        let mut files = Vec::new();
        collect_hsht(&self.root, &mut files);
        files.sort();
        for path in files {
            match load_validated(&path) {
                Ok((doc, validated)) => {
                    self.entries.push(SourceEntry {
                        path,
                        id: validated.id,
                        content_fingerprint: hex(&content_fingerprint(&doc.body)),
                        type_name: validated.type_name,
                        name: validated.name,
                        relationship_count: validated.relationships.len(),
                    });
                }
                Err(e) => self.errors.push(ScanError {
                    path,
                    message: e.to_string(),
                }),
            }
        }
        Ok(())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn entries(&self) -> &[SourceEntry] {
        &self.entries
    }

    pub fn errors(&self) -> &[ScanError] {
        &self.errors
    }

    pub fn find_by_content(&self, digest: &[u8; 32]) -> Vec<NodeHandle> {
        let want = hex(digest);
        self.entries
            .iter()
            .filter(|e| e.content_fingerprint == want)
            .map(|e| self.handle(e))
            .collect()
    }

    fn handle(&self, e: &SourceEntry) -> NodeHandle {
        NodeHandle {
            mount_id: self.source_id.clone(),
            source_id: self.source_id.clone(),
            path: e.path.clone(),
            id: e.id,
        }
    }

    /// All validated documents in this source (errors skipped; see `errors()`).
    pub fn validated_documents(&self) -> Vec<ValidatedDocument> {
        self.entries
            .iter()
            .filter_map(|e| load_validated(&e.path).ok().map(|(_, v)| v))
            .collect()
    }
}

impl NodeSourceSync for LocalSource {
    fn source_id(&self) -> &str {
        &self.source_id
    }

    fn lookup(&self, id: NodeId) -> LookupResult {
        let matches: Vec<&SourceEntry> = self.entries.iter().filter(|e| e.id == id).collect();
        let mut fps: Vec<String> = Vec::new();
        for m in &matches {
            if !fps.contains(&m.content_fingerprint) {
                fps.push(m.content_fingerprint.clone());
            }
        }
        let status = match matches.len() {
            0 => ResolveStatus::Unresolved,
            _ if fps.len() > 1 => ResolveStatus::Ambiguous,
            _ => ResolveStatus::Resolved,
        };
        LookupResult {
            status,
            handles: matches.iter().map(|e| self.handle(e)).collect(),
            content_fingerprints: fps,
        }
    }

    fn read_document(&self, id: NodeId) -> Result<Option<HshtDocument>> {
        match self.entries.iter().find(|e| e.id == id) {
            Some(e) => Ok(Some(HshtDocument::read_file(&e.path)?)),
            None => Ok(None),
        }
    }

    fn get_outgoing(&self, id: NodeId) -> Result<Vec<Relationship>> {
        match self.entries.iter().find(|e| e.id == id) {
            Some(e) => Ok(load_validated(&e.path)?.1.relationships),
            None => Ok(Vec::new()),
        }
    }
}

fn load_validated(path: &Path) -> Result<(HshtDocument, ValidatedDocument)> {
    let doc = HshtDocument::read_file(path)?;
    let validated = CoreDocument::from_container(&doc)?.validate()?;
    Ok((doc, validated))
}

fn collect_hsht(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path
                .file_name()
                .map(|n| n == ".hsht-cache")
                .unwrap_or(false)
            {
                continue;
            }
            collect_hsht(&path, out);
        } else if path.extension().map(|e| e == "hsht").unwrap_or(false) {
            out.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hsht_core::{NodeFingerprint, Preview};
    use hsht_kdl::{minimal_document, preview_from};
    use std::str::FromStr;

    fn write_doc(dir: &Path, file: &str, id: NodeId, name: &str) {
        let core = minimal_document(&id, name, "hsht.core.entity@1");
        let v = core.validate().unwrap();
        let body = core.to_body_string().into_bytes();
        let preview: Preview = preview_from(&v);
        let doc = HshtDocument::new(body, preview, NodeFingerprint::derive(&id).0, 0);
        doc.write_file_atomic(dir.join(file)).unwrap();
    }

    fn tempdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hsht-resolver-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn lookup_resolved_unresolved_ambiguous() {
        let dir = tempdir("lookup");
        let a = NodeId::from_str("01900000-0000-7000-8000-000000000001").unwrap();
        let b = NodeId::from_str("01900000-0000-7000-8000-000000000002").unwrap();
        write_doc(&dir, "a.hsht", a, "A");
        write_doc(&dir, "b.hsht", b, "B");
        // conflicting duplicate of a (different body, same identity)
        write_doc(&dir, "a2.hsht", a, "A different");

        let src = LocalSource::new("main", &dir).unwrap();
        assert_eq!(src.entries().len(), 3);
        assert!(src.errors().is_empty());

        let missing = NodeId::from_str("01900000-0000-7000-8000-000000000099").unwrap();
        assert_eq!(src.lookup(missing).status, ResolveStatus::Unresolved);
        assert_eq!(src.lookup(b).status, ResolveStatus::Resolved);
        let amb = src.lookup(a);
        assert_eq!(amb.status, ResolveStatus::Ambiguous);
        assert_eq!(amb.handles.len(), 2);
        assert_eq!(amb.content_fingerprints.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replica_same_content_resolves() {
        let dir = tempdir("replica");
        let a = NodeId::from_str("01900000-0000-7000-8000-0000000000aa").unwrap();
        write_doc(&dir, "a.hsht", a, "Same");
        write_doc(&dir, "copy.hsht", a, "Same");
        let src = LocalSource::new("main", &dir).unwrap();
        let r = src.lookup(a);
        assert_eq!(r.status, ResolveStatus::Resolved);
        assert_eq!(r.handles.len(), 2);
        assert_eq!(r.content_fingerprints.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn address_parsing() {
        let id = NodeId::from_str("01900000-0000-7000-8000-000000000001").unwrap();
        assert_eq!(Address::parse(&id.to_urn()).unwrap(), Address::Identity(id));
        assert_eq!(
            Address::parse(&id.to_string()).unwrap(),
            Address::Identity(id)
        );
        let digest = "ab".repeat(32);
        assert!(matches!(
            Address::parse(&format!("cas:blake3:{digest}")).unwrap(),
            Address::Content(_)
        ));
        assert!(matches!(
            Address::parse("file:///D:/x/y.hsht").unwrap(),
            Address::Locator { .. }
        ));
    }
}
