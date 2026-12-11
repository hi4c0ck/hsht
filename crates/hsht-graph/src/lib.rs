//! HSHT directed multigraph: immutable CSR snapshot + mutable delta overlay.
//!
//! Parallel edges between the same pair of nodes are always preserved —
//! deduplication by (source, target) is forbidden. Every edge keeps its
//! full [`Relationship`] (id, kind, order, selector, trigger, event).
//!
//! Ordering guarantees (so delta queries match a fresh rebuild exactly):
//! - catalog is sorted by `NodeId`; ordinals follow that order;
//! - forward edges are grouped by source ordinal, stable within a source;
//! - `get_incoming` is sorted by source (`NodeId`), stable within a source;
//! - `get_neighbors` returns one entry *per edge* (duplicates preserved).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use hsht_core::{NodeId, Relationship, RelationshipKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EdgeRecord {
    pub target: NodeId,
    pub source: NodeId,
    pub rel: Relationship,
}

impl EdgeRecord {
    pub fn new(source: NodeId, rel: Relationship) -> Self {
        let target = rel.target;
        Self {
            target,
            source,
            rel,
        }
    }
    pub fn kind(&self) -> RelationshipKind {
        self.rel.kind
    }
    pub fn other(&self, node: NodeId) -> NodeId {
        if node == self.source {
            self.target
        } else {
            self.source
        }
    }
}

/// Immutable CSR snapshot. `catalog` is sorted by `NodeId` and holds every
/// known node (declared nodes plus referenced-only placeholders);
/// `declared_flags[i]` marks declared-as-node vs referenced-only.
/// Offsets have length `catalog.len() + 1`. `forward_edges` is sorted by
/// source ordinal (stable within a source); `reverse_edges` holds indices
/// into `forward_edges` grouped by target ordinal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraphSnapshot {
    pub forward_offsets: Vec<u64>,
    pub forward_edges: Vec<EdgeRecord>,
    pub reverse_offsets: Vec<u64>,
    pub reverse_edges: Vec<u32>,
    pub catalog: Vec<NodeId>,
    pub declared_flags: Vec<bool>,
}

impl Default for GraphSnapshot {
    fn default() -> Self {
        Self {
            forward_offsets: vec![0],
            forward_edges: Vec::new(),
            reverse_offsets: vec![0],
            reverse_edges: Vec::new(),
            catalog: Vec::new(),
            declared_flags: Vec::new(),
        }
    }
}

impl GraphSnapshot {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn catalog(&self) -> &[NodeId] {
        &self.catalog
    }
    pub fn declared_flags(&self) -> &[bool] {
        &self.declared_flags
    }
    pub fn node_count(&self) -> usize {
        self.catalog.len()
    }
    pub fn edge_count(&self) -> usize {
        self.forward_edges.len()
    }
    pub fn is_empty(&self) -> bool {
        self.catalog.is_empty() && self.forward_edges.is_empty()
    }
    pub fn ordinal_of(&self, id: NodeId) -> Option<usize> {
        self.catalog.binary_search(&id).ok()
    }
    pub fn node_at(&self, ordinal: usize) -> Option<NodeId> {
        self.catalog.get(ordinal).copied()
    }
    pub fn is_declared(&self, id: NodeId) -> bool {
        match self.ordinal_of(id) {
            Some(o) => self.declared_flags.get(o).copied().unwrap_or(false),
            None => false,
        }
    }
    pub fn outgoing_edges(&self, source: NodeId) -> &[EdgeRecord] {
        match self.ordinal_of(source) {
            Some(o) => {
                &self.forward_edges
                    [self.forward_offsets[o] as usize..self.forward_offsets[o + 1] as usize]
            }
            None => &[],
        }
    }
    pub fn incoming_edge_indices(&self, target: NodeId) -> &[u32] {
        match self.ordinal_of(target) {
            Some(o) => {
                &self.reverse_edges
                    [self.reverse_offsets[o] as usize..self.reverse_offsets[o + 1] as usize]
            }
            None => &[],
        }
    }
    /// Structural self-check: offset monotonicity/lengths, reverse indices
    /// point at edges with matching target, forward grouping by source.
    pub fn is_consistent(&self) -> bool {
        let n = self.catalog.len();
        if self.forward_offsets.len() != n + 1
            || self.reverse_offsets.len() != n + 1
            || self.declared_flags.len() != n
        {
            return false;
        }
        if self.forward_offsets[n] as usize != self.forward_edges.len()
            || self.reverse_offsets[n] as usize != self.reverse_edges.len()
        {
            return false;
        }
        if self.forward_offsets.windows(2).any(|w| w[0] > w[1])
            || self.reverse_offsets.windows(2).any(|w| w[0] > w[1])
        {
            return false;
        }
        for (o, id) in self.catalog.iter().enumerate() {
            let (s, e) = (
                self.forward_offsets[o] as usize,
                self.forward_offsets[o + 1] as usize,
            );
            if self.forward_edges[s..e]
                .iter()
                .any(|ed| ed.source != *id || ed.rel.target != ed.target)
            {
                return false;
            }
            let (s, e) = (
                self.reverse_offsets[o] as usize,
                self.reverse_offsets[o + 1] as usize,
            );
            for &idx in &self.reverse_edges[s..e] {
                match self.forward_edges.get(idx as usize) {
                    Some(ed) if ed.target == *id => {}
                    _ => return false,
                }
            }
        }
        true
    }
}

fn build_snapshot(declared: &BTreeSet<NodeId>, edges_in: Vec<EdgeRecord>) -> GraphSnapshot {
    let mut catalog_set: BTreeSet<NodeId> = declared.clone();
    for e in &edges_in {
        catalog_set.insert(e.source);
        catalog_set.insert(e.target);
    }
    let catalog: Vec<NodeId> = catalog_set.into_iter().collect();
    let ordinal: HashMap<NodeId, usize> =
        catalog.iter().enumerate().map(|(i, &id)| (id, i)).collect();
    let n = catalog.len();
    let mut forward_edges = edges_in;
    forward_edges.sort_by_key(|e| ordinal[&e.source]);
    let mut counts = vec![0u64; n];
    for e in &forward_edges {
        counts[ordinal[&e.source]] += 1;
    }
    let mut forward_offsets = vec![0u64; n + 1];
    let mut acc = 0u64;
    for i in 0..n {
        forward_offsets[i] = acc;
        acc += counts[i];
    }
    forward_offsets[n] = acc;
    let mut rcounts = vec![0u64; n];
    for e in &forward_edges {
        rcounts[ordinal[&e.target]] += 1;
    }
    let mut reverse_offsets = vec![0u64; n + 1];
    let mut acc = 0u64;
    for i in 0..n {
        reverse_offsets[i] = acc;
        acc += rcounts[i];
    }
    reverse_offsets[n] = acc;
    let mut reverse_edges = vec![0u32; forward_edges.len()];
    let mut cursor: Vec<u64> = reverse_offsets[..n].to_vec();
    for (idx, e) in forward_edges.iter().enumerate() {
        let o = ordinal[&e.target];
        reverse_edges[cursor[o] as usize] = idx as u32;
        cursor[o] += 1;
    }
    let declared_flags = catalog.iter().map(|id| declared.contains(id)).collect();
    GraphSnapshot {
        forward_offsets,
        forward_edges,
        reverse_offsets,
        reverse_edges,
        catalog,
        declared_flags,
    }
}

/// Builds a [`GraphSnapshot`]. `add_node` declares a node;
/// `add_relationships` declares its source and registers each target as a
/// referenced-only placeholder. Repeated calls for one source append edges.
#[derive(Clone, Debug, Default)]
pub struct GraphBuilder {
    declared: BTreeSet<NodeId>,
    edges: Vec<EdgeRecord>,
}

impl GraphBuilder {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn add_node(&mut self, id: NodeId) -> &mut Self {
        self.declared.insert(id);
        self
    }
    pub fn add_relationships(&mut self, source: NodeId, rels: &[Relationship]) -> &mut Self {
        self.declared.insert(source);
        for rel in rels {
            self.edges.push(EdgeRecord::new(source, rel.clone()));
        }
        self
    }
    pub fn add_edge(&mut self, source: NodeId, rel: Relationship) -> &mut Self {
        self.add_relationships(source, std::slice::from_ref(&rel))
    }
    pub fn add_declarations(&mut self, decls: &Declarations) -> &mut Self {
        for &n in &decls.nodes {
            self.add_node(n);
        }
        for (src, rels) in &decls.outgoing {
            self.add_relationships(*src, rels);
        }
        self
    }
    pub fn from_declarations(decls: &Declarations) -> GraphSnapshot {
        let mut b = Self::new();
        b.add_declarations(decls);
        b.build()
    }
    pub fn build(&self) -> GraphSnapshot {
        build_snapshot(&self.declared, self.edges.clone())
    }
    pub fn build_snapshot(&self) -> GraphSnapshot {
        self.build()
    }
}

/// Effective declarations: declared nodes plus per-source outgoing rels.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Declarations {
    pub nodes: Vec<NodeId>,
    pub outgoing: Vec<(NodeId, Vec<Relationship>)>,
}

impl Declarations {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn from_nodes_and_edges(nodes: Vec<NodeId>, edges: Vec<(NodeId, Relationship)>) -> Self {
        let mut outgoing: Vec<(NodeId, Vec<Relationship>)> = Vec::new();
        let mut index: HashMap<NodeId, usize> = HashMap::new();
        for (src, rel) in edges {
            match index.get(&src) {
                Some(&i) => outgoing[i].1.push(rel),
                None => {
                    index.insert(src, outgoing.len());
                    outgoing.push((src, vec![rel]));
                }
            }
        }
        Self { nodes, outgoing }
    }
    pub fn builder(&self) -> GraphBuilder {
        let mut b = GraphBuilder::new();
        b.add_declarations(self);
        b
    }
    pub fn to_snapshot(&self) -> GraphSnapshot {
        self.builder().build()
    }
}

/// Mutable overlay on top of a snapshot. `upsert_outgoing` replaces a
/// source's outgoing edges (and declares the source); `remove_node`
/// removes the declaration and tombstones its outgoing edges (incoming
/// from others remain as unresolved refs); `upsert_node` (re)declares a
/// node without touching its outgoing override.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeltaGraph {
    added: BTreeSet<NodeId>,
    removed: BTreeSet<NodeId>,
    overrides: BTreeMap<NodeId, Vec<Relationship>>,
}

impl DeltaGraph {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn upsert_node(&mut self, id: NodeId) {
        self.removed.remove(&id);
        self.added.insert(id);
    }
    pub fn upsert_outgoing(&mut self, source: NodeId, rels: &[Relationship]) {
        self.removed.remove(&source);
        self.added.insert(source);
        self.overrides.insert(source, rels.to_vec());
    }
    pub fn remove_node(&mut self, id: NodeId) {
        self.added.remove(&id);
        self.removed.insert(id);
        self.overrides.insert(id, Vec::new());
    }
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.overrides.is_empty()
    }
    pub fn clear(&mut self) {
        self.added.clear();
        self.removed.clear();
        self.overrides.clear();
    }
    pub fn outgoing_override(&self, source: NodeId) -> Option<&[Relationship]> {
        self.overrides.get(&source).map(Vec::as_slice)
    }
    pub fn has_override(&self, source: NodeId) -> bool {
        self.overrides.contains_key(&source)
    }
    pub fn added_nodes(&self) -> &BTreeSet<NodeId> {
        &self.added
    }
    pub fn removed_nodes(&self) -> &BTreeSet<NodeId> {
        &self.removed
    }
    pub fn overrides(&self) -> &BTreeMap<NodeId, Vec<Relationship>> {
        &self.overrides
    }
    pub fn compact(&self, graph: &mut Graph) {
        graph.compact();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Direction {
    Outgoing,
    Incoming,
    Both,
}

use Direction::{Both, Incoming, Outgoing};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TraversalOptions {
    pub direction: Direction,
    /// Empty = all kinds.
    pub kinds: Vec<RelationshipKind>,
    pub max_depth: u32,
    pub max_nodes: usize,
    pub max_edges: usize,
    /// False: referenced-only neighbors (and their edges) are filtered
    /// out and the result reports incomplete.
    pub include_unresolved: bool,
}

impl Default for TraversalOptions {
    fn default() -> Self {
        Self {
            direction: Outgoing,
            kinds: Vec::new(),
            max_depth: u32::MAX,
            max_nodes: usize::MAX,
            max_edges: usize::MAX,
            include_unresolved: false,
        }
    }
}

impl TraversalOptions {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with_direction(mut self, d: Direction) -> Self {
        self.direction = d;
        self
    }
    pub fn with_kinds(mut self, kinds: Vec<RelationshipKind>) -> Self {
        self.kinds = kinds;
        self
    }
    pub fn with_max_depth(mut self, d: u32) -> Self {
        self.max_depth = d;
        self
    }
    pub fn with_limits(mut self, max_nodes: usize, max_edges: usize) -> Self {
        self.max_nodes = max_nodes;
        self.max_edges = max_edges;
        self
    }
    pub fn with_include_unresolved(mut self, v: bool) -> Self {
        self.include_unresolved = v;
        self
    }
    fn allows(&self, kind: RelationshipKind) -> bool {
        self.kinds.is_empty() || self.kinds.contains(&kind)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TraversalResult {
    pub nodes: Vec<NodeId>,
    pub edges: Vec<EdgeRecord>,
    /// False when truncated or unresolved neighbors were filtered out
    /// (or the start node is unknown).
    pub complete: bool,
    pub truncated: bool,
}

/// `declared` distinguishes a declared node from a referenced-only node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeInfo {
    pub id: NodeId,
    pub declared: bool,
}

/// Snapshot + delta overlay with merged queries.
#[derive(Clone, Debug, PartialEq)]
pub struct Graph {
    pub snapshot: GraphSnapshot,
    pub delta: DeltaGraph,
}

impl Default for Graph {
    fn default() -> Self {
        Self::from_snapshot(GraphSnapshot::default())
    }
}

impl Graph {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn from_snapshot(snapshot: GraphSnapshot) -> Self {
        Self {
            snapshot,
            delta: DeltaGraph::new(),
        }
    }
    pub fn from_declarations(decls: &Declarations) -> Self {
        Self::from_snapshot(decls.to_snapshot())
    }
    pub fn rebuild(decls: &Declarations) -> Self {
        Self::from_declarations(decls)
    }
    pub fn snapshot(&self) -> &GraphSnapshot {
        &self.snapshot
    }
    pub fn delta(&self) -> &DeltaGraph {
        &self.delta
    }
    pub fn delta_mut(&mut self) -> &mut DeltaGraph {
        &mut self.delta
    }
    pub fn upsert_node(&mut self, id: NodeId) -> &mut Self {
        self.delta.upsert_node(id);
        self
    }
    pub fn upsert_outgoing(&mut self, source: NodeId, rels: &[Relationship]) -> &mut Self {
        self.delta.upsert_outgoing(source, rels);
        self
    }
    pub fn remove_node(&mut self, id: NodeId) -> &mut Self {
        self.delta.remove_node(id);
        self
    }
    pub fn is_delta_empty(&self) -> bool {
        self.delta.is_empty()
    }

    fn is_declared_effective(&self, id: NodeId) -> bool {
        if self.delta.added.contains(&id) {
            return true;
        }
        if self.delta.removed.contains(&id) {
            return false;
        }
        self.snapshot.is_declared(id)
    }
    pub fn is_declared(&self, id: NodeId) -> bool {
        self.is_declared_effective(id)
    }

    fn effective_outgoing_raw(&self, source: NodeId) -> Vec<EdgeRecord> {
        if let Some(rels) = self.delta.outgoing_override(source) {
            return rels
                .iter()
                .cloned()
                .map(|r| EdgeRecord::new(source, r))
                .collect();
        }
        if self.delta.removed.contains(&source) {
            return Vec::new();
        }
        self.snapshot.outgoing_edges(source).to_vec()
    }

    /// Effective outgoing edges; `kind=None` = all. Owned clones.
    /// Order: snapshot order, or override order when overridden.
    pub fn get_outgoing(&self, id: NodeId, kind: Option<RelationshipKind>) -> Vec<EdgeRecord> {
        self.effective_outgoing_raw(id)
            .into_iter()
            .filter(|e| kind.is_none_or(|k| e.rel.kind == k))
            .collect()
    }

    /// Effective incoming edges; `kind=None` = all. Owned clones.
    /// Order: by source (`NodeId`), stable within a source (= rebuild order).
    pub fn get_incoming(&self, id: NodeId, kind: Option<RelationshipKind>) -> Vec<EdgeRecord> {
        let mut out: Vec<EdgeRecord> = Vec::new();
        for &idx in self.snapshot.incoming_edge_indices(id) {
            let e = &self.snapshot.forward_edges[idx as usize];
            if self.delta.has_override(e.source) {
                continue;
            }
            if kind.is_none_or(|k| e.rel.kind == k) {
                out.push(e.clone());
            }
        }
        for (src, rels) in &self.delta.overrides {
            for rel in rels {
                if rel.target == id && kind.is_none_or(|k| rel.kind == k) {
                    out.push(EdgeRecord::new(*src, rel.clone()));
                }
            }
        }
        out.sort_by_key(|e| e.source);
        out
    }

    /// `Some` iff declared or referenced by an effective edge.
    pub fn resolve_node(&self, id: NodeId) -> Option<NodeInfo> {
        if self.is_declared_effective(id) {
            return Some(NodeInfo { id, declared: true });
        }
        if !self.get_incoming(id, None).is_empty() || !self.effective_outgoing_raw(id).is_empty() {
            return Some(NodeInfo {
                id,
                declared: false,
            });
        }
        None
    }
    pub fn is_known(&self, id: NodeId) -> bool {
        self.resolve_node(id).is_some()
    }

    /// All effectively known nodes, sorted.
    pub fn nodes(&self) -> Vec<NodeId> {
        let mut set: BTreeSet<NodeId> = BTreeSet::new();
        for &id in &self.snapshot.catalog {
            if self.is_declared_effective(id) {
                set.insert(id);
            }
        }
        set.extend(self.delta.added.iter().copied());
        for id in set.clone() {
            for e in self.effective_outgoing_raw(id) {
                set.insert(e.target);
            }
        }
        for rels in self.delta.overrides.values() {
            for rel in rels {
                set.insert(rel.target);
            }
        }
        for e in &self.snapshot.forward_edges {
            if !self.delta.has_override(e.source) {
                set.insert(e.target);
            }
        }
        set.retain(|&id| self.resolve_node(id).is_some());
        set.into_iter().collect()
    }

    pub fn declared_nodes(&self) -> Vec<NodeId> {
        let mut set: BTreeSet<NodeId> = self
            .snapshot
            .catalog
            .iter()
            .copied()
            .filter(|&id| self.snapshot.is_declared(id) && !self.delta.removed.contains(&id))
            .collect();
        set.extend(self.delta.added.iter().copied());
        set.into_iter().collect()
    }

    /// One entry per matching edge — duplicates preserved. `kinds` empty =
    /// all kinds. `Both` = outgoing neighbors, then incoming neighbors.
    pub fn get_neighbors(
        &self,
        id: NodeId,
        dir: Direction,
        kinds: &[RelationshipKind],
    ) -> Vec<NodeId> {
        let allow = |k: RelationshipKind| kinds.is_empty() || kinds.contains(&k);
        let mut out = Vec::new();
        if matches!(dir, Outgoing | Both) {
            out.extend(
                self.get_outgoing(id, None)
                    .into_iter()
                    .filter(|e| allow(e.rel.kind))
                    .map(|e| e.target),
            );
        }
        if matches!(dir, Incoming | Both) {
            out.extend(
                self.get_incoming(id, None)
                    .into_iter()
                    .filter(|e| allow(e.rel.kind))
                    .map(|e| e.source),
            );
        }
        out
    }

    fn directed_edges(&self, id: NodeId, opts: &TraversalOptions) -> Vec<(EdgeRecord, NodeId)> {
        let mut out = Vec::new();
        if matches!(opts.direction, Outgoing | Both) {
            for e in self.get_outgoing(id, None) {
                if opts.allows(e.rel.kind) {
                    let n = e.target;
                    out.push((e, n));
                }
            }
        }
        if matches!(opts.direction, Incoming | Both) {
            for e in self.get_incoming(id, None) {
                if opts.allows(e.rel.kind) {
                    let n = e.source;
                    out.push((e, n));
                }
            }
        }
        out
    }

    fn is_unresolved(&self, id: NodeId) -> bool {
        !self.is_declared_effective(id)
    }

    /// BFS traversal. Visited-set protects cycles; every traversed edge
    /// (incl. to already-visited nodes) is recorded, subject to limits.
    /// Stops at the first limit hit (`truncated=true, complete=false`).
    /// Filtering unresolved neighbors sets `complete=false` (not truncated).
    pub fn traverse(&self, start: NodeId, opts: &TraversalOptions) -> TraversalResult {
        if self.resolve_node(start).is_none() {
            return TraversalResult {
                nodes: Vec::new(),
                edges: Vec::new(),
                complete: false,
                truncated: false,
            };
        }
        if opts.max_nodes == 0 {
            return TraversalResult {
                nodes: Vec::new(),
                edges: Vec::new(),
                complete: false,
                truncated: true,
            };
        }
        let mut nodes: Vec<NodeId> = vec![start];
        let mut visited: HashSet<NodeId> = HashSet::from([start]);
        let mut edges: Vec<EdgeRecord> = Vec::new();
        let mut queue: VecDeque<(NodeId, u32)> = VecDeque::from([(start, 0)]);
        let mut truncated = false;
        let mut unresolved_filtered = false;
        'outer: while let Some((node, depth)) = queue.pop_front() {
            if depth >= opts.max_depth {
                continue;
            }
            for (edge, neighbor) in self.directed_edges(node, opts) {
                if !opts.include_unresolved && neighbor != start && self.is_unresolved(neighbor) {
                    unresolved_filtered = true;
                    continue;
                }
                let is_new = !visited.contains(&neighbor);
                if is_new && nodes.len() >= opts.max_nodes {
                    truncated = true;
                    break 'outer;
                }
                if edges.len() >= opts.max_edges {
                    truncated = true;
                    break 'outer;
                }
                edges.push(edge);
                if is_new {
                    visited.insert(neighbor);
                    nodes.push(neighbor);
                    queue.push_back((neighbor, depth + 1));
                }
            }
        }
        TraversalResult {
            nodes,
            edges,
            complete: !truncated && !unresolved_filtered,
            truncated,
        }
    }

    /// BFS shortest path honoring direction/kinds/depth/unresolved filter
    /// and `max_nodes`/`max_edges` exploration budgets. Path includes
    /// both endpoints.
    pub fn shortest_path(
        &self,
        from: NodeId,
        to: NodeId,
        opts: &TraversalOptions,
    ) -> Option<Vec<NodeId>> {
        if self.resolve_node(from).is_none() || self.resolve_node(to).is_none() {
            return None;
        }
        if from == to {
            return Some(vec![from]);
        }
        if opts.max_nodes == 0 || opts.max_edges == 0 {
            return None;
        }
        let mut parent: HashMap<NodeId, NodeId> = HashMap::new();
        let mut visited: HashSet<NodeId> = HashSet::from([from]);
        let mut queue: VecDeque<(NodeId, u32)> = VecDeque::from([(from, 0)]);
        let mut explored_edges = 0usize;
        while let Some((node, depth)) = queue.pop_front() {
            if depth >= opts.max_depth {
                continue;
            }
            for (_edge, neighbor) in self.directed_edges(node, opts) {
                explored_edges += 1;
                if explored_edges > opts.max_edges {
                    return None;
                }
                if !opts.include_unresolved && neighbor != from && self.is_unresolved(neighbor) {
                    continue;
                }
                if visited.contains(&neighbor) {
                    continue;
                }
                if visited.len() >= opts.max_nodes {
                    return None;
                }
                visited.insert(neighbor);
                parent.insert(neighbor, node);
                if neighbor == to {
                    let mut path = vec![to];
                    let mut cur = to;
                    while cur != from {
                        cur = parent[&cur];
                        path.push(cur);
                    }
                    path.reverse();
                    return Some(path);
                }
                queue.push_back((neighbor, depth + 1));
            }
        }
        None
    }

    pub fn effective_declarations(&self) -> Declarations {
        let declared = self.declared_nodes();
        let mut sources: BTreeSet<NodeId> = declared.iter().copied().collect();
        for id in self.nodes() {
            if !self.effective_outgoing_raw(id).is_empty() {
                sources.insert(id);
            }
        }
        let outgoing = sources
            .into_iter()
            .map(|src| {
                (
                    src,
                    self.effective_outgoing_raw(src)
                        .into_iter()
                        .map(|e| e.rel)
                        .collect(),
                )
            })
            .collect();
        Declarations {
            nodes: declared,
            outgoing,
        }
    }

    /// Rebuild snapshot from effective declarations; clears delta.
    /// Queries are unchanged by compaction.
    pub fn compact(&mut self) {
        let decls = self.effective_declarations();
        self.snapshot = decls.to_snapshot();
        self.delta.clear();
    }
}

/// Free-function form of compaction.
pub fn compact(graph: &mut Graph) {
    graph.compact();
}

#[cfg(test)]
mod tests {
    use super::*;
    use hsht_core::RelationshipId;
    use std::str::FromStr;

    fn nid(n: u64) -> NodeId {
        NodeId::from_str(&format!("01900000-0000-7000-8000-{n:012x}")).unwrap()
    }
    fn rid(n: u64) -> RelationshipId {
        RelationshipId::from_str(&format!("01900000-0000-7000-8000-{n:012x}")).unwrap()
    }
    fn rel(id: u64, kind: RelationshipKind, target: NodeId) -> Relationship {
        let mut r = Relationship::new(kind, target);
        r.id = rid(id);
        r
    }
    fn opts() -> TraversalOptions {
        TraversalOptions {
            include_unresolved: true,
            ..Default::default()
        }
    }

    #[test]
    fn parallel_edges_never_deduped() {
        let (a, b) = (nid(1), nid(2));
        let mut bld = GraphBuilder::new();
        bld.add_node(a).add_node(b);
        let mut r3 = rel(3, RelationshipKind::Pipe, b);
        r3.selector = Some("port:out".into());
        let mut r4 = rel(4, RelationshipKind::Sub, b);
        r4.order = Some(7);
        bld.add_relationships(
            a,
            &[
                rel(1, RelationshipKind::Ref, b),
                rel(2, RelationshipKind::Ref, b),
                r3,
                r4,
            ],
        );
        let snap = bld.build();
        assert!(snap.is_consistent());
        assert_eq!(snap.edge_count(), 4);
        let g = Graph::from_snapshot(snap);
        let out = g.get_outgoing(a, None);
        assert_eq!(out.len(), 4);
        assert_eq!(
            out.iter().map(|e| e.rel.id).collect::<Vec<_>>(),
            vec![rid(1), rid(2), rid(3), rid(4)]
        );
        assert_eq!(g.get_outgoing(a, Some(RelationshipKind::Ref)).len(), 2);
        assert_eq!(out[2].rel.selector.as_deref(), Some("port:out"));
        assert_eq!(out[3].rel.order, Some(7));
        assert_eq!(
            g.get_neighbors(a, Direction::Outgoing, &[]),
            vec![b, b, b, b]
        );
        assert_eq!(
            g.get_neighbors(a, Direction::Outgoing, &[RelationshipKind::Pipe]),
            vec![b]
        );
        let inc = g.get_incoming(b, None);
        assert_eq!(inc.len(), 4);
        assert!(inc.iter().all(|e| e.source == a && e.target == b));
    }

    #[test]
    fn reverse_lookup_multiple_sources() {
        let (a, b, c) = (nid(1), nid(2), nid(3));
        let mut bld = GraphBuilder::new();
        bld.add_node(a).add_node(b).add_node(c);
        bld.add_relationships(b, &[rel(10, RelationshipKind::Ref, a)]);
        bld.add_relationships(
            c,
            &[
                rel(11, RelationshipKind::Pipe, a),
                rel(12, RelationshipKind::Sub, a),
            ],
        );
        let g = Graph::from_snapshot(bld.build());
        assert_eq!(g.get_incoming(a, None).len(), 3);
        assert_eq!(g.get_incoming(a, Some(RelationshipKind::Ref)).len(), 1);
        assert_eq!(g.get_neighbors(a, Direction::Incoming, &[]), vec![b, c, c]);
    }

    #[test]
    fn resolve_declared_vs_placeholder_vs_unknown() {
        let (a, x, u) = (nid(1), nid(9), nid(99));
        let mut bld = GraphBuilder::new();
        bld.add_node(a);
        bld.add_relationships(a, &[rel(1, RelationshipKind::Ref, x)]);
        let g = Graph::from_snapshot(bld.build());
        assert_eq!(
            g.resolve_node(a),
            Some(NodeInfo {
                id: a,
                declared: true
            })
        );
        assert_eq!(
            g.resolve_node(x),
            Some(NodeInfo {
                id: x,
                declared: false
            })
        );
        assert_eq!(g.resolve_node(u), None);
    }

    #[test]
    fn cycle_traversal_terminates() {
        let (a, b, c) = (nid(1), nid(2), nid(3));
        let mut bld = GraphBuilder::new();
        for n in [a, b, c] {
            bld.add_node(n);
        }
        bld.add_relationships(a, &[rel(1, RelationshipKind::Sub, b)]);
        bld.add_relationships(b, &[rel(2, RelationshipKind::Sub, c)]);
        bld.add_relationships(c, &[rel(3, RelationshipKind::Sub, a)]);
        let g = Graph::from_snapshot(bld.build());
        let t = g.traverse(a, &opts());
        assert_eq!(t.nodes, vec![a, b, c]);
        assert_eq!(t.edges.len(), 3);
        assert!(t.complete && !t.truncated);
    }

    #[test]
    fn limits_truncate_honestly() {
        let nodes: Vec<NodeId> = (1..=5).map(nid).collect();
        let mut bld = GraphBuilder::new();
        for &n in &nodes {
            bld.add_node(n);
        }
        for i in 0..4 {
            bld.add_relationships(
                nodes[i],
                &[rel(100 + i as u64, RelationshipKind::Sub, nodes[i + 1])],
            );
        }
        let g = Graph::from_snapshot(bld.build());
        let t = g.traverse(
            nodes[0],
            &TraversalOptions {
                max_nodes: 2,
                include_unresolved: true,
                ..Default::default()
            },
        );
        assert_eq!(t.nodes.len(), 2);
        assert!(t.truncated && !t.complete);
        let t = g.traverse(
            nodes[0],
            &TraversalOptions {
                max_edges: 1,
                include_unresolved: true,
                ..Default::default()
            },
        );
        assert!(t.truncated && !t.complete);
        assert!(t.edges.len() <= 1);
        let t = g.traverse(
            nodes[0],
            &TraversalOptions {
                max_depth: 2,
                include_unresolved: true,
                ..Default::default()
            },
        );
        assert_eq!(t.nodes.len(), 3);
        assert!(t.complete && !t.truncated);
    }

    #[test]
    fn unresolved_filtered_makes_incomplete() {
        let (a, x) = (nid(1), nid(9));
        let mut bld = GraphBuilder::new();
        bld.add_node(a);
        bld.add_relationships(a, &[rel(1, RelationshipKind::Ref, x)]);
        let g = Graph::from_snapshot(bld.build());
        let t = g.traverse(a, &TraversalOptions::default());
        assert_eq!(t.nodes, vec![a]);
        assert!(t.edges.is_empty());
        assert!(!t.complete && !t.truncated);
        let t = g.traverse(a, &opts());
        assert_eq!(t.nodes, vec![a, x]);
        assert!(t.complete);
    }

    #[test]
    fn shortest_path_basic_and_filters() {
        let (a, b, c, d) = (nid(1), nid(2), nid(3), nid(4));
        let mut bld = GraphBuilder::new();
        for n in [a, b, c, d] {
            bld.add_node(n);
        }
        bld.add_relationships(
            a,
            &[
                rel(1, RelationshipKind::Sub, b),
                rel(2, RelationshipKind::Ref, d),
            ],
        );
        bld.add_relationships(b, &[rel(3, RelationshipKind::Sub, c)]);
        bld.add_relationships(c, &[rel(4, RelationshipKind::Ref, d)]);
        let g = Graph::from_snapshot(bld.build());
        assert_eq!(g.shortest_path(a, d, &opts()), Some(vec![a, d]));
        let sub_only = TraversalOptions::with_kinds(opts(), vec![RelationshipKind::Sub]);
        assert_eq!(g.shortest_path(a, d, &sub_only), None);
        assert_eq!(g.shortest_path(a, c, &sub_only), Some(vec![a, b, c]));
        let inc = TraversalOptions::with_direction(opts(), Direction::Incoming);
        assert_eq!(g.shortest_path(d, a, &inc), Some(vec![d, a]));
        assert_eq!(g.shortest_path(d, a, &opts()), None);
        assert_eq!(g.shortest_path(a, a, &opts()), Some(vec![a]));
        assert_eq!(g.shortest_path(a, nid(77), &opts()), None);
    }

    #[test]
    fn delta_override_remove_and_readd() {
        let (a, b, c) = (nid(1), nid(2), nid(3));
        let mut bld = GraphBuilder::new();
        for n in [a, b, c] {
            bld.add_node(n);
        }
        bld.add_relationships(a, &[rel(1, RelationshipKind::Ref, b)]);
        bld.add_relationships(b, &[rel(2, RelationshipKind::Ref, c)]);
        let mut g = Graph::from_snapshot(bld.build());
        g.upsert_outgoing(a, &[rel(3, RelationshipKind::Pipe, c)]);
        assert_eq!(g.get_outgoing(a, None).len(), 1);
        assert_eq!(g.get_outgoing(a, None)[0].rel.id, rid(3));
        assert!(g.get_incoming(b, None).is_empty());
        assert_eq!(g.get_incoming(c, None).len(), 2);
        g.remove_node(b);
        assert!(g.get_outgoing(b, None).is_empty());
        assert_eq!(g.resolve_node(b), None);
        g.upsert_outgoing(a, &[rel(4, RelationshipKind::Ref, b)]);
        assert_eq!(
            g.resolve_node(b),
            Some(NodeInfo {
                id: b,
                declared: false
            })
        );
        g.upsert_node(b);
        assert_eq!(
            g.resolve_node(b),
            Some(NodeInfo {
                id: b,
                declared: true
            })
        );
        assert!(g.get_outgoing(b, None).is_empty());
        g.remove_node(a);
        assert!(g.get_outgoing(a, None).is_empty());
        assert!(g.get_incoming(c, None).iter().all(|e| e.source != a));
    }

    #[test]
    fn csr_structure() {
        let (a, b) = (nid(1), nid(2));
        let mut bld = GraphBuilder::new();
        bld.add_node(b).add_node(a);
        bld.add_relationships(a, &[rel(1, RelationshipKind::Ref, b)]);
        let snap = bld.build();
        assert_eq!(snap.catalog, vec![a, b]);
        assert_eq!(snap.forward_offsets.len(), 3);
        assert_eq!(snap.reverse_offsets.len(), 3);
        assert_eq!(snap.forward_edges.len(), 1);
        assert_eq!(snap.reverse_edges, vec![0]);
        assert_eq!(snap.outgoing_edges(a).len(), 1);
        assert_eq!(snap.incoming_edge_indices(b), &[0]);
        assert!(snap.is_consistent());
    }

    #[test]
    fn compact_preserves_queries() {
        let (a, b, c) = (nid(1), nid(2), nid(3));
        let mut bld = GraphBuilder::new();
        for n in [a, b, c] {
            bld.add_node(n);
        }
        bld.add_relationships(a, &[rel(1, RelationshipKind::Ref, b)]);
        let mut g = Graph::from_snapshot(bld.build());
        g.upsert_outgoing(
            a,
            &[
                rel(5, RelationshipKind::Sub, c),
                rel(6, RelationshipKind::Sub, c),
            ],
        );
        g.upsert_node(nid(4));
        let before_out = g.get_outgoing(a, None);
        let before_inc = g.get_incoming(c, None);
        g.compact();
        assert!(g.is_delta_empty());
        assert!(g.snapshot.is_consistent());
        assert_eq!(g.get_outgoing(a, None), before_out);
        assert_eq!(g.get_incoming(c, None), before_inc);
        assert_eq!(
            g.resolve_node(nid(4)),
            Some(NodeInfo {
                id: nid(4),
                declared: true
            })
        );
        assert_eq!(
            g.resolve_node(b),
            Some(NodeInfo {
                id: b,
                declared: true
            })
        );
    }

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0 >> 11
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    #[test]
    fn delta_matches_rebuild_property() {
        const POOL: u64 = 40;
        const OPS: usize = 2500;
        let kinds = [
            RelationshipKind::Sub,
            RelationshipKind::Ref,
            RelationshipKind::Pipe,
        ];
        let mut declared: BTreeSet<NodeId> = BTreeSet::new();
        let mut outgoing: BTreeMap<NodeId, Vec<Relationship>> = BTreeMap::new();
        let mut bld = GraphBuilder::new();
        for i in 0..10 {
            let id = nid(i + 1);
            declared.insert(id);
            bld.add_node(id);
        }
        for i in 0..10 {
            let src = nid(i + 1);
            let rels = vec![rel(
                1000 + i,
                kinds[(i % 3) as usize],
                nid((i + 2) % 10 + 1),
            )];
            outgoing.insert(src, rels.clone());
            bld.add_relationships(src, &rels);
        }
        let mut g = Graph::from_snapshot(bld.build());
        let mut lcg = Lcg(0x853c49e6748fea9b);
        let mut rel_counter: u64 = 5000;
        for _ in 0..OPS {
            let id = nid(lcg.below(POOL) + 1);
            match lcg.below(10) {
                0..=1 => {
                    g.upsert_node(id);
                    declared.insert(id);
                }
                2..=6 => {
                    let count = lcg.below(5);
                    let mut rels = Vec::new();
                    for _ in 0..count {
                        rel_counter += 1;
                        let tgt = nid(lcg.below(POOL) + 1);
                        rels.push(rel(rel_counter, kinds[lcg.below(3) as usize], tgt));
                    }
                    g.upsert_outgoing(id, &rels);
                    declared.insert(id);
                    outgoing.insert(id, rels);
                }
                _ => {
                    g.remove_node(id);
                    declared.remove(&id);
                    outgoing.remove(&id);
                }
            }
        }
        let check = |g: &Graph,
                     declared: &BTreeSet<NodeId>,
                     outgoing: &BTreeMap<NodeId, Vec<Relationship>>| {
            let mut known: BTreeSet<NodeId> = declared.clone();
            for rels in outgoing.values() {
                for r in rels {
                    known.insert(r.target);
                }
            }
            for i in 1..=POOL {
                let id = nid(i);
                let expected_out: Vec<EdgeRecord> = outgoing
                    .get(&id)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|r| EdgeRecord::new(id, r))
                    .collect();
                assert_eq!(g.get_outgoing(id, None), expected_out, "outgoing {id}");
                for k in kinds {
                    let exp: Vec<EdgeRecord> = expected_out
                        .iter()
                        .filter(|e| e.rel.kind == k)
                        .cloned()
                        .collect();
                    assert_eq!(g.get_outgoing(id, Some(k)), exp, "outgoing {id} kind {k:?}");
                }
                let mut expected_inc: Vec<EdgeRecord> = Vec::new();
                for (src, rels) in outgoing {
                    for r in rels {
                        if r.target == id {
                            expected_inc.push(EdgeRecord::new(*src, r.clone()));
                        }
                    }
                }
                expected_inc.sort_by_key(|e| e.source);
                assert_eq!(g.get_incoming(id, None), expected_inc, "incoming {id}");
                let expected_resolve = if declared.contains(&id) {
                    Some(NodeInfo { id, declared: true })
                } else if known.contains(&id) {
                    Some(NodeInfo {
                        id,
                        declared: false,
                    })
                } else {
                    None
                };
                assert_eq!(g.resolve_node(id), expected_resolve, "resolve {id}");
            }
        };
        let decls = Declarations {
            nodes: declared.iter().copied().collect(),
            outgoing: outgoing.iter().map(|(s, r)| (*s, r.clone())).collect(),
        };
        let fresh = Graph::rebuild(&decls);
        check(&g, &declared, &outgoing);
        for i in 1..=POOL {
            let id = nid(i);
            assert_eq!(
                g.get_outgoing(id, None),
                fresh.get_outgoing(id, None),
                "vs fresh out {id}"
            );
            assert_eq!(
                g.get_incoming(id, None),
                fresh.get_incoming(id, None),
                "vs fresh in {id}"
            );
            assert_eq!(
                g.resolve_node(id),
                fresh.resolve_node(id),
                "vs fresh resolve {id}"
            );
        }
        g.compact();
        assert!(g.is_delta_empty());
        assert!(g.snapshot.is_consistent());
        check(&g, &declared, &outgoing);
        for i in 1..=POOL {
            let id = nid(i);
            assert_eq!(g.get_outgoing(id, None), fresh.get_outgoing(id, None));
            assert_eq!(g.get_incoming(id, None), fresh.get_incoming(id, None));
        }
    }
}
