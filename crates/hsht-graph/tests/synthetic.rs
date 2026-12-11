//! Synthetic correctness: the CSR graph must agree with a naive
//! HashMap adjacency model on a deterministic pseudo-random multigraph
//! (including parallel edges), for outgoing/incoming/reachability and
//! shortest-path distances.

use hsht_core::{NodeId, Relationship, RelationshipKind};
use hsht_graph::{Direction, Graph, GraphBuilder, TraversalOptions};
use std::collections::{HashMap, HashSet, VecDeque};
use uuid::Uuid;

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

fn node_id(i: u64) -> NodeId {
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&i.wrapping_mul(0x9E3779B97F4A7C15).to_le_bytes());
    bytes[8..].copy_from_slice(&i.to_le_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x70;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    NodeId(Uuid::from_bytes(bytes))
}

#[test]
fn synthetic_graph_matches_naive_model() {
    let nodes: Vec<NodeId> = (0..2000).map(node_id).collect();
    let kinds = [
        RelationshipKind::Sub,
        RelationshipKind::Ref,
        RelationshipKind::Pipe,
    ];
    let mut rng = Lcg(42);
    let mut decls = hsht_graph::Declarations::new();
    decls.nodes = nodes.clone();
    let mut naive_out: HashMap<NodeId, Vec<uuid::Uuid>> = HashMap::new();
    let mut naive_in: HashMap<NodeId, Vec<uuid::Uuid>> = HashMap::new();
    let mut parallel = 0usize;

    let mut builder = GraphBuilder::new();
    for id in &nodes {
        builder.add_node(*id);
    }
    for id in &nodes {
        let mut rels = Vec::new();
        for k in 0..8u64 {
            let target = nodes[(rng.next() % nodes.len() as u64) as usize];
            let mut r = Relationship::new(kinds[(k as usize) % 3], target);
            r.order = Some(k as i64);
            rels.push(r);
        }
        // count parallel pairs (same target twice from one source)
        let mut seen = HashSet::new();
        for r in &rels {
            if !seen.insert(r.target) {
                parallel += 1;
            }
            naive_out.entry(*id).or_default().push(r.id.uuid());
            naive_in.entry(r.target).or_default().push(r.id.uuid());
        }
        builder.add_relationships(*id, &rels);
        decls.outgoing.push((*id, rels));
    }
    let _ = parallel;
    let graph = Graph::from_snapshot(builder.build());

    for id in &nodes {
        let mut got_out: Vec<uuid::Uuid> = graph
            .get_outgoing(*id, None)
            .iter()
            .map(|e| e.rel.id.uuid())
            .collect();
        let mut want_out = naive_out.get(id).cloned().unwrap_or_default();
        got_out.sort();
        want_out.sort();
        assert_eq!(got_out, want_out, "outgoing mismatch for {id}");

        let mut got_in: Vec<uuid::Uuid> = graph
            .get_incoming(*id, None)
            .iter()
            .map(|e| e.rel.id.uuid())
            .collect();
        let mut want_in = naive_in.get(id).cloned().unwrap_or_default();
        got_in.sort();
        want_in.sort();
        assert_eq!(got_in, want_in, "incoming mismatch for {id}");
    }

    // Reachability: naive BFS (outgoing) vs graph traverse.
    let start = nodes[0];
    let mut visited: HashSet<NodeId> = HashSet::new();
    let mut dist: HashMap<NodeId, usize> = HashMap::new();
    let mut q: VecDeque<NodeId> = VecDeque::new();
    visited.insert(start);
    dist.insert(start, 0);
    q.push_back(start);
    let adj: HashMap<NodeId, Vec<NodeId>> = decls
        .outgoing
        .iter()
        .map(|(s, rels)| (*s, rels.iter().map(|r| r.target).collect()))
        .collect();
    while let Some(n) = q.pop_front() {
        let d = dist[&n];
        if let Some(ts) = adj.get(&n) {
            for t in ts {
                if visited.insert(*t) {
                    dist.insert(*t, d + 1);
                    q.push_back(*t);
                }
            }
        }
    }

    let mut opts = TraversalOptions::new();
    opts.direction = Direction::Outgoing;
    opts.max_depth = u32::MAX;
    opts.max_nodes = usize::MAX;
    opts.max_edges = usize::MAX;
    opts.include_unresolved = true;
    let trav = graph.traverse(start, &opts);
    let got: HashSet<NodeId> = trav.nodes.iter().copied().collect();
    assert_eq!(got, visited, "traverse node set must equal naive BFS");

    // Shortest path distances agree with naive BFS for sampled targets.
    for i in (0..nodes.len()).step_by(199) {
        let target = nodes[i];
        let sp = graph.shortest_path(start, target, &opts);
        match dist.get(&target) {
            Some(d) => {
                let p = sp.unwrap_or_else(|| panic!("path to {target} must exist"));
                assert_eq!(p.len() - 1, *d, "distance to {target}");
            }
            None => assert!(sp.is_none(), "unreachable {target} must have no path"),
        }
    }
}
