//! pee_bench — measured mechanics for the hsht-pwe learned-routing layer.
//!
//! Follows the repo bench conventions (`crates/hsht-graph/examples/synthetic.rs`,
//! `benchmarks/results-0.2.0.md`): synthetic corpus, single-run timings,
//! measured numbers recorded with caveats in
//! `benchmarks/results-pwe-0.2.0.md`.
//!
//! What is measured (stage 1, `HashEmbedder` stub — mechanics, not semantic
//! quality): digest refresh cost, hot-path route latency, cold-path apply
//! cost over 1000 events, and the on-disk snapshot size. A small golden
//! scenario (asset-root shape) checks the routing mechanics end to end and
//! fails the process on regression.
//!
//! Run: cargo run --release -p hsht-pwe --example pee_bench [--json]

use hsht_core::{NodeId, Relationship, RelationshipKind};
use hsht_graph::{Declarations, Graph, GraphBuilder};
use hsht_index::{Catalog, CatalogNode, Index};
use hsht_pwe::{EdgeWeight, EvalSource, HashEmbedder, PweStore, RouteEventDraft, RouteOptions};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

const THEMES: [&str; 8] = [
    "handbag",
    "backpack",
    "wallet",
    "sneakers",
    "jacket",
    "watch",
    "sunglasses",
    "belt",
];

fn sub(target: NodeId) -> Relationship {
    Relationship::new(RelationshipKind::Sub, target)
}

/// Tiny deterministic LCG (no rand dep in examples, matching repo bench style
/// of fixed seeds: synthetic.rs uses seed 42).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 11
    }

    fn pick<'a>(&mut self, pool: &[&'a str]) -> &'a str {
        pool[(self.next() % pool.len() as u64) as usize]
    }
}

struct Scale {
    categories: usize,
    per_category: usize,
    nodes: usize,
    refresh_ms: f64,
    route_avg_ms: f64,
    routes: usize,
    apply_ms: f64,
    apply_events: usize,
    snapshot_bytes: u64,
}

struct Corpus {
    index: Index,
    root: NodeId,
    handbag: NodeId,
    categories: Vec<NodeId>,
}

fn build_corpus(categories: usize, per_category: usize, seed: u64) -> Corpus {
    let mut rng = Lcg(seed);
    let root = NodeId::new_v7();
    let mut cat_ids: Vec<NodeId> = Vec::new();
    let mut nodes: Vec<CatalogNode> = Vec::new();
    let mut outgoing: Vec<(NodeId, Vec<Relationship>)> = Vec::new();
    let node = |id: NodeId, name: &str, fp: String| CatalogNode {
        path: PathBuf::from(format!("{fp}.hsht")),
        id,
        content_fingerprint: fp,
        type_name: "hsht.core.entity@1".to_string(),
        name: Some(name.to_string()),
        relationship_count: 0,
    };
    let colors = ["black", "brown", "white", "red", "blue", "green"];
    let mats = ["leather", "fabric", "metal", "wood", "plastic"];
    let mut all_ids = vec![root];
    nodes.push(node(root, "assets", "fp-root".to_string()));
    let mut root_rels = Vec::new();
    let mut handbag = root;
    for ci in 0..categories {
        let cat = NodeId::new_v7();
        let theme = THEMES
            .get(ci)
            .map(|s| (*s).to_string())
            .unwrap_or_else(|| format!("category-{ci}"));
        if theme == "handbag" {
            handbag = cat;
        }
        cat_ids.push(cat);
        all_ids.push(cat);
        nodes.push(node(cat, &theme, format!("fp-cat-{ci}")));
        root_rels.push(sub(cat));
        let mut item_rels = Vec::new();
        for ij in 0..per_category {
            let item = NodeId::new_v7();
            let text = if theme == "handbag" {
                format!(
                    "handbag item-{ij} {} {}",
                    rng.pick(&colors),
                    rng.pick(&mats)
                )
            } else {
                format!("item-{ij} misc-{} plain", rng.next() % 13)
            };
            all_ids.push(item);
            nodes.push(node(item, &text, format!("fp-item-{ci}-{ij}")));
            item_rels.push(sub(item));
        }
        outgoing.push((cat, item_rels));
    }
    outgoing.insert(0, (root, root_rels));
    let mut decls = Declarations::new();
    decls.nodes = all_ids;
    decls.outgoing = outgoing;
    let mut b = GraphBuilder::new();
    b.add_declarations(&decls);
    let graph = Graph::from_snapshot(b.build());
    let cache = std::env::temp_dir().join(format!(
        "hsht-pwe-bench-{}-{}x{}",
        std::process::id(),
        categories,
        per_category
    ));
    let _ = std::fs::remove_dir_all(&cache);
    std::fs::create_dir_all(&cache).unwrap();
    let index = Index {
        catalog: Catalog {
            version: 1,
            source_root: PathBuf::from("."),
            nodes,
            errors: Vec::new(),
        },
        graph,
        cache_dir: cache,
    };
    Corpus {
        index,
        root,
        handbag,
        categories: cat_ids,
    }
}

fn measure_scale(categories: usize, per_category: usize) -> Scale {
    let corpus = build_corpus(categories, per_category, 42);
    let total = corpus.index.catalog.nodes.len();
    let mut store = PweStore::open(&corpus.index.cache_dir).unwrap();
    let emb = HashEmbedder::default();

    let t0 = Instant::now();
    let recomputed = store.refresh_digests(&corpus.index, &emb).unwrap();
    let refresh_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(recomputed, total);

    let queries = [
        "handbag black brown leather",
        "backpack travel canvas",
        "wallet leather small",
        "sneakers running white",
        "unknown quantum zebra",
    ];
    let routes = 200usize;
    let opts = RouteOptions::default();
    let t0 = Instant::now();
    let mut matched = 0usize;
    for i in 0..routes {
        let res = store.route(
            &corpus.index.graph,
            corpus.root,
            queries[i % queries.len()],
            &emb,
            &opts,
        );
        if !res.unmatched {
            matched += 1;
        }
    }
    let route_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let route_avg_ms = route_ms / routes as f64;
    assert!(
        matched > routes / 2,
        "most queries should route: {matched}/{routes}"
    );

    // Cold path: 1000 events root->category, mixed tiers/signs, one apply.
    let apply_events = 1000usize;
    for i in 0..apply_events {
        let cat = corpus.categories[i % corpus.categories.len()];
        let source = match i % 3 {
            0 => EvalSource::User,
            1 => EvalSource::Outcome,
            _ => EvalSource::Agent,
        };
        store
            .record_event(RouteEventDraft {
                query: queries[i % queries.len()].to_string(),
                hops: vec![(corpus.root, cat)],
                eval: if i % 5 == 0 { -1.0 } else { 1.0 },
                source,
            })
            .unwrap();
    }
    let t0 = Instant::now();
    let rep = store.apply_pending().unwrap();
    let apply_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(rep.applied, apply_events);
    let snapshot_bytes = std::fs::metadata(
        corpus
            .index
            .cache_dir
            .join(hsht_pwe::PWE_DIR)
            .join(hsht_pwe::WEIGHTS_FILE),
    )
    .map(|m| m.len())
    .unwrap_or(0);

    Scale {
        categories,
        per_category,
        nodes: total,
        refresh_ms,
        route_avg_ms,
        routes,
        apply_ms,
        apply_events,
        snapshot_bytes,
    }
}

/// Golden scenario: the asset-root shape from the design review.
/// Returns (name, pass, detail).
fn scenario_checks() -> Vec<(String, bool, String)> {
    let corpus = build_corpus(8, 4, 42);
    let emb = HashEmbedder::default();
    let mut store = PweStore::open(&corpus.index.cache_dir).unwrap();
    store.refresh_digests(&corpus.index, &emb).unwrap();
    let opts = RouteOptions::default();
    let mut out = Vec::new();

    // S1: uniform priors — semantic match picks the handbag category.
    let res = store.route(
        &corpus.index.graph,
        corpus.root,
        "handbag black brown leather",
        &emb,
        &opts,
    );
    let pass =
        !res.unmatched && res.hops.first().map(|h| h.to.clone()) == Some(corpus.handbag.to_urn());
    out.push((
        "S1 semantic-first-hop".to_string(),
        pass,
        format!("path={:?}", res.path),
    ));

    // S2: skewed learned prior (backpack 0.97 in the snapshot) steers the
    // same query away from the semantic winner.
    let backpack = corpus.categories[1];
    let mut row: BTreeMap<String, EdgeWeight> = BTreeMap::new();
    for c in &corpus.categories {
        let p = if *c == backpack { 0.97 } else { 0.03 / 7.0 };
        row.insert(
            c.to_string(),
            EdgeWeight {
                m: p / (1.0 - p),
                p: p as f32,
                bonus: 0.0,
            },
        );
    }
    // Inject through a fresh store snapshot by re-opening after hand-write.
    let snap_path = corpus
        .index
        .cache_dir
        .join(hsht_pwe::PWE_DIR)
        .join(hsht_pwe::WEIGHTS_FILE);
    let mut snap: hsht_pwe::WeightsSnapshot =
        serde_json::from_slice(&std::fs::read(&snap_path).unwrap()).unwrap();
    snap.weights.insert(corpus.root.to_string(), row);
    std::fs::write(&snap_path, serde_json::to_string_pretty(&snap).unwrap()).unwrap();
    let store2 = PweStore::open(&corpus.index.cache_dir).unwrap();
    let res2 = store2.route(
        &corpus.index.graph,
        corpus.root,
        "handbag black brown leather",
        &emb,
        &opts,
    );
    let pass2 =
        !res2.unmatched && res2.hops.first().map(|h| h.to.clone()) == Some(backpack.to_urn());
    out.push((
        "S2 learned-prior steer".to_string(),
        pass2,
        format!("path={:?}", res2.path),
    ));
    out
}

fn main() {
    let json_out = std::env::args().any(|a| a == "--json");
    let scales = [(10usize, 10usize), (100, 100), (1000, 100)];
    let mut results = Vec::new();
    for (cats, per) in scales {
        results.push(measure_scale(cats, per));
    }
    let scenarios = scenario_checks();
    let all_pass = scenarios.iter().all(|(_, p, _)| *p);

    if json_out {
        let payload = json!({
            "scales": results.iter().map(|s| json!({
                "categories": s.categories,
                "per_category": s.per_category,
                "nodes": s.nodes,
                "refresh_ms": s.refresh_ms,
                "route_avg_ms": s.route_avg_ms,
                "routes": s.routes,
                "apply_ms": s.apply_ms,
                "apply_events": s.apply_events,
                "snapshot_bytes": s.snapshot_bytes,
            })).collect::<Vec<_>>(),
            "scenarios": scenarios.iter().map(|(n, p, d)| json!({"name": n, "pass": p, "detail": d})).collect::<Vec<_>>(),
            "all_pass": all_pass,
        });
        println!("{}", serde_json::to_string_pretty(&payload).unwrap());
    } else {
        println!(
            "hsht-pwe pee bench (HashEmbedder stub, mechanics only; release profile expected)"
        );
        println!(
            "{:>12} {:>12} {:>10} {:>12} {:>12} {:>10}",
            "nodes", "refresh ms", "µs/node", "route avg ms", "apply1000 ms", "snap KB"
        );
        for s in &results {
            println!(
                "{:>12} {:>12.1} {:>10.1} {:>12.3} {:>12.1} {:>10.1}",
                s.nodes,
                s.refresh_ms,
                s.refresh_ms * 1000.0 / s.nodes as f64,
                s.route_avg_ms,
                s.apply_ms,
                s.snapshot_bytes as f64 / 1024.0
            );
        }
        for (name, pass, detail) in &scenarios {
            println!(
                "[{}] {} — {}",
                if *pass { "PASS" } else { "FAIL" },
                name,
                detail
            );
        }
    }
    if !all_pass {
        std::process::exit(1);
    }
}
