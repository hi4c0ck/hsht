//! routing_compare — approach-vs-approach quality bench for hsht-pwe.
//!
//! Compares retrieval strategies over the same synthetic corpus and the same
//! digests, under an identical budget K=10 returned nodes:
//! - A `flat`: plain vector top-k cosine over all digests (no graph);
//! - B `static`: BFS from the root, first K nodes (query-blind floor);
//! - C `routed-uniform`: pee routing with untrained (uniform) priors;
//! - D+ `routed-pos`: after positive-only training on a biased history
//!   (60% backpack / 20% handbag) — the collapse regime;
//! - D± `routed-onpolicy`: after on-policy training with outcome feedback
//!   (eval = +1 iff the routed category matches the query theme, 10% noise)
//!   over the same biased query stream — the realistic regime;
//! - D± `routed-onpolicy δ∈{0.02,0.05,0.1}`: same with pour-rate grid
//!   (delta = mass per confirmed outcome, in units of seed mass = 1;
//!   calibration probe vs root-hop relevance contrast).
//!
//! Ground truth is rule-defined by construction (theme match + attribute
//! token overlap) — this measures retrieval *strategy*, not human semantic
//! judgment, and all approaches share one embedder (`HashEmbedder` stub).
//! Splits: in-distribution queries target the historically-trained themes;
//! OOD queries target rarely-trained ones (does the learned prior hurt?).
//!
//! Run: cargo run --release -p hsht-pwe --example routing_compare [--json] [--depth 2|3|4] [--poison]

use hsht_core::{NodeId, Relationship, RelationshipKind};
use hsht_graph::{Declarations, GraphBuilder};
use hsht_index::{Catalog, CatalogNode, Index};
use hsht_pwe::{
    Embedder, EvalSource, HashEmbedder, PweStore, RouteEventDraft, RouteOptions, cosine, tokenize,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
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
const COLORS: [&str; 6] = ["black", "brown", "white", "red", "blue", "green"];
const MATS: [&str; 5] = ["leather", "fabric", "metal", "wood", "plastic"];
const QUALS: [&str; 3] = ["premium", "standard", "rough"];
const K: usize = 10;
const CATEGORIES: usize = 24;
const PER_CATEGORY: usize = 60;
const TRAIN_TOP: [&str; 2] = ["backpack", "handbag"];
const TRAIN_EVENTS: usize = 300;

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

fn sub(target: NodeId) -> Relationship {
    Relationship::new(RelationshipKind::Sub, target)
}

struct Corpus {
    index: Index,
    root: NodeId,
    /// category id -> theme name
    cat_theme: BTreeMap<NodeId, String>,
    /// item id -> (category id, token set of its text)
    items: BTreeMap<NodeId, (NodeId, BTreeSet<String>)>,
}

fn build_corpus(depth: usize, poison: bool, categories: usize, per_category: usize) -> Corpus {
    let mut rng = Lcg(42);
    let root = NodeId::new_v7();
    let node = |id: NodeId, name: &str, fp: String| CatalogNode {
        path: PathBuf::from(format!("{fp}.hsht")),
        id,
        content_fingerprint: fp,
        type_name: "hsht.core.entity@1".to_string(),
        name: Some(name.to_string()),
        relationship_count: 0,
    };
    // Level widths below the top categories (items at the last level);
    // depth 2 preserves the original corpus texts/draw order exactly.
    let widths: &[usize] = match depth {
        3 => &[4, (per_category / 4).max(1)],
        4 => &[3, 3, 7],
        _ => &[per_category],
    };
    let mut nodes = vec![node(root, "assets", "fp-root".to_string())];
    let mut all_ids = vec![root];
    let mut outgoing: Vec<(NodeId, Vec<Relationship>)> = Vec::new();
    let mut root_rels = Vec::new();
    let mut cat_theme = BTreeMap::new();
    let mut items: BTreeMap<NodeId, (NodeId, BTreeSet<String>)> = BTreeMap::new();
    for ci in 0..categories {
        let cat = NodeId::new_v7();
        let theme = THEMES
            .get(ci)
            .map(|s| (*s).to_string())
            .unwrap_or_else(|| format!("category-{ci}"));
        cat_theme.insert(cat, theme.clone());
        all_ids.push(cat);
        nodes.push(node(cat, &theme, format!("fp-cat-{ci}")));
        root_rels.push(sub(cat));
        build_level(
            cat,
            cat,
            &theme,
            ci,
            0,
            widths,
            &mut rng,
            &mut all_ids,
            &mut nodes,
            &mut outgoing,
            &mut items,
        );
    }
    outgoing.insert(0, (root, root_rels));
    if poison {
        add_poison(
            &mut nodes,
            &mut all_ids,
            &mut outgoing,
            &mut items,
            &cat_theme,
        );
    }
    let mut decls = Declarations::new();
    decls.nodes = all_ids;
    decls.outgoing = outgoing;
    let mut b = GraphBuilder::new();
    b.add_declarations(&decls);
    let graph = hsht_graph::Graph::from_snapshot(b.build());
    let cache = std::env::temp_dir().join(format!("hsht-pwe-compare-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache);
    std::fs::create_dir_all(&cache).unwrap();
    Corpus {
        index: Index {
            catalog: Catalog {
                version: 1,
                source_root: PathBuf::from("."),
                nodes,
                errors: Vec::new(),
            },
            graph,
            cache_dir: cache,
        },
        root,
        cat_theme,
        items,
    }
}

/// One level of the category tree below a top category. Items remember
/// their *top* category (ground truth is theme-based at any depth).
#[allow(clippy::too_many_arguments)]
fn build_level(
    parent: NodeId,
    top: NodeId,
    theme: &str,
    ci: usize,
    level: usize,
    widths: &[usize],
    rng: &mut Lcg,
    all_ids: &mut Vec<NodeId>,
    nodes: &mut Vec<CatalogNode>,
    outgoing: &mut Vec<(NodeId, Vec<Relationship>)>,
    items: &mut BTreeMap<NodeId, (NodeId, BTreeSet<String>)>,
) {
    let width = widths[level];
    let last = level + 1 == widths.len();
    let mut rels = Vec::new();
    for j in 0..width {
        let child = NodeId::new_v7();
        let (name, fp) = if last {
            let text = if ci < THEMES.len() {
                format!(
                    "{} item-{j} {} {} {} {}",
                    theme,
                    rng.pick(&COLORS),
                    rng.pick(&COLORS),
                    rng.pick(&MATS),
                    rng.pick(&QUALS)
                )
            } else {
                format!("item-{j} misc-{} plain", rng.next() % 13)
            };
            (text, format!("fp-item-{ci}-{level}-{j}"))
        } else {
            (
                format!("{theme}-sub{level}-{j}"),
                format!("fp-sub-{ci}-{level}-{j}"),
            )
        };
        all_ids.push(child);
        nodes.push(CatalogNode {
            path: PathBuf::from(format!("{fp}.hsht")),
            id: child,
            content_fingerprint: fp,
            type_name: "hsht.core.entity@1".to_string(),
            name: Some(name.clone()),
            relationship_count: 0,
        });
        rels.push(sub(child));
        if last {
            items.insert(child, (top, tokenize(&name).into_iter().collect()));
        } else {
            build_level(
                child,
                top,
                theme,
                ci,
                level + 1,
                widths,
                rng,
                all_ids,
                nodes,
                outgoing,
                items,
            );
        }
    }
    outgoing.push((parent, rels));
}

/// Plant distractor items whose text is a verbatim eval query under the
/// sunglasses category: lexical relevance points at the wrong branch;
/// only outcome feedback can learn around it (stage-3 upside probe).
fn add_poison(
    nodes: &mut Vec<CatalogNode>,
    all_ids: &mut Vec<NodeId>,
    outgoing: &mut [(NodeId, Vec<Relationship>)],
    items: &mut BTreeMap<NodeId, (NodeId, BTreeSet<String>)>,
    cat_theme: &BTreeMap<NodeId, String>,
) {
    let Some(sink) = cat_theme
        .iter()
        .find(|(_, t)| t.as_str() == "sunglasses")
        .map(|(id, _)| *id)
    else {
        return;
    };
    let queries = eval_queries();
    let mut rels = Vec::new();
    let mut n = 0usize;
    for q in &queries {
        for _ in 0..3 {
            let item = NodeId::new_v7();
            all_ids.push(item);
            nodes.push(CatalogNode {
                path: PathBuf::from(format!("fp-poison-{n}.hsht")),
                id: item,
                content_fingerprint: format!("fp-poison-{n}"),
                type_name: "hsht.core.entity@1".to_string(),
                name: Some(q.text.clone()),
                relationship_count: 0,
            });
            items.insert(item, (sink, tokenize(&q.text).into_iter().collect()));
            rels.push(sub(item));
            n += 1;
        }
    }
    if let Some((_, r)) = outgoing.iter_mut().find(|(id, _)| *id == sink) {
        r.extend(rels);
    }
}

/// Fresh index view over the same graph/catalog with its own cache root
/// (each trained store gets an isolated sidecar).
fn index_with_cache(corpus: &Corpus, suffix: &str) -> Index {
    let mut idx = corpus.index.clone();
    let cache = corpus
        .index
        .cache_dir
        .join(format!("hsht-pwe-compare-{suffix}"));
    let _ = std::fs::remove_dir_all(&cache);
    std::fs::create_dir_all(&cache).unwrap();
    idx.cache_dir = cache;
    idx
}

struct Query {
    text: String,
    theme: String,
    attrs: Vec<String>,
    in_dist: bool,
}

fn eval_queries() -> Vec<Query> {
    let attr_sets: [&[&str]; 3] = [
        &["black", "brown", "leather"],
        &["white", "fabric"],
        &["premium", "metal"],
    ];
    let mut out = Vec::new();
    for theme in THEMES {
        for attrs in attr_sets {
            out.push(Query {
                text: format!("{} {}", theme, attrs.join(" ")),
                theme: theme.to_string(),
                attrs: attrs.iter().map(|s| s.to_string()).collect(),
                in_dist: TRAIN_TOP.contains(&theme),
            });
        }
    }
    out
}

fn ground_truth(corpus: &Corpus, q: &Query) -> BTreeSet<NodeId> {
    let need = if q.attrs.len() > 2 { 2 } else { 1 };
    corpus
        .items
        .iter()
        .filter_map(|(id, (cat, toks))| {
            let theme_ok = corpus
                .cat_theme
                .get(cat)
                .map(|t| t == &q.theme)
                .unwrap_or(false);
            let hits = q.attrs.iter().filter(|a| toks.contains(*a)).count();
            if theme_ok && hits >= need {
                Some(*id)
            } else {
                None
            }
        })
        .collect()
}

fn target_cat(corpus: &Corpus, theme: &str) -> Option<NodeId> {
    corpus
        .cat_theme
        .iter()
        .find(|(_, t)| t.as_str() == theme)
        .map(|(id, _)| *id)
}

fn metrics(returned: &[NodeId], relevant: &BTreeSet<NodeId>) -> (f64, f64) {
    let hit = returned.iter().filter(|id| relevant.contains(id)).count() as f64;
    let recall = if relevant.is_empty() {
        1.0
    } else {
        hit / relevant.len() as f64
    };
    let precision = if returned.is_empty() {
        0.0
    } else {
        hit / returned.len() as f64
    };
    (recall, precision)
}

// --- approach A: flat vector top-k over all digests
fn approach_flat(
    store: &PweStore,
    corpus: &Corpus,
    emb: &dyn Embedder,
    query: &str,
) -> Vec<NodeId> {
    let qv = emb.embed(query);
    let mut scored: Vec<(f32, NodeId)> = corpus
        .index
        .catalog
        .nodes
        .iter()
        .filter_map(|n| {
            store
                .snapshot()
                .digests
                .get(&n.id.to_string())
                .map(|d| (cosine(&qv, &d.vec), n.id))
        })
        .collect();
    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.to_urn().cmp(&b.1.to_urn()))
    });
    scored.into_iter().take(K).map(|(_, id)| id).collect()
}

// --- approach B: query-blind BFS budget from the root (static floor)
fn approach_static(corpus: &Corpus) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut queue = std::collections::VecDeque::new();
    queue.push_back(corpus.root);
    while let Some(n) = queue.pop_front() {
        for e in corpus
            .index
            .graph
            .get_outgoing(n, Some(RelationshipKind::Sub))
        {
            queue.push_back(e.target);
        }
        if n != corpus.root {
            out.push(n);
            if out.len() >= K {
                break;
            }
        }
    }
    out
}

// --- approaches C/D: pee routing, then rank items under the chosen category
fn approach_routed(
    store: &PweStore,
    corpus: &Corpus,
    emb: &dyn Embedder,
    q: &Query,
) -> (Vec<NodeId>, Option<NodeId>) {
    let res = store.route(
        &corpus.index.graph,
        corpus.root,
        &q.text,
        emb,
        &RouteOptions::default(),
    );
    if res.unmatched || res.path.len() < 2 {
        return (Vec::new(), None);
    }
    let cat_urn = &res.path[1];
    let Some(cat) = corpus
        .cat_theme
        .keys()
        .find(|c| c.to_urn() == *cat_urn)
        .copied()
    else {
        return (Vec::new(), None);
    };
    let qv = emb.embed(&q.text);
    let mut scored: Vec<(f32, NodeId)> = corpus
        .items
        .iter()
        .filter(|(_, (c, _))| *c == cat)
        .map(|(id, _)| {
            let sim = store
                .snapshot()
                .digests
                .get(&id.to_string())
                .map(|d| cosine(&qv, &d.vec))
                .unwrap_or(0.0);
            (sim, *id)
        })
        .collect();
    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.to_urn().cmp(&b.1.to_urn()))
    });
    (
        scored.into_iter().take(K).map(|(_, id)| id).collect(),
        Some(cat),
    )
}

#[derive(Default, Clone)]
struct Agg {
    recall: f64,
    precision: f64,
    first_hit: f64,
    first_n: usize,
    n: usize,
    ms: f64,
}

type AggMap = BTreeMap<String, BTreeMap<&'static str, Agg>>;

/// Per-theme aggregation: (approach, theme) -> sums.
type AggCatMap = BTreeMap<(String, String), Agg>;

#[allow(clippy::too_many_arguments)]
fn record(
    agg: &mut AggMap,
    agg_cat: &mut AggCatMap,
    approach: &str,
    split: &'static str,
    theme: &str,
    returned: &[NodeId],
    relevant: &BTreeSet<NodeId>,
    first_hit: Option<bool>,
    ms: f64,
) {
    let (recall, precision) = metrics(returned, relevant);
    for bucket in ["all", split] {
        let e = agg
            .entry(approach.to_string())
            .or_default()
            .entry(bucket)
            .or_default();
        e.recall += recall;
        e.precision += precision;
        e.n += 1;
        e.ms += ms;
        if let Some(hit) = first_hit {
            e.first_hit += if hit { 1.0 } else { 0.0 };
            e.first_n += 1;
        }
    }
    let e = agg_cat
        .entry((approach.to_string(), theme.to_string()))
        .or_default();
    e.recall += recall;
    e.precision += precision;
    e.n += 1;
    e.ms += ms;
    if let Some(hit) = first_hit {
        e.first_hit += if hit { 1.0 } else { 0.0 };
        e.first_n += 1;
    }
}

fn tier(i: u64) -> EvalSource {
    match i % 3 {
        0 => EvalSource::User,
        1 => EvalSource::Outcome,
        _ => EvalSource::Agent,
    }
}

fn themed_cat(corpus: &Corpus, theme: &str) -> NodeId {
    target_cat(corpus, theme).unwrap_or(corpus.root)
}

/// Biased theme sampler shared by both training regimes (60% backpack,
/// 20% handbag, 20% uniform over themes).
fn sample_theme(rng: &mut Lcg) -> &'static str {
    let pick = rng.next() % 100;
    if pick < 60 {
        "backpack"
    } else if pick < 80 {
        "handbag"
    } else {
        THEMES[(rng.next() as usize) % THEMES.len()]
    }
}

/// D+ regime: positive-only events straight at the true category.
fn train_positive_only(store: &mut PweStore, corpus: &Corpus) {
    let mut rng = Lcg(7);
    for i in 0..TRAIN_EVENTS as u64 {
        let theme = sample_theme(&mut rng);
        let cat = themed_cat(corpus, theme);
        store
            .record_event(RouteEventDraft {
                query: format!("{theme} history"),
                hops: vec![(corpus.root, cat)],
                eval: 1.0,
                source: tier(i),
            })
            .unwrap();
    }
    let rep = store.apply_pending().unwrap();
    assert_eq!(rep.applied, TRAIN_EVENTS);
}

/// D± regime: on-policy — route with the *current* store, evaluate the
/// landed category against the query's true theme (10% feedback noise),
/// record. Applies run periodically during training (as a plugin/worker
/// pair would), so later routes see evolved weights — true feedback loop,
/// not a batch simulation.
fn train_on_policy(store: &mut PweStore, corpus: &Corpus, emb: &dyn Embedder) {
    let mut rng = Lcg(11);
    let gen_before = store.generation();
    let attr_sets: [&str; 3] = ["black brown leather", "white fabric", "premium metal"];
    for i in 0..TRAIN_EVENTS as u64 {
        let theme = sample_theme(&mut rng);
        let attrs = attr_sets[(rng.next() as usize) % attr_sets.len()];
        let qtext = format!("{theme} {attrs}");
        let res = store.route(
            &corpus.index.graph,
            corpus.root,
            &qtext,
            emb,
            &RouteOptions::default(),
        );
        if res.unmatched || res.path.len() < 2 {
            continue;
        }
        let landed_urn = &res.path[1];
        let landed = corpus
            .cat_theme
            .keys()
            .find(|c| c.to_urn() == *landed_urn)
            .copied();
        let correct = landed == target_cat(corpus, theme);
        let mut eval = if correct { 1.0 } else { -1.0 };
        if rng.next().is_multiple_of(10) {
            eval = -eval; // 10% feedback noise
        }
        if let Some(cat) = landed {
            store
                .record_event(RouteEventDraft {
                    query: qtext,
                    hops: vec![(corpus.root, cat)],
                    eval,
                    source: tier(i),
                })
                .unwrap();
            if (i + 1).is_multiple_of(25) {
                store.apply_pending().unwrap();
            }
        }
    }
    store.apply_pending().unwrap();
    assert!(
        store.generation() > gen_before,
        "on-policy training must publish generations"
    );
}

fn eval_routed_phase(
    agg: &mut AggMap,
    agg_cat: &mut AggCatMap,
    store: &PweStore,
    corpus: &Corpus,
    emb: &dyn Embedder,
    queries: &[Query],
    approach: &str,
) {
    for q in queries {
        let rel = ground_truth(corpus, q);
        let split: &'static str = if q.in_dist { "in-dist" } else { "ood" };
        let target = target_cat(corpus, &q.theme);
        let t0 = Instant::now();
        let (ret, chosen) = approach_routed(store, corpus, emb, q);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        record(
            agg,
            agg_cat,
            approach,
            split,
            &q.theme,
            &ret,
            &rel,
            Some(chosen == target),
            ms,
        );
    }
}

// --- approach GZ: kNN graph over embedding geometry + representative budget
// (mirrors GraphRAG Zero's published shape: embedding-derived graph,
// seed + neighborhood expansion, budget spread across clusters instead
// of pure top-k. GZ discovers clusters statistically and is proprietary;
// here authored top categories play the cluster role. First-hit is not
// defined for GZ (no first hop) — recorded as None like B.)

fn build_knn(corpus: &Corpus, store: &PweStore, k: usize) -> BTreeMap<NodeId, BTreeSet<NodeId>> {
    let digests = &store.snapshot().digests;
    let items: Vec<(NodeId, Vec<f32>)> = corpus
        .items
        .keys()
        .filter_map(|id| digests.get(&id.to_string()).map(|d| (*id, d.vec.clone())))
        .collect();
    let mut adj: BTreeMap<NodeId, BTreeSet<NodeId>> = BTreeMap::new();
    for i in 0..items.len() {
        let mut sims: Vec<(f32, usize)> = Vec::with_capacity(items.len().saturating_sub(1));
        for j in 0..items.len() {
            if j != i {
                sims.push((cosine(&items[i].1, &items[j].1), j));
            }
        }
        sims.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| items[a.1].0.to_urn().cmp(&items[b.1].0.to_urn()))
        });
        for &(_, j) in sims.iter().take(k) {
            adj.entry(items[i].0).or_default().insert(items[j].0);
            adj.entry(items[j].0).or_default().insert(items[i].0);
        }
    }
    adj
}

fn approach_gz(
    corpus: &Corpus,
    store: &PweStore,
    knn: &BTreeMap<NodeId, BTreeSet<NodeId>>,
    emb: &dyn Embedder,
    q: &Query,
) -> Vec<NodeId> {
    let qv = emb.embed(&q.text);
    let digests = &store.snapshot().digests;
    let sim: BTreeMap<NodeId, f32> = corpus
        .items
        .keys()
        .map(|id| {
            let s = digests
                .get(&id.to_string())
                .map(|d| cosine(&qv, &d.vec))
                .unwrap_or(0.0);
            (*id, s)
        })
        .collect();
    let mut ranked: Vec<(f32, NodeId)> = sim.iter().map(|(id, s)| (*s, *id)).collect();
    ranked.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.to_urn().cmp(&b.1.to_urn()))
    });
    let seeds: Vec<NodeId> = ranked.iter().take(3).map(|&(_, id)| id).collect();
    // 2-hop expansion over the embedding-geometry graph.
    let mut cand: BTreeSet<NodeId> = seeds.iter().copied().collect();
    let mut frontier = seeds;
    for _ in 0..2 {
        let mut next = Vec::new();
        for n in &frontier {
            if let Some(ns) = knn.get(n) {
                for m in ns {
                    if cand.insert(*m) {
                        next.push(*m);
                    }
                }
            }
        }
        frontier = next;
    }
    // Representative allocation: round-robin across top categories,
    // best-sim first within each cluster, clusters ordered by best sim.
    let mut by_cluster: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
    for id in &cand {
        if let Some((cat, _)) = corpus.items.get(id) {
            by_cluster.entry(*cat).or_default().push(*id);
        }
    }
    for v in by_cluster.values_mut() {
        v.sort_by(|a, b| {
            sim[b]
                .partial_cmp(&sim[a])
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.to_urn().cmp(&b.to_urn()))
        });
    }
    let mut clusters: Vec<NodeId> = by_cluster.keys().copied().collect();
    clusters.sort_by(|a, b| {
        let ba = by_cluster[a].first().map_or(0.0, |id| sim[id]);
        let bb = by_cluster[b].first().map_or(0.0, |id| sim[id]);
        bb.partial_cmp(&ba)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.to_urn().cmp(&b.to_urn()))
    });
    let mut out: Vec<NodeId> = Vec::new();
    let mut taken: BTreeMap<NodeId, usize> = BTreeMap::new();
    while out.len() < K {
        let mut progressed = false;
        for c in &clusters {
            let i = taken.entry(*c).or_insert(0);
            if let Some(id) = by_cluster[c].get(*i) {
                out.push(*id);
                *i += 1;
                progressed = true;
                if out.len() >= K {
                    break;
                }
            }
        }
        if !progressed {
            break;
        }
    }
    out
}

// --- real local embedding model (feature `real-embed`, bench-only):
// ONNX session + tokenizer from a model dir (model.onnx + vocab.txt),
// mean pooling + L2 normalize (sentence-transformers MiniLM semantics).

/// Minimal BERT WordPiece tokenizer (uncased) over `vocab.txt` —
/// bench-grade: lowercase + whitespace/punctuation split, greedy
/// longest-match with `##` continuations, `[UNK]` fallback. Avoids the
/// `tokenizers` crate (its esaxx-rs C++ dep links MSVC /MT against
/// ort's /MD binaries — LNK2038 on Windows).
#[cfg(feature = "real-embed")]
struct WordPieceTokenizer {
    vocab: std::collections::HashMap<String, u32>,
    unk_id: i64,
    cls_id: i64,
    sep_id: i64,
}

#[cfg(feature = "real-embed")]
impl WordPieceTokenizer {
    fn load(dir: &std::path::Path) -> Result<Self, Box<dyn std::error::Error>> {
        let text = std::fs::read_to_string(dir.join("vocab.txt"))?;
        let mut vocab = std::collections::HashMap::new();
        for (i, line) in text.lines().enumerate() {
            vocab.insert(line.to_string(), i as u32);
        }
        let get = |t: &str| -> Result<i64, Box<dyn std::error::Error>> {
            vocab
                .get(t)
                .map(|id| i64::from(*id))
                .ok_or_else(|| format!("vocab.txt missing special token {t}").into())
        };
        let unk_id = get("[UNK]")?;
        let cls_id = get("[CLS]")?;
        let sep_id = get("[SEP]")?;
        Ok(Self {
            vocab,
            unk_id,
            cls_id,
            sep_id,
        })
    }

    /// (input_ids, attention_mask) for a single sequence.
    fn encode(&self, text: &str) -> (Vec<i64>, Vec<i64>) {
        let mut basics: Vec<String> = Vec::new();
        let mut cur = String::new();
        for ch in text.chars() {
            let ch = ch.to_lowercase().next().unwrap_or(ch);
            if ch.is_whitespace() {
                if !cur.is_empty() {
                    basics.push(std::mem::take(&mut cur));
                }
            } else if ch.is_alphanumeric() {
                cur.push(ch);
            } else {
                if !cur.is_empty() {
                    basics.push(std::mem::take(&mut cur));
                }
                basics.push(ch.to_string());
            }
        }
        if !cur.is_empty() {
            basics.push(cur);
        }
        let mut ids: Vec<i64> = vec![self.cls_id];
        for tok in &basics {
            if tok.chars().count() > 100 {
                ids.push(self.unk_id);
                continue;
            }
            let mut start = 0usize;
            let mut word_ids: Vec<i64> = Vec::new();
            let mut failed = false;
            while start < tok.len() {
                let mut end = tok.len();
                let mut found: Option<i64> = None;
                while start < end {
                    let substr = &tok[start..end];
                    let key = if start == 0 {
                        substr.to_string()
                    } else {
                        format!("##{substr}")
                    };
                    if let Some(id) = self.vocab.get(&key) {
                        found = Some(i64::from(*id));
                        break;
                    }
                    end = tok[..end]
                        .char_indices()
                        .next_back()
                        .map(|(i, _)| i)
                        .unwrap_or(start);
                }
                match found {
                    Some(id) => {
                        word_ids.push(id);
                        start = end;
                    }
                    None => {
                        failed = true;
                        break;
                    }
                }
            }
            if failed {
                ids.push(self.unk_id);
            } else {
                ids.extend(word_ids);
            }
        }
        ids.push(self.sep_id);
        let mask = vec![1i64; ids.len()];
        (ids, mask)
    }
}

#[cfg(feature = "real-embed")]
struct OnnxEmbedder {
    session: std::sync::Mutex<ort::session::Session>,
    // Declared after `session` so it drops after it (session borrows env).
    _environment: ort::environment::Environment,
    tokenizer: WordPieceTokenizer,
    model_id: String,
    dim: usize,
}

#[cfg(feature = "real-embed")]
impl OnnxEmbedder {
    fn load(dir: &std::path::Path) -> Result<Self, Box<dyn std::error::Error>> {
        let environment = ort::environment::init()
            .with_name("hsht-routing-bench")
            .build()?;
        let session = ort::session::Session::builder(&environment)?
            .with_optimization_level(ort::session::builder::GraphOptimizationLevel::Level3)?
            .commit_from_file(dir.join("model.onnx"))?;
        let tokenizer = WordPieceTokenizer::load(dir)?;
        let model_id = format!(
            "onnx:{}",
            dir.file_name().and_then(|s| s.to_str()).unwrap_or("model")
        );
        let mut emb = Self {
            session: std::sync::Mutex::new(session),
            _environment: environment,
            tokenizer,
            model_id,
            dim: 0,
        };
        emb.dim = emb.embed("probe").len();
        Ok(emb)
    }
}

#[cfg(feature = "real-embed")]
impl Embedder for OnnxEmbedder {
    fn embed(&self, text: &str) -> Vec<f32> {
        let (ids, mask) = self.tokenizer.encode(text);
        let n = ids.len().max(1);
        let shape = [1usize, n];
        let mk = |v: &[i64]| (shape, v.to_vec());
        let types = vec![0i64; n];
        let inputs = ort::inputs![
            "input_ids" => ort::value::Tensor::from_array(mk(&ids)).expect("input_ids tensor"),
            "attention_mask" => ort::value::Tensor::from_array(mk(&mask)).expect("mask tensor"),
            "token_type_ids" => ort::value::Tensor::from_array(mk(&types)).expect("types tensor"),
        ];
        let data: Vec<f32> = {
            let mut session = self.session.lock().expect("session lock");
            let outputs = session.run(inputs).expect("onnx run");
            outputs["last_hidden_state"]
                .try_extract_tensor::<f32>()
                .expect("last_hidden_state f32")
                .1
                .to_vec()
        };
        let dim = data.len() / n;
        let mut pooled = vec![0f32; dim];
        let mut denom = 0f32;
        for t in 0..n {
            let m = mask[t] as f32;
            denom += m;
            for d in 0..dim {
                pooled[d] += m * data[t * dim + d];
            }
        }
        let denom = denom.max(1e-9);
        let mut norm = 0f32;
        for v in &mut pooled {
            *v /= denom;
            norm += *v * *v;
        }
        let norm = norm.sqrt().max(1e-9);
        pooled.iter().map(|v| v / norm).collect()
    }

    fn dim(&self) -> usize {
        self.dim
    }

    fn model_id(&self) -> &str {
        &self.model_id
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let json_out = args.iter().any(|a| a == "--json");
    let poison = args.iter().any(|a| a == "--poison");
    let depth: usize = args
        .iter()
        .position(|a| a == "--depth")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);
    let categories: usize = args
        .iter()
        .position(|a| a == "--categories")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(CATEGORIES);
    let per_category: usize = args
        .iter()
        .position(|a| a == "--per-category")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(PER_CATEGORY);
    let embed_arg: Option<String> = args
        .iter()
        .position(|a| a == "--embed")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let _model_dir: Option<String> = args
        .iter()
        .position(|a| a == "--model-dir")
        .and_then(|i| args.get(i + 1))
        .cloned();
    #[cfg(not(feature = "real-embed"))]
    if embed_arg.as_deref() == Some("real") {
        eprintln!("--embed real requires building with --features real-embed");
        return;
    }
    let corpus = build_corpus(depth, poison, categories, per_category);
    let emb_stub = HashEmbedder::default();
    #[cfg(feature = "real-embed")]
    let emb_real: Option<OnnxEmbedder> = if embed_arg.as_deref() == Some("real") {
        let dir = _model_dir
            .clone()
            .expect("--embed real requires --model-dir <dir>");
        Some(
            OnnxEmbedder::load(std::path::Path::new(&dir))
                .expect("load onnx embedder (model.onnx + tokenizer.json in dir)"),
        )
    } else {
        None
    };
    #[cfg(feature = "real-embed")]
    let emb: &dyn Embedder = emb_real
        .as_ref()
        .map_or(&emb_stub as &dyn Embedder, |e| e as &dyn Embedder);
    #[cfg(not(feature = "real-embed"))]
    let emb: &dyn Embedder = &emb_stub;
    let model_id = emb.model_id().to_string();
    let queries = eval_queries();

    // Shared digests (identical for every approach): refresh once on the
    // base store; trained stores are opened on cloned indexes sharing the
    // same catalog/graph but isolated sidecars.
    let mut base = PweStore::open(&corpus.index.cache_dir).unwrap();
    base.refresh_digests(&corpus.index, emb).unwrap();

    let mut agg: AggMap = BTreeMap::new();
    let mut agg_cat: AggCatMap = BTreeMap::new();

    // Phase 1: A (flat), B (static), C (routed, uniform priors).
    for q in &queries {
        let rel = ground_truth(&corpus, q);
        let split: &'static str = if q.in_dist { "in-dist" } else { "ood" };
        let target = target_cat(&corpus, &q.theme);

        let t0 = Instant::now();
        let ret_a = approach_flat(&base, &corpus, emb, &q.text);
        let ms_a = t0.elapsed().as_secs_f64() * 1000.0;
        let first_a = ret_a.first().map(|top| {
            Some(*top) == target
                || corpus
                    .items
                    .get(top)
                    .map(|(c, _)| *c == target.unwrap_or(corpus.root))
                    .unwrap_or(false)
        });
        record(
            &mut agg,
            &mut agg_cat,
            "A flat",
            split,
            &q.theme,
            &ret_a,
            &rel,
            first_a,
            ms_a,
        );

        let t0 = Instant::now();
        let ret_b = approach_static(&corpus);
        let ms_b = t0.elapsed().as_secs_f64() * 1000.0;
        record(
            &mut agg,
            &mut agg_cat,
            "B static",
            split,
            &q.theme,
            &ret_b,
            &rel,
            None,
            ms_b,
        );
    }
    eval_routed_phase(
        &mut agg,
        &mut agg_cat,
        &base,
        &corpus,
        emb,
        &queries,
        "C routed-uniform",
    );

    // Phase 1b: GZ-style — kNN graph over embedding geometry (from base
    // digests), seeds + 2-hop expansion, representative budget spread
    // across authored top categories. Skipped above 8000 items (kNN is
    // O(n^2) cosine in this bench harness).
    if corpus.items.len() <= 8000 {
        let knn = build_knn(&corpus, &base, 5);
        for q in &queries {
            let rel = ground_truth(&corpus, q);
            let split: &'static str = if q.in_dist { "in-dist" } else { "ood" };
            let t0 = Instant::now();
            let ret_gz = approach_gz(&corpus, &base, &knn, emb, q);
            let ms_gz = t0.elapsed().as_secs_f64() * 1000.0;
            record(
                &mut agg,
                &mut agg_cat,
                "GZ knn-repr",
                split,
                &q.theme,
                &ret_gz,
                &rel,
                None,
                ms_gz,
            );
        }
    }

    // Phase 2a: D+ positive-only training on its own store.
    let idx_pos = index_with_cache(&corpus, "pos");
    let mut store_pos = PweStore::open(&idx_pos.cache_dir).unwrap();
    store_pos.refresh_digests(&idx_pos, emb).unwrap();
    train_positive_only(&mut store_pos, &corpus);
    eval_routed_phase(
        &mut agg,
        &mut agg_cat,
        &store_pos,
        &corpus,
        emb,
        &queries,
        "D+ routed-pos",
    );

    // Phase 2b: D± on-policy training on its own store.
    let idx_onp = index_with_cache(&corpus, "onp");
    let mut store_onp = PweStore::open(&idx_onp.cache_dir).unwrap();
    store_onp.refresh_digests(&idx_onp, emb).unwrap();
    train_on_policy(&mut store_onp, &corpus, emb);
    eval_routed_phase(
        &mut agg,
        &mut agg_cat,
        &store_onp,
        &corpus,
        emb,
        &queries,
        "D± routed-onpolicy",
    );

    // Phase 2c: delta calibration grid (D± on-policy at several pour
    // rates; delta is in units of the neutral seed mass = 1 — see
    // results doc for the physical reading).
    for (suffix, delta) in [("d002", 0.02f64), ("d005", 0.05), ("d01", 0.1)] {
        let idx_g = index_with_cache(&corpus, suffix);
        let mut store_g = PweStore::open(&idx_g.cache_dir).unwrap();
        store_g.set_learn_params(hsht_pwe::LearnParams {
            delta,
            ..Default::default()
        });
        store_g.refresh_digests(&idx_g, emb).unwrap();
        train_on_policy(&mut store_g, &corpus, emb);
        eval_routed_phase(
            &mut agg,
            &mut agg_cat,
            &store_g,
            &corpus,
            emb,
            &queries,
            &format!("D± δ={delta}"),
        );
    }

    // Per-theme cells (means over the theme's queries) for JSON + text.
    let mut by_theme = serde_json::Map::new();
    for theme in THEMES {
        let mut row = serde_json::Map::new();
        for approach in [
            "A flat",
            "C routed-uniform",
            "D+ routed-pos",
            "D± routed-onpolicy",
            "GZ knn-repr",
        ] {
            if let Some(a) = agg_cat.get(&(approach.to_string(), theme.to_string())) {
                row.insert(
                    approach.to_string(),
                    json!({
                        "r10": a.recall / a.n.max(1) as f64,
                        "p10": a.precision / a.n.max(1) as f64,
                        "first_hit": if a.first_n > 0 { Some(a.first_hit / a.first_n as f64) } else { None::<f64> },
                        "n": a.n,
                    }),
                );
            }
        }
        by_theme.insert(theme.to_string(), serde_json::Value::Object(row));
    }

    if json_out {
        let mut rows = Vec::new();
        for (approach, splits) in &agg {
            for (split, a) in splits {
                let first_hit = if a.first_n > 0 {
                    json!(a.first_hit / a.first_n as f64)
                } else {
                    serde_json::Value::Null
                };
                rows.push(json!({
                    "approach": approach,
                    "split": split,
                    "n": a.n,
                    "recall_at_k": a.recall / a.n.max(1) as f64,
                    "precision_at_k": a.precision / a.n.max(1) as f64,
                    "first_hit": first_hit,
                    "avg_ms": a.ms / a.n.max(1) as f64,
                }));
            }
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "k": K, "depth": depth, "poison": poison, "categories": categories,
                "per_category": per_category, "embedder": model_id,
                "rows": rows,
                "by_theme": by_theme,
                "generations": {
                    "C": base.generation(),
                    "D+": store_pos.generation(),
                    "D±": store_onp.generation(),
                }
            }))
            .unwrap()
        );
    } else {
        println!(
            "routing compare (K={K}, depth={depth}, cats={categories}, per={per_category}, poison={poison}, synthetic ground truth, embedder={model_id})"
        );
        println!(
            "{:<18} {:>8} {:>5} {:>7} {:>7} {:>10} {:>9}",
            "approach", "split", "n", "R@10", "P@10", "first-hit", "avg ms"
        );
        for (approach, splits) in &agg {
            for split in ["all", "in-dist", "ood"] {
                let Some(a) = splits.get(split) else { continue };
                let first = if a.first_n > 0 {
                    format!("{:.2}", a.first_hit / a.first_n as f64)
                } else {
                    "—".to_string()
                };
                println!(
                    "{:<18} {:>8} {:>5} {:>7.3} {:>7.3} {:>10} {:>9.3}",
                    approach,
                    split,
                    a.n,
                    a.recall / a.n.max(1) as f64,
                    a.precision / a.n.max(1) as f64,
                    first,
                    a.ms / a.n.max(1) as f64
                );
            }
        }
        println!("\nper-category (R@10/P@10/first-hit means over the theme's queries):");
        println!(
            "{:<14} {:>24} {:>24} {:>24} {:>24}",
            "theme", "A flat", "C routed-uniform", "D± routed-onpolicy", "GZ knn-repr"
        );
        for theme in THEMES {
            let cell = |approach: &str| -> String {
                match agg_cat.get(&(approach.to_string(), theme.to_string())) {
                    Some(a) if a.n > 0 => {
                        let hit = if a.first_n > 0 {
                            format!("{:.2}", a.first_hit / a.first_n as f64)
                        } else {
                            "—".to_string()
                        };
                        format!(
                            "{:.2}/{:.2}/{}",
                            a.recall / a.n as f64,
                            a.precision / a.n as f64,
                            hit
                        )
                    }
                    _ => "—".to_string(),
                }
            };
            println!(
                "{:<14} {:>24} {:>24} {:>24} {:>24}",
                theme,
                cell("A flat"),
                cell("C routed-uniform"),
                cell("D± routed-onpolicy"),
                cell("GZ knn-repr")
            );
        }
    }
}
