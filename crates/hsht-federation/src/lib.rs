//! HSHT federation: independent mounts over one virtual identity graph.
//!
//! Each mount keeps its own local source and identity catalog. Federation
//! never copies or merges files; it builds one logical graph from the
//! mounts' declarations and reports identity conflicts honestly: the same
//! UUID with different content in different mounts is `AMBIGUOUS`, never
//! silently first-wins. Identical content in several mounts is a replica.

use hsht_core::{NodeId, RelationshipKind};
use hsht_graph::{EdgeRecord, Graph, GraphBuilder, TraversalOptions, TraversalResult};
use hsht_resolver::{LocalSource, NodeHandle, NodeSourceSync, ResolveStatus};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug)]
pub struct Mount {
    pub id: String,
    pub name: String,
    pub source: LocalSource,
}

impl Mount {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        root: impl AsRef<Path>,
    ) -> hsht_core::Result<Self> {
        let id = id.into();
        let source = LocalSource::new(id.clone(), root)?;
        Ok(Self {
            id,
            name: name.into(),
            source,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GlobalResolution {
    pub status: ResolveStatus,
    pub handles: Vec<NodeHandle>,
}

#[derive(Debug, Default)]
pub struct Federation {
    mounts: Vec<Mount>,
    graph: Graph,
}

impl Federation {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_mounts(mounts: Vec<Mount>) -> Self {
        let mut f = Self {
            mounts,
            graph: Graph::default(),
        };
        f.rebuild_graph();
        f
    }

    pub fn add_mount(&mut self, mount: Mount) {
        self.mounts.push(mount);
        self.rebuild_graph();
    }

    pub fn remove_mount(&mut self, id: &str) -> bool {
        let before = self.mounts.len();
        self.mounts.retain(|m| m.id != id);
        let removed = self.mounts.len() != before;
        if removed {
            self.rebuild_graph();
        }
        removed
    }

    /// Rescan every mount's source tree (files may have appeared, changed,
    /// or vanished since construction/last scan) and rebuild the graph.
    pub fn rescan(&mut self) -> hsht_core::Result<()> {
        for m in &mut self.mounts {
            m.source.rescan()?;
        }
        self.rebuild_graph();
        Ok(())
    }

    /// Resolve by BLAKE3-256 content digest (CAS address) across all mounts.
    pub fn resolve_content(&self, digest: &[u8; 32]) -> Vec<NodeHandle> {
        self.mounts
            .iter()
            .flat_map(|m| m.source.find_by_content(digest))
            .collect()
    }

    pub fn mounts(&self) -> &[Mount] {
        &self.mounts
    }

    pub fn mount_ids(&self) -> Vec<&str> {
        self.mounts.iter().map(|m| m.id.as_str()).collect()
    }

    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    /// True when every mount scanned without errors, so reverse lookups
    /// over the federation are complete.
    pub fn reverse_complete(&self) -> bool {
        self.mounts.iter().all(|m| m.source.errors().is_empty())
    }

    fn rebuild_graph(&mut self) {
        let mut builder = GraphBuilder::new();
        for mount in &self.mounts {
            for doc in mount.source.validated_documents() {
                builder.add_node(doc.id);
                builder.add_relationships(doc.id, &doc.relationships);
            }
        }
        self.graph = Graph::from_snapshot(builder.build());
    }

    pub fn resolve_global(&self, id: NodeId) -> GlobalResolution {
        let mut handles = Vec::new();
        let mut ambiguous = false;
        let mut fps: BTreeSet<String> = BTreeSet::new();
        for mount in &self.mounts {
            let r = mount.source.lookup(id);
            if r.status == ResolveStatus::Ambiguous {
                ambiguous = true;
            }
            for fp in &r.content_fingerprints {
                fps.insert(fp.clone());
            }
            handles.extend(r.handles);
        }
        let status = if handles.is_empty() {
            ResolveStatus::Unresolved
        } else if ambiguous || fps.len() > 1 {
            ResolveStatus::Ambiguous
        } else {
            ResolveStatus::Resolved
        };
        GlobalResolution { status, handles }
    }

    /// UUIDs declared with distinct content somewhere in the federation.
    pub fn conflicts(&self) -> Vec<NodeId> {
        let mut by_id: BTreeMap<NodeId, BTreeSet<String>> = BTreeMap::new();
        for mount in &self.mounts {
            for e in mount.source.entries() {
                by_id
                    .entry(e.id)
                    .or_default()
                    .insert(e.content_fingerprint.clone());
            }
        }
        by_id
            .into_iter()
            .filter(|(_, fps)| fps.len() > 1)
            .map(|(id, _)| id)
            .collect()
    }

    pub fn traverse_global(&self, start: NodeId, opts: &TraversalOptions) -> TraversalResult {
        self.graph.traverse(start, opts)
    }

    /// Incoming edges plus whether the reverse view is complete.
    pub fn incoming_global(
        &self,
        id: NodeId,
        kind: Option<RelationshipKind>,
    ) -> (Vec<EdgeRecord>, bool) {
        (self.graph.get_incoming(id, kind), self.reverse_complete())
    }

    pub fn outgoing_global(&self, id: NodeId, kind: Option<RelationshipKind>) -> Vec<EdgeRecord> {
        self.graph.get_outgoing(id, kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hsht_core::{HshtDocument, NodeFingerprint, Relationship, RelationshipKind};
    use hsht_kdl::{minimal_document, preview_from, render_document};
    use hsht_resolver::NodeSourceSync as _;
    use std::path::PathBuf;
    use std::str::FromStr;

    fn tempdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hsht-fed-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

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
    fn cross_mount_traversal_and_conflict() {
        let a_id = NodeId::from_str("01900000-0000-7000-8000-000000000001").unwrap();
        let b_id = NodeId::from_str("01900000-0000-7000-8000-000000000002").unwrap();
        let dir_a = tempdir("a");
        let dir_b = tempdir("b");
        let rel = Relationship::new(RelationshipKind::Ref, b_id);
        write(&dir_a, "a.hsht", a_id, "A", &[rel]);
        write(&dir_b, "b.hsht", b_id, "B", &[]);

        let mut fed = Federation::new();
        fed.add_mount(Mount::new("proj-a", "Project A", &dir_a).unwrap());
        assert_eq!(fed.resolve_global(b_id).status, ResolveStatus::Unresolved);
        fed.add_mount(Mount::new("proj-b", "Project B", &dir_b).unwrap());

        let res = fed.resolve_global(b_id);
        assert_eq!(res.status, ResolveStatus::Resolved);
        assert_eq!(res.handles[0].mount_id, "proj-b");

        let trav = fed.traverse_global(a_id, &TraversalOptions::new());
        assert!(
            trav.nodes.contains(&b_id),
            "cross-mount traversal: {:?}",
            trav.nodes
        );
        assert_eq!(trav.edges.len(), 1);
        assert!(fed.conflicts().is_empty());
        assert!(fed.reverse_complete());

        // conflicting duplicate of B in mount A
        write(&dir_a, "b-conflict.hsht", b_id, "B different", &[]);
        fed.mounts[0].source.rescan().unwrap();
        fed.rebuild_graph();
        assert_eq!(fed.resolve_global(b_id).status, ResolveStatus::Ambiguous);
        assert_eq!(fed.conflicts(), vec![b_id]);

        let _ = std::fs::remove_dir_all(&dir_a);
        let _ = std::fs::remove_dir_all(&dir_b);
    }
}
