//! HSHT persistent index: catalog + graph snapshot under `.hsht-cache/`.
//!
//! v0.1.0 persists JSON snapshots (`catalog.json`, `graph.json` holding the
//! graph declarations) instead of the planned SQLite catalog + packed
//! binary CSR. The on-disk layout is a cache, never a source of truth:
//! deleting `.hsht-cache/` and rebuilding must always reproduce the same
//! graph. SQLite/packed snapshot are deferred (see spec/HSHT-FEDERATION.md).

use hsht_core::{NodeId, Result};
use hsht_graph::{Declarations, Graph, GraphBuilder};
use hsht_resolver::LocalSource;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const CATALOG_FILE: &str = "catalog.json";
pub const GRAPH_FILE: &str = "graph.json";
pub const CACHE_DIR: &str = ".hsht-cache";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CatalogNode {
    pub path: PathBuf,
    pub id: NodeId,
    pub content_fingerprint: String,
    pub type_name: String,
    pub name: Option<String>,
    pub relationship_count: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    pub version: u32,
    pub source_root: PathBuf,
    pub nodes: Vec<CatalogNode>,
    pub errors: Vec<hsht_resolver::ScanError>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IndexStatus {
    pub indexed_nodes: usize,
    pub indexed_edges: usize,
    pub current_nodes: usize,
    pub stale: bool,
    pub added: Vec<PathBuf>,
    pub changed: Vec<PathBuf>,
    pub removed: Vec<PathBuf>,
    pub scan_errors: usize,
}

#[derive(Clone, Debug)]
pub struct Index {
    pub catalog: Catalog,
    pub graph: Graph,
    pub cache_dir: PathBuf,
}

fn graph_from_declarations(decls: &Declarations) -> Graph {
    let mut b = GraphBuilder::new();
    b.add_declarations(decls);
    Graph::from_snapshot(b.build())
}

fn declarations_of(source: &LocalSource) -> Declarations {
    let mut d = Declarations::new();
    for doc in source.validated_documents() {
        d.nodes.push(doc.id);
        d.outgoing.push((doc.id, doc.relationships));
    }
    d
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

impl Index {
    /// Scan `root`, write `.hsht-cache/` snapshots, return the index.
    pub fn build(root: impl AsRef<Path>, cache_dir: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref();
        let cache_dir = cache_dir.as_ref();
        let source = LocalSource::new("index", root)?;
        let catalog = Catalog {
            version: 1,
            source_root: root.to_path_buf(),
            nodes: source
                .entries()
                .iter()
                .map(|e| CatalogNode {
                    path: e.path.clone(),
                    id: e.id,
                    content_fingerprint: e.content_fingerprint.clone(),
                    type_name: e.type_name.clone(),
                    name: e.name.clone(),
                    relationship_count: e.relationship_count,
                })
                .collect(),
            errors: source.errors().to_vec(),
        };
        let decls = declarations_of(&source);
        std::fs::create_dir_all(cache_dir)?;
        write_atomic(
            &cache_dir.join(CATALOG_FILE),
            serde_json::to_string_pretty(&catalog)
                .expect("catalog serializes")
                .as_bytes(),
        )?;
        write_atomic(
            &cache_dir.join(GRAPH_FILE),
            serde_json::to_string_pretty(&decls)
                .expect("declarations serialize")
                .as_bytes(),
        )?;
        Ok(Self {
            graph: graph_from_declarations(&decls),
            catalog,
            cache_dir: cache_dir.to_path_buf(),
        })
    }

    /// Load snapshots from `cache_dir` without touching the source tree.
    pub fn load(cache_dir: impl AsRef<Path>) -> Result<Self> {
        let cache_dir = cache_dir.as_ref();
        let catalog: Catalog =
            serde_json::from_slice(&std::fs::read(cache_dir.join(CATALOG_FILE))?)
                .map_err(|e| hsht_core::Error::InvalidBody(format!("catalog corrupt: {e}")))?;
        let decls: Declarations =
            serde_json::from_slice(&std::fs::read(cache_dir.join(GRAPH_FILE))?).map_err(|e| {
                hsht_core::Error::InvalidBody(format!("graph snapshot corrupt: {e}"))
            })?;
        Ok(Self {
            graph: graph_from_declarations(&decls),
            catalog,
            cache_dir: cache_dir.to_path_buf(),
        })
    }

    /// Rebuild in place if the source tree drifted from the catalog.
    pub fn reconcile(&mut self, root: impl AsRef<Path>) -> Result<IndexStatus> {
        let status = self.status(root.as_ref())?;
        if status.stale {
            let rebuilt = Self::build(root.as_ref(), &self.cache_dir)?;
            self.catalog = rebuilt.catalog;
            self.graph = rebuilt.graph;
        }
        Ok(status)
    }

    pub fn status(&self, root: impl AsRef<Path>) -> Result<IndexStatus> {
        let current = LocalSource::new("index", root.as_ref())?;
        let mut added = Vec::new();
        let mut changed = Vec::new();
        let mut unchanged = 0usize;
        for e in current.entries() {
            match self.catalog.nodes.iter().find(|n| n.path == e.path) {
                None => added.push(e.path.clone()),
                Some(old) if old.content_fingerprint != e.content_fingerprint || old.id != e.id => {
                    changed.push(e.path.clone())
                }
                Some(_) => unchanged += 1,
            }
        }
        let removed: Vec<PathBuf> = self
            .catalog
            .nodes
            .iter()
            .filter(|n| !current.entries().iter().any(|e| e.path == n.path))
            .map(|n| n.path.clone())
            .collect();
        let _ = unchanged;
        Ok(IndexStatus {
            indexed_nodes: self.catalog.nodes.len(),
            indexed_edges: self.graph.snapshot().edge_count(),
            current_nodes: current.entries().len(),
            stale: !added.is_empty() || !changed.is_empty() || !removed.is_empty(),
            added,
            changed,
            removed,
            scan_errors: current.errors().len(),
        })
    }
}

pub fn default_cache_dir(root: impl AsRef<Path>) -> PathBuf {
    root.as_ref().join(CACHE_DIR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hsht_core::{HshtDocument, NodeFingerprint, Relationship, RelationshipKind};
    use hsht_kdl::{minimal_document, preview_from, render_document};
    use std::str::FromStr;

    fn write(dir: &Path, file: &str, id: NodeId, name: &str, rels: &[Relationship]) {
        let core = if rels.is_empty() {
            minimal_document(&id, name, "hsht.core.entity@1")
        } else {
            render_document(&id, "hsht.core.entity@1", Some(name), &[], rels, &[]).unwrap()
        };
        let v = core.validate().unwrap();
        let doc = HshtDocument::new(
            core.to_body_string().into_bytes(),
            preview_from(&v),
            NodeFingerprint::derive(&id).0,
            0,
        );
        doc.write_file_atomic(dir.join(file)).unwrap();
    }

    #[test]
    fn build_load_reconcile_roundtrip() {
        let root = std::env::temp_dir().join(format!("hsht-index-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let a = NodeId::from_str("01900000-0000-7000-8000-000000000001").unwrap();
        let b = NodeId::from_str("01900000-0000-7000-8000-000000000002").unwrap();
        let rel = Relationship::new(RelationshipKind::Ref, b);
        write(&root, "a.hsht", a, "A", &[rel]);
        write(&root, "b.hsht", b, "B", &[]);

        let cache = default_cache_dir(&root);
        let idx = Index::build(&root, &cache).unwrap();
        assert_eq!(idx.catalog.nodes.len(), 2);
        assert_eq!(idx.graph.get_outgoing(a, None).len(), 1);

        let loaded = Index::load(&cache).unwrap();
        assert_eq!(loaded.graph.get_outgoing(a, None).len(), 1);
        assert_eq!(loaded.graph.get_incoming(b, None).len(), 1);
        assert!(!loaded.status(&root).unwrap().stale);

        // mutate one file: status must notice, reconcile must rebuild
        write(&root, "b.hsht", b, "B renamed", &[]);
        let mut loaded2 = Index::load(&cache).unwrap();
        assert!(loaded2.status(&root).unwrap().stale);
        let st = loaded2.reconcile(&root).unwrap();
        assert_eq!(st.changed.len(), 1);
        assert!(!loaded2.status(&root).unwrap().stale);
        let _ = std::fs::remove_dir_all(&root);
    }
}
