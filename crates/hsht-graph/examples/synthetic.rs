//! Deterministic synthetic graph harness.
//!
//! Usage: cargo run --release -p hsht-graph --example synthetic --
//!   --nodes 100000 --edges-per-node 10 --seed 42
//!
//! Prints one `key=value` per line for timings/counts so results can be
//! pasted into benchmarks/ notes. Nothing here is a claim — measure on
//! your machine.

use hsht_core::{NodeId, Relationship, RelationshipKind};
use hsht_graph::{Direction, GraphBuilder, TraversalOptions};
use std::time::Instant;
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

fn node_id(seed: u64, i: u64) -> NodeId {
    let mut bytes = [0u8; 16];
    bytes[..8]
        .copy_from_slice(&(seed.wrapping_add(i.wrapping_mul(0x9E3779B97F4A7C15))).to_le_bytes());
    bytes[8..].copy_from_slice(&i.to_le_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x70; // version 7
    bytes[8] = (bytes[8] & 0x3f) | 0x80; // variant RFC 4122
    NodeId(Uuid::from_bytes(bytes))
}

fn arg(args: &[String], name: &str, default: u64) -> u64 {
    args.windows(2)
        .find(|w| w[0] == name)
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(default)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let nodes = arg(&args, "--nodes", 10_000);
    let per_node = arg(&args, "--edges-per-node", 10);
    let seed = arg(&args, "--seed", 42);
    let ids: Vec<NodeId> = (0..nodes).map(|i| node_id(seed, i)).collect();
    let kinds = [
        RelationshipKind::Sub,
        RelationshipKind::Ref,
        RelationshipKind::Pipe,
    ];

    let t0 = Instant::now();
    let mut rng = Lcg(seed ^ 0xA0761D6478BD642F);
    let mut decls = hsht_graph::Declarations::new();
    decls.nodes = ids.clone();
    for (i, id) in ids.iter().enumerate() {
        let mut rels = Vec::with_capacity(per_node as usize);
        for k in 0..per_node {
            let target = ids[(rng.next() % nodes.max(1)) as usize];
            let mut r = Relationship::new(kinds[(k as usize) % 3], target);
            r.order = Some(k as i64);
            rels.push(r);
        }
        decls.outgoing.push((*id, rels));
        let _ = i;
    }
    let gen_ms = t0.elapsed().as_secs_f64() * 1e3;

    let t1 = Instant::now();
    let mut b = GraphBuilder::new();
    b.add_declarations(&decls);
    let snapshot = b.build();
    let graph = hsht_graph::Graph::from_snapshot(snapshot);
    let build_ms = t1.elapsed().as_secs_f64() * 1e3;

    let t2 = Instant::now();
    let mut found = 0usize;
    for i in 0..1000u64 {
        let id = ids[(i * 97) as usize % nodes.max(1) as usize];
        if graph.resolve_node(id).is_some() {
            found += 1;
        }
    }
    let lookup_ms = t2.elapsed().as_secs_f64() * 1e3;

    let hub = ids[0];
    let t3 = Instant::now();
    let out = graph.get_outgoing(hub, None);
    let out_us = t3.elapsed().as_secs_f64() * 1e6;

    let t4 = Instant::now();
    let inc = graph.get_incoming(hub, None);
    let in_us = t4.elapsed().as_secs_f64() * 1e6;

    let mut opts = TraversalOptions::new();
    opts.direction = Direction::Outgoing;
    opts.max_depth = 3;
    opts.max_nodes = 1_000_000;
    opts.max_edges = 10_000_000;
    let t5 = Instant::now();
    let trav = graph.traverse(hub, &opts);
    let trav_ms = t5.elapsed().as_secs_f64() * 1e3;

    println!("nodes={nodes}");
    println!(
        "edges={}",
        decls.outgoing.iter().map(|(_, r)| r.len()).sum::<usize>()
    );
    println!("edges_per_node={per_node}");
    println!("seed={seed}");
    println!("gen_ms={gen_ms:.3}");
    println!("csr_build_ms={build_ms:.3}");
    println!("lookup_1000_ms={lookup_ms:.3}");
    println!("lookup_found={found}");
    println!("outgoing_hub_count={}", out.len());
    println!("outgoing_hub_us={out_us:.3}");
    println!("incoming_hub_count={}", inc.len());
    println!("incoming_hub_us={in_us:.3}");
    println!("traverse_depth3_nodes={}", trav.nodes.len());
    println!("traverse_depth3_edges={}", trav.edges.len());
    println!("traverse_depth3_complete={}", trav.complete);
    println!("traverse_ms={trav_ms:.3}");
}
