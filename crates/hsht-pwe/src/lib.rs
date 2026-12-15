//! HSHT learned routing layer ("pee embedding"), stage 1.
//!
//! A deletable sidecar over the static model: per-node content digests and
//! per-node local weight tables, learned on the cold path from events and read
//! on the hot path by [`PweStore::route`]. Documents are never modified;
//! wiping `.hsht-cache/pwe/` returns the pure static model.
//!
//! Honest scope of this stage:
//! - [`HashEmbedder`] is a deterministic lexical placeholder — the mechanics
//!   (digests, weights, events, generations, routing) are real and tested;
//!   semantic quality requires a real embedding model behind the same
//!   [`Embedder`] trait.
//! - Digests are subtree aggregates: a node's vector sums its own text
//!   embedding with all `@sub` descendants' (root-hop contrast needs the
//!   content *under* a category, not just its label). The normative
//!   profile crate and cross-mount routing are later stages
//!   (see `wiki/10-roadmap/graphrag-zero-comparison.md` §7).
//!
//! Design decisions baked in from the 2026-12-15 audit
//! (`wiki/10-roadmap/graphrag-zero-comparison.md` §7.1):
//! - generation-numbered snapshots with previous-generation retention
//!   (routes pin one generation; load falls back to the previous file);
//! - evaluation tiers (user > outcome > agent) with per-tier learning rates;
//! - discriminative relevance + per-depth beam (no cross-depth bias);
//! - an explicit no-match stop instead of wandering on stale priors;
//! - no document changes at all in the minimal variant: seeds are uniform
//!   and expectation multipliers live in a sidecar config file.

use hsht_core::{Error, NodeId, RelationshipKind, Result};
use hsht_graph::Graph;
use hsht_index::{CatalogNode, Index};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// Subdirectory of the index cache holding all pwe state.
pub const PWE_DIR: &str = "pwe";
/// Current-generation snapshot file.
pub const WEIGHTS_FILE: &str = "weights.json";
/// Previous-generation snapshot (retained on publish; load fallback).
pub const WEIGHTS_PREV_FILE: &str = "weights.prev.json";
/// Append-only event log (cold-path input).
pub const EVENTS_FILE: &str = "events.jsonl";
/// Optional hand-editable expectation/multiplier config.
pub const EXPECTATIONS_FILE: &str = "expectations.json";

// Learning constants live in `LearnParams` (persisted per snapshot,
// bench-calibrated) — see its definition near `WeightsSnapshot`.
/// A hop counts as "saturated" once it has at least this many applied samples.
pub const SATURATION_SAMPLES: u64 = 3;

// ---------------------------------------------------------------- embedder

/// Content embedding provider. Implementations must return L2-normalized
/// vectors (or the zero vector for empty input); [`cosine`] tolerates both.
pub trait Embedder: Send + Sync {
    /// Stable identifier stored alongside every digest (model pin).
    fn model_id(&self) -> &str;
    /// Vector dimension.
    fn dim(&self) -> usize;
    /// Embed one text payload.
    fn embed(&self, text: &str) -> Vec<f32>;
}

/// Tokenize for embedding/matching: lowercase, split on non-alphanumeric.
/// Token (not substring) matching is deliberate — "prod" must not fire
/// inside "product".
pub fn tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_lowercase())
        .collect()
}

/// Deterministic lexical placeholder embedder: hashed bag-of-tokens into
/// `dim` buckets, L2-normalized. Same text ⇒ same vector, always (no model
/// files, no network) — suitable for mechanics tests and plumbing demos.
/// Semantic quality is *not* claimed; plug a real model in via [`Embedder`].
#[derive(Clone, Debug)]
pub struct HashEmbedder {
    dim: usize,
    model_id: String,
}

impl Default for HashEmbedder {
    fn default() -> Self {
        Self::new(256)
    }
}

impl HashEmbedder {
    pub fn new(dim: usize) -> Self {
        assert!(dim > 0, "embedding dimension must be positive");
        Self {
            dim,
            model_id: format!("hash-embedder/{dim}"),
        }
    }
}

impl Embedder for HashEmbedder {
    fn model_id(&self) -> &str {
        &self.model_id
    }

    fn dim(&self) -> usize {
        self.dim
    }

    fn embed(&self, text: &str) -> Vec<f32> {
        let mut v = vec![0f32; self.dim];
        for tok in tokenize(text) {
            let h = blake3::hash(tok.as_bytes());
            let b = h.as_bytes();
            let n = u64::from_le_bytes(b[0..8].try_into().expect("blake3 digest is 32 bytes"));
            v[(n % self.dim as u64) as usize] += 1.0;
        }
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 0.0 {
            for x in &mut v {
                *x /= norm;
            }
        }
        v
    }
}

/// Cosine similarity; zero vectors yield 0.0. Result clamped to [-1, 1].
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let mut dot = 0f32;
    let mut na = 0f32;
    let mut nb = 0f32;
    for i in 0..a.len().min(b.len()) {
        dot += a[i] * b[i];
        na += a[i] * a[i];
        nb += b[i] * b[i];
    }
    if na == 0.0 || nb == 0.0 {
        return 0.0;
    }
    (dot / (na.sqrt() * nb.sqrt())).clamp(-1.0, 1.0)
}

// ------------------------------------------------------------------- types

/// One node's subtree digest: `vec` is the (unnormalized) sum of the node's
/// own text embedding and all `@sub` descendants' sums — cosine similarity
/// normalizes magnitude away. `content_key` is the recursive subtree key
/// (BLAKE3 over own fingerprint + sorted child keys), so any content change
/// anywhere below invalidates exactly the changed chain. Routing hint,
/// never identity — identity stays the UUIDv7 in the document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DigestEntry {
    pub content_key: String,
    pub model: String,
    pub vec: Vec<f32>,
}

/// Where an evaluation signal came from. Tiers scale the learning rate:
/// a self-confirming agent signal must move weights less than a human's.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EvalSource {
    /// Explicit user evaluation. Strongest signal.
    User,
    /// Downstream outcome (e.g. the picked asset was actually used).
    Outcome,
    /// The agent's own acceptance. Weakest — self-confirmation risk.
    Agent,
}

impl EvalSource {
    /// Learning-rate scale for this tier (relative to [`ALPHA_BASE`]).
    pub fn alpha_scale(&self) -> f64 {
        match self {
            EvalSource::User => 1.0,
            EvalSource::Outcome => 0.7,
            EvalSource::Agent => 0.25,
        }
    }

    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_lowercase().as_str() {
            "user" => Ok(EvalSource::User),
            "outcome" => Ok(EvalSource::Outcome),
            "agent" => Ok(EvalSource::Agent),
            other => Err(Error::InvalidBody(format!(
                "unknown eval source: {other} (user|outcome|agent)"
            ))),
        }
    }
}

/// One cold-path event: a route that was taken and how it was evaluated.
/// `hops` are (from, to) bare-UUID pairs in path order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RouteEvent {
    pub seq: u64,
    pub ts_ms: i64,
    pub query: String,
    pub hops: Vec<(String, String)>,
    /// Evaluation in [-1, 1]: +1 good, -1 bad.
    pub eval: f64,
    pub source: EvalSource,
}

/// Caller-side event draft (seq/timestamp assigned by the store).
#[derive(Clone, Debug)]
pub struct RouteEventDraft {
    pub query: String,
    pub hops: Vec<(NodeId, NodeId)>,
    pub eval: f64,
    pub source: EvalSource,
}

/// Outcome of a cold-path apply run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApplyReport {
    pub applied: usize,
    pub skipped: usize,
    pub generation: u64,
    pub applied_events: u64,
}

/// One hand-editable expectation rule: when the query contains `term` as a
/// token, multiply the prior of edge node→child by `factor`. Sidecar config
/// (stage 1 minimal variant — no document/profile involvement).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExpectationRule {
    pub node: String,
    pub term: String,
    pub child: String,
    pub factor: f64,
}

/// The published sidecar snapshot. Every publish bumps `generation`;
/// `weights.json` holds the current generation, `weights.prev.json` the
/// previous one (retained for crash fallback and in-flight readers).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WeightsSnapshot {
    pub generation: u64,
    /// NodeId (bare UUID) → digest.
    pub digests: BTreeMap<String, DigestEntry>,
    /// from-id → to-id → independent trust state. Masses are **not**
    /// normalized across siblings: each edge's value tracks how reliable
    /// content through it has proven (fat nodes are normal and meaningful),
    /// and negative feedback can drive an edge's mass to zero — strong,
    /// uncapped distrust is a feature, not a failure mode.
    pub weights: BTreeMap<String, BTreeMap<String, EdgeWeight>>,
    /// "from->to" (bare UUIDs) → applied sample count.
    pub samples: BTreeMap<String, u64>,
    /// High-water mark of applied event seqs.
    pub applied_events: u64,
    /// Learning parameters in effect for this snapshot (bench-calibrated).
    #[serde(default)]
    pub learn: LearnParams,
}

/// One directed edge's learned trust state: accumulated mass `m`
/// (unbounded, additive) and its precomputed squashed prior
/// `p = m/(1+m)` ∈ [0,1). `p` is materialized at apply/publish time so
/// the hot path performs no division or transcendentals.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EdgeWeight {
    pub m: f64,
    pub p: f32,
    /// Materialized exploration bonus (cold path): `explore/(1+samples)`.
    /// Hot routing only reads it — no sqrt/log/division per hop.
    #[serde(default)]
    pub bonus: f32,
}

/// Cold-path learning parameters. Defaults are starting points for bench
/// calibration (`routing_compare`), not tuned truths.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LearnParams {
    /// Mass poured per unit eval (before tier scaling).
    pub delta: f64,
    /// Mass of a never-observed edge; its prior is `squash(seed_mass)`.
    pub seed_mass: f64,
    /// Forgetting pull toward `seed_mass` per applied hop on the same row.
    pub forgetting: f64,
    /// Exploration scale: an edge's materialized bonus is
    /// `explore/(1+samples)` (max at zero samples, decays with evidence).
    pub explore: f64,
    /// Traffic regulator (cold path, applied on apply): winsorizes pours
    /// of per-hop bursts within one apply batch and sheds excess mass
    /// from hot branches. Passive-reactive; zero hot-path cost.
    #[serde(default = "default_true")]
    pub regulator: bool,
    /// Per-hop per-batch event cap before pour damping kicks in.
    #[serde(default = "default_burst_cap")]
    pub burst_cap: u64,
    /// Batch row-share above which a branch counts as hot and is shed.
    #[serde(default = "default_hot_share")]
    pub hot_share: f64,
    /// Fraction of (m − seed) shed from a hot branch per apply.
    #[serde(default = "default_hot_shed")]
    pub hot_shed: f64,
}

fn default_true() -> bool {
    true
}

fn default_burst_cap() -> u64 {
    25
}

fn default_hot_share() -> f64 {
    0.6
}

fn default_hot_shed() -> f64 {
    0.1
}

impl Default for LearnParams {
    fn default() -> Self {
        Self {
            delta: 0.02,
            seed_mass: 1.0,
            forgetting: 0.01,
            explore: 0.5,
            regulator: true,
            burst_cap: 25,
            hot_share: 0.6,
            hot_shed: 0.1,
        }
    }
}

/// Saturating map [0,∞) → [0,1): Möbius squash `m/(1+m)`. Cold path only
/// (results are stored per edge); deep distrust (m→0) stays expressible.
fn squash(m: f64) -> f32 {
    if m <= 0.0 {
        0.0
    } else {
        (m / (1.0 + m)) as f32
    }
}

/// `exp(x)` for x ∈ [−3, 3] via a 1024-entry table built once
/// (nearest entry; step ≈0.006, far below embedder noise). Routing
/// relevance sharpness uses this so the hot path never calls libm
/// transcendentals — table loads and multiplies only.
fn exp_lut(x: f64) -> f64 {
    const N: usize = 1024;
    static TABLE: OnceLock<[f32; N]> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t = [0f32; N];
        for (i, v) in t.iter_mut().enumerate() {
            let xv = -3.0 + 6.0 * (i as f64) / (N - 1) as f64;
            *v = xv.exp() as f32;
        }
        t
    });
    let clamped = x.clamp(-3.0, 3.0);
    let idx = (((clamped + 3.0) / 6.0) * (N - 1) as f64).round() as usize;
    table[idx.min(N - 1)] as f64
}

/// Routing knobs. Defaults: follow `@sub` edges, depth 6, beam 2,
/// no-match epsilon 0.02 against the best child similarity.
#[derive(Clone, Debug)]
pub struct RouteOptions {
    pub depth: u32,
    pub beam: usize,
    pub kinds: Vec<RelationshipKind>,
    pub no_match_eps: f32,
    /// Pairwise-tournament uncertainty threshold: a hop whose chosen
    /// score share `s/(s1+s2)` against the runner-up sibling falls below
    /// this is flagged uncertain (the system is allowed to be unsure —
    /// vague/relational queries are a normal mode, not a failure).
    pub uncertainty_margin: f64,
    /// Relevance sharpness: the discriminative-relevance factor is
    /// `exp(rel_sharpness · disc)` (table-lookup, hot-path cheap) instead
    /// of the linear `1 + disc`, so a strong contrast can outweigh a
    /// saturated prior at the root hop.
    pub rel_sharpness: f32,
}

impl Default for RouteOptions {
    fn default() -> Self {
        Self {
            depth: 6,
            beam: 2,
            kinds: vec![RelationshipKind::Sub],
            no_match_eps: 0.02,
            uncertainty_margin: 0.65,
            rel_sharpness: 2.0,
        }
    }
}

/// One scored hop of a chosen route.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HopScore {
    pub from: String,
    pub to: String,
    pub prior: f64,
    pub sim: f32,
    pub disc: f32,
    pub multiplier: f64,
    pub score: f64,
    pub samples: u64,
    /// Pairwise tournament margin against the runner-up sibling:
    /// `score/(score1+score2)` (0.5 = dead heat, ~1.0 = uncontested).
    pub margin: f64,
    /// True when `margin` is below the uncertainty threshold.
    pub uncertain: bool,
}

/// Result of a route query, pinned to the snapshot generation it read.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RouteResult {
    pub start: String,
    pub query: String,
    pub generation: u64,
    pub model: String,
    /// URNs from start to terminal (inclusive).
    pub path: Vec<String>,
    pub hops: Vec<HopScore>,
    /// Geometric mean of hop scores (depth-fair path quality).
    pub path_score: f64,
    /// False when evidence was incomplete (missing digests on the path,
    /// or the path stopped at a no-match node).
    pub complete: bool,
    /// True when any hop on the path has fewer than
    /// [`SATURATION_SAMPLES`] applied samples (still learning).
    pub saturating: bool,
    /// True when any hop on the path was pairwise-close (margin below
    /// threshold): the route is a best guess, honestly flagged.
    pub uncertain: bool,
    /// True when no child matched the query well enough to descend.
    pub unmatched: bool,
}

// ------------------------------------------------------------------- store

/// Append-only archive of applied events (audit trail). The hot log
/// (`EVENTS_FILE`) holds only unapplied events between applies.
const EVENTS_ARCHIVE_FILE: &str = "events.archive.jsonl";

/// The pwe sidecar store: snapshot + expectations, rooted at
/// `<cache_dir>/pwe/`. All state is derived — deleting the directory
/// returns the pure static model (documents are never touched).
#[derive(Debug)]
pub struct PweStore {
    dir: PathBuf,
    snapshot: WeightsSnapshot,
    expectations: Vec<ExpectationRule>,
    /// Precomputed `squash(learn.seed_mass)` — hot path never divides.
    seed_prior: f32,
    /// Precomputed seed exploration bonus (`explore/(1+0)`).
    seed_bonus: f32,
    /// Next event seq, assigned from memory (recomputed once at open
    /// from snapshot watermark + hot-log tail). Recording must never
    /// re-read the log — that was O(n) per record, O(n²) overall.
    next_seq: u64,
}

impl PweStore {
    /// Open (or lazily create) the store under `cache_dir`'s `pwe/`
    /// subdirectory. Loads the current snapshot, falling back to the
    /// previous generation if the current file is missing/corrupt.
    pub fn open(cache_dir: &Path) -> Result<Self> {
        let dir = cache_dir.join(PWE_DIR);
        let snapshot = load_snapshot(&dir);
        let seed_prior = squash(snapshot.learn.seed_mass);
        let seed_bonus = snapshot.learn.explore as f32;
        let expectations = load_expectations(&dir);
        let (events, _) = read_events(&dir);
        let max_in_log = events.iter().map(|e| e.seq).max().unwrap_or(0);
        let next_seq = snapshot.applied_events.max(max_in_log) + 1;
        Ok(Self {
            dir,
            snapshot,
            expectations,
            seed_prior,
            seed_bonus,
            next_seq,
        })
    }

    /// Directory holding all pwe state.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Current snapshot generation.
    pub fn generation(&self) -> u64 {
        self.snapshot.generation
    }

    /// Read-only access to the current snapshot.
    pub fn snapshot(&self) -> &WeightsSnapshot {
        &self.snapshot
    }

    /// Learning parameters in effect.
    pub fn learn_params(&self) -> LearnParams {
        self.snapshot.learn
    }

    /// Replace learning parameters (bench calibration); persisted on the
    /// next publish.
    pub fn set_learn_params(&mut self, learn: LearnParams) {
        self.snapshot.learn = learn;
        self.seed_prior = squash(learn.seed_mass);
        self.seed_bonus = learn.explore as f32;
    }

    /// (Re)compute subtree-aggregate digests. Only subtrees whose recursive
    /// content key or embedding model changed are re-embedded (changed
    /// chains only); vanished nodes are pruned. Publishes iff anything
    /// changed. Returns the number of recomputed digests.
    pub fn refresh_digests(&mut self, index: &Index, embedder: &dyn Embedder) -> Result<usize> {
        let model = embedder.model_id().to_string();
        let live: BTreeSet<String> = index
            .catalog
            .nodes
            .iter()
            .map(|n| n.id.to_string())
            .collect();
        self.snapshot.digests.retain(|k, _| live.contains(k));
        let by_id: BTreeMap<String, &CatalogNode> = index
            .catalog
            .nodes
            .iter()
            .map(|n| (n.id.to_string(), n))
            .collect();
        let mut memo: BTreeMap<String, (String, Vec<f32>)> = BTreeMap::new();
        let mut visiting: BTreeSet<String> = BTreeSet::new();
        let mut pending: Vec<(String, DigestEntry)> = Vec::new();
        let mut ids: Vec<String> = live.iter().cloned().collect();
        ids.sort();
        for id in &ids {
            let node = by_id[id].id;
            let (key, sum) = subtree_digest(
                node,
                &index.graph,
                &by_id,
                embedder,
                &self.snapshot.digests,
                &model,
                &mut memo,
                &mut visiting,
            );
            let stale = match self.snapshot.digests.get(id) {
                None => true,
                Some(d) => d.model != model || d.content_key != key,
            };
            if stale {
                pending.push((
                    id.clone(),
                    DigestEntry {
                        content_key: key,
                        model: model.clone(),
                        vec: sum,
                    },
                ));
            }
        }
        let changed = pending.len();
        for (id, entry) in pending {
            self.snapshot.digests.insert(id, entry);
        }
        if changed > 0 {
            self.snapshot.generation += 1;
            self.publish()?;
        }
        Ok(changed)
    }

    /// Route a goal query from `start` following `opts.kinds` edges.
    ///
    /// Per hop, for each child c of node A:
    /// `score = prior × (1 + disc) × multiplier`, where
    /// `disc = sim(q, digest_c) − mean_siblings(sim)` (discriminative
    /// relevance — near a root, absolute sims are all similar; the
    /// *contrast* between siblings is the routing signal), `prior` is the
    /// edge's squashed trust mass (seed prior when unseen), and
    /// `multiplier` comes from sidecar expectation rules. The search is a
    /// per-depth beam (never compares paths of different depths directly);
    /// the winner is picked by geometric-mean hop score. If every child is
    /// below `no_match_eps` similarity the branch stops as *unmatched*
    /// instead of wandering on priors.
    pub fn route(
        &self,
        graph: &Graph,
        start: NodeId,
        query: &str,
        embedder: &dyn Embedder,
        opts: &RouteOptions,
    ) -> RouteResult {
        let qvec = embedder.embed(query);
        let qtokens: BTreeSet<String> = tokenize(query).into_iter().collect();
        let empty_result = RouteResult {
            start: start.to_urn(),
            query: query.to_string(),
            generation: self.snapshot.generation,
            model: embedder.model_id().to_string(),
            path: vec![start.to_urn()],
            hops: Vec::new(),
            path_score: 0.0,
            complete: false,
            saturating: false,
            uncertain: false,
            unmatched: true,
        };
        if qvec.iter().all(|x| *x == 0.0) {
            return empty_result;
        }
        let beam = opts.beam.max(1);
        let mut frontier = vec![BeamItem {
            node: start,
            hops: Vec::new(),
            log_sum: 0.0,
            missing_digest: false,
        }];
        let mut terminals: Vec<(BeamItem, bool)> = Vec::new();
        for _ in 0..opts.depth {
            let mut next: Vec<BeamItem> = Vec::new();
            for item in frontier {
                let children = children_of(graph, item.node, &opts.kinds);
                if children.is_empty() {
                    terminals.push((item, true));
                    continue;
                }
                let mut sims: Vec<(NodeId, f32)> = Vec::with_capacity(children.len());
                let mut missing = false;
                for c in &children {
                    match self.snapshot.digests.get(&c.to_string()) {
                        Some(d) => sims.push((*c, cosine(&qvec, &d.vec))),
                        None => {
                            missing = true;
                            sims.push((*c, 0.0));
                        }
                    }
                }
                let mean = sims.iter().map(|s| s.1).sum::<f32>() / sims.len() as f32;
                let max_sim = sims.iter().map(|s| s.1).fold(f32::MIN, f32::max);
                if max_sim < opts.no_match_eps {
                    terminals.push((
                        BeamItem {
                            missing_digest: item.missing_digest || missing,
                            ..item
                        },
                        false,
                    ));
                    continue;
                }
                let mut scored: Vec<(NodeId, HopScore)> = Vec::with_capacity(sims.len());
                for (child, sim) in &sims {
                    let disc = sim - mean;
                    let (prior, bonus) = self.prior_bonus(item.node, *child);
                    let mult = self.multiplier(item.node, *child, &qtokens);
                    let rel = exp_lut(f64::from(opts.rel_sharpness) * disc as f64);
                    let score = prior * rel * mult * (1.0 + bonus);
                    scored.push((
                        *child,
                        HopScore {
                            from: item.node.to_urn(),
                            to: child.to_urn(),
                            prior,
                            sim: *sim,
                            disc,
                            multiplier: mult,
                            score,
                            samples: self.samples(item.node, *child),
                            margin: 0.0,
                            uncertain: false,
                        },
                    ));
                }
                // Deterministic: score desc, then child URN asc.
                scored.sort_by(|a, b| {
                    b.1.score
                        .partial_cmp(&a.1.score)
                        .unwrap_or(Ordering::Equal)
                        .then_with(|| a.0.to_urn().cmp(&b.0.to_urn()))
                });
                // Pairwise tournament margin against the runner-up: the
                // winner's weighted share of the top-two pair. Close pair
                // ⇒ uncertain hop (honest best guess, flagged as such).
                let s1 = scored.first().map(|(_, h)| h.score).unwrap_or(0.0);
                let s2 = scored.get(1).map(|(_, h)| h.score).unwrap_or(0.0);
                for (child, mut hop) in scored.into_iter().take(beam) {
                    hop.margin = hop.score / (s1 + s2).max(1e-12);
                    hop.uncertain = hop.margin < opts.uncertainty_margin;
                    let mut hops = item.hops.clone();
                    let step = hop.score.max(1e-9).ln();
                    hops.push(hop);
                    next.push(BeamItem {
                        node: child,
                        hops,
                        log_sum: item.log_sum + step,
                        missing_digest: item.missing_digest || missing,
                    });
                }
            }
            frontier = next;
            if frontier.is_empty() {
                break;
            }
        }
        for item in frontier {
            terminals.push((item, true));
        }
        // Selection: natural terminals first; then geometric-mean score
        // desc, longer path, lexicographic path URNs asc (deterministic).
        let mut naturals: Vec<BeamItem> = Vec::new();
        let mut stopped: Vec<BeamItem> = Vec::new();
        for (item, natural) in terminals {
            if natural {
                naturals.push(item);
            } else {
                stopped.push(item);
            }
        }
        let unmatched = naturals.is_empty();
        let pool = if unmatched { stopped } else { naturals };
        let winner = pool.into_iter().max_by(|a, b| {
            geomean(a)
                .partial_cmp(&geomean(b))
                .unwrap_or(Ordering::Equal)
                .then_with(|| a.hops.len().cmp(&b.hops.len()))
                .then_with(|| path_key(b).cmp(&path_key(a)))
        });
        let Some(w) = winner else {
            return empty_result;
        };
        let mut path = vec![start.to_urn()];
        for h in &w.hops {
            path.push(h.to.clone());
        }
        RouteResult {
            start: start.to_urn(),
            query: query.to_string(),
            generation: self.snapshot.generation,
            model: embedder.model_id().to_string(),
            path,
            path_score: geomean(&w),
            complete: !w.missing_digest && !unmatched,
            saturating: w.hops.iter().any(|h| h.samples < SATURATION_SAMPLES),
            uncertain: w.hops.iter().any(|h| h.uncertain),
            unmatched,
            hops: w.hops,
        }
    }

    /// Append one event to the log. Returns its assigned seq.
    /// Single-writer assumption (stage 1): seq from the in-memory
    /// counter (recomputed once at open) — recording never re-reads
    /// the log, so appends stay O(1) at any log size.
    pub fn record_event(&mut self, draft: RouteEventDraft) -> Result<u64> {
        std::fs::create_dir_all(&self.dir)?;
        let path = self.dir.join(EVENTS_FILE);
        let seq = self.next_seq;
        self.next_seq += 1;
        let ev = RouteEvent {
            seq,
            ts_ms: now_ms(),
            query: draft.query,
            hops: draft
                .hops
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
            eval: draft.eval.clamp(-1.0, 1.0),
            source: draft.source,
        };
        let line = serde_json::to_string(&ev)
            .map_err(|e| Error::InvalidBody(format!("event serializes: {e}")))?;
        use std::io::Write as _;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        writeln!(f, "{line}")?;
        Ok(seq)
    }

    /// Move just-applied events from the hot log into the append-only
    /// archive (audit trail for provenance/replay), then truncate the
    /// hot log to events past the watermark. Idempotent: a crash
    /// between publish and compaction re-applies nothing (watermark
    /// filter) and compacts on the next apply.
    fn compact_log(&self, applied_events: &[RouteEvent]) -> Result<()> {
        use std::io::Write as _;
        let archive_path = self.dir.join(EVENTS_ARCHIVE_FILE);
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&archive_path)?;
        for ev in applied_events {
            let line = serde_json::to_string(ev)
                .map_err(|e| Error::InvalidBody(format!("event serializes: {e}")))?;
            writeln!(f, "{line}")?;
        }
        f.flush()?;
        drop(f);
        let hot_path = self.dir.join(EVENTS_FILE);
        let (remaining, _) = read_events(&self.dir);
        let watermark = self.snapshot.applied_events;
        let mut buf = String::new();
        for ev in remaining.iter().filter(|e| e.seq > watermark) {
            buf.push_str(
                &serde_json::to_string(ev)
                    .map_err(|e| Error::InvalidBody(format!("event serializes: {e}")))?,
            );
            buf.push('\n');
        }
        std::fs::write(&hot_path, buf)?;
        Ok(())
    }

    /// Cold path: drain unapplied events in seq order, pour additive trust
    /// mass (tier-scaled) with forgetting toward the seed, publish a new
    /// generation (previous generation retained). No-op (no publish) when
    /// nothing is pending.
    pub fn apply_pending(&mut self) -> Result<ApplyReport> {
        let (events, skipped) = read_events(&self.dir);
        let watermark = self.snapshot.applied_events;
        let pending: Vec<RouteEvent> = events.into_iter().filter(|e| e.seq > watermark).collect();
        // Traffic regulator (cold path): damp per-hop bursts — a hop
        // with more than `burst_cap` events in this batch pours only
        // cap + sqrt(excess) effective events (sublinear in the burst).
        let learn = self.snapshot.learn;
        let mut damp: BTreeMap<(String, String), f64> = BTreeMap::new();
        let mut hop_counts: BTreeMap<(String, String), usize> = BTreeMap::new();
        if learn.regulator {
            for ev in &pending {
                for (from, to) in &ev.hops {
                    *hop_counts.entry((from.clone(), to.clone())).or_insert(0) += 1;
                }
            }
            for (hop, count) in &hop_counts {
                let cap = usize::try_from(learn.burst_cap)
                    .unwrap_or(usize::MAX)
                    .max(1);
                if *count > cap {
                    let eff = cap as f64 + ((*count - cap) as f64).sqrt();
                    damp.insert(hop.clone(), eff / *count as f64);
                }
            }
        }
        let mut applied = 0usize;
        for ev in &pending {
            for (from, to) in &ev.hops {
                let scale = damp
                    .get(&(from.clone(), to.clone()))
                    .copied()
                    .unwrap_or(1.0);
                self.apply_hop(from, to, ev.eval, ev.source, scale);
            }
            self.snapshot.applied_events = self.snapshot.applied_events.max(ev.seq);
            applied += 1;
        }
        // Hot-branch shed: a branch taking more than `hot_share` of its
        // row's batch events (and at least 5) sheds `hot_shed` of its
        // excess mass above seed — routing pressure redirects to cold
        // siblings. Asymmetric by design: distrusted branches (m below
        // seed) are never rehabilitated by the regulator.
        if learn.regulator && applied > 0 {
            let mut row_totals: BTreeMap<&str, usize> = BTreeMap::new();
            for ((from, _), count) in &hop_counts {
                *row_totals.entry(from.as_str()).or_insert(0) += *count;
            }
            for ((from, to), count) in &hop_counts {
                let total = row_totals[from.as_str()];
                let share = *count as f64 / total.max(1) as f64;
                if share > learn.hot_share
                    && *count >= 5
                    && let Some(row) = self.snapshot.weights.get_mut(from.as_str())
                    && let Some(e) = row.get_mut(to.as_str())
                    && e.m > learn.seed_mass
                {
                    e.m += (learn.seed_mass - e.m) * learn.hot_shed;
                    if e.m < 0.0 {
                        e.m = 0.0;
                    }
                    e.p = squash(e.m);
                }
            }
        }
        if applied > 0 {
            self.snapshot.generation += 1;
            self.publish()?;
            self.compact_log(&pending)?;
        }
        Ok(ApplyReport {
            applied,
            skipped,
            generation: self.snapshot.generation,
            applied_events: self.snapshot.applied_events,
        })
    }

    fn apply_hop(&mut self, from: &str, to: &str, eval: f64, source: EvalSource, pour_scale: f64) {
        let learn = self.snapshot.learn;
        let seed_prior = self.seed_prior;
        let seed_bonus = self.seed_bonus;
        let pour = learn.delta * source.alpha_scale() * eval.clamp(-1.0, 1.0) * pour_scale;
        let row = self.snapshot.weights.entry(from.to_string()).or_default();
        // Forgetting toward the seed mass on this row, then pour. Masses
        // are independent per edge — no renormalization, no zero-sum:
        // sibling success never suppresses a rare sibling, and deep
        // distrust (mass → 0) stays expressible.
        for e in row.values_mut() {
            e.m = learn.seed_mass + (e.m - learn.seed_mass) * (1.0 - learn.forgetting);
            e.p = squash(e.m);
        }
        let e = row.entry(to.to_string()).or_insert(EdgeWeight {
            m: learn.seed_mass,
            p: seed_prior,
            bonus: seed_bonus,
        });
        e.m = (e.m + pour).max(0.0);
        e.p = squash(e.m);
        let key = format!("{from}->{to}");
        *self.snapshot.samples.entry(key).or_insert(0) += 1;
        // Materialize exploration bonuses for this row (cold path): hot
        // routing only reads them — O(fan-out) loads, no transcendentals.
        let mut bonuses: BTreeMap<String, f32> = BTreeMap::new();
        if let Some(r) = self.snapshot.weights.get(from) {
            for to_id in r.keys() {
                let skey = format!("{from}->{to_id}");
                let n = self.snapshot.samples.get(&skey).copied().unwrap_or(0);
                bonuses.insert(to_id.clone(), (learn.explore / (1.0 + n as f64)) as f32);
            }
        }
        if let Some(r) = self.snapshot.weights.get_mut(from) {
            for (to_id, e) in r.iter_mut() {
                if let Some(b) = bonuses.get(to_id) {
                    e.bonus = *b;
                }
            }
        }
    }

    fn prior_bonus(&self, from: NodeId, to: NodeId) -> (f64, f64) {
        if let Some(row) = self.snapshot.weights.get(&from.to_string())
            && let Some(e) = row.get(&to.to_string())
        {
            return (e.p as f64, e.bonus as f64);
        }
        (self.seed_prior as f64, self.seed_bonus as f64)
    }

    fn samples(&self, from: NodeId, to: NodeId) -> u64 {
        self.snapshot
            .samples
            .get(&format!("{}->{}", from, to))
            .copied()
            .unwrap_or(0)
    }

    fn multiplier(&self, from: NodeId, to: NodeId, qtokens: &BTreeSet<String>) -> f64 {
        let fu = from.to_urn();
        let tu = to.to_urn();
        let mut m = 1.0f64;
        for r in &self.expectations {
            if r.node == fu
                && r.child == tu
                && r.factor > 0.0
                && qtokens.contains(&r.term.to_lowercase())
            {
                m *= r.factor;
            }
        }
        m
    }

    /// Rotate current snapshot to `weights.prev.json`, then write the new
    /// one atomically (temp file + rename, like `hsht-index`).
    fn publish(&self) -> Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let cur = self.dir.join(WEIGHTS_FILE);
        if cur.exists() {
            // Best-effort retention: failure here must not block publishing.
            let _ = std::fs::copy(&cur, self.dir.join(WEIGHTS_PREV_FILE));
        }
        let bytes = serde_json::to_string_pretty(&self.snapshot)
            .map_err(|e| Error::InvalidBody(format!("snapshot serializes: {e}")))?;
        write_atomic(&cur, bytes.as_bytes())
    }
}

// ------------------------------------------------------------- route internals

#[derive(Clone)]
struct BeamItem {
    node: NodeId,
    hops: Vec<HopScore>,
    log_sum: f64,
    missing_digest: bool,
}

fn geomean(item: &BeamItem) -> f64 {
    if item.hops.is_empty() {
        0.0
    } else {
        (item.log_sum / item.hops.len() as f64).exp()
    }
}

fn path_key(item: &BeamItem) -> String {
    item.hops
        .iter()
        .map(|h| h.to.as_str())
        .collect::<Vec<_>>()
        .join(",")
}

fn children_of(graph: &Graph, node: NodeId, kinds: &[RelationshipKind]) -> Vec<NodeId> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut out: Vec<NodeId> = Vec::new();
    for kind in kinds {
        for e in graph.get_outgoing(node, Some(*kind)) {
            if seen.insert(e.target.to_string()) {
                out.push(e.target);
            }
        }
    }
    out
}

/// Recursive subtree key: blake3("hsht-pwe-subtree.v1" ‖ own_fp ‖ child keys).
fn subtree_hash(own_fp: &str, child_keys: &[String]) -> String {
    let mut h = blake3::Hasher::new();
    h.update(b"hsht-pwe-subtree.v1");
    h.update(own_fp.as_bytes());
    for k in child_keys {
        h.update(b",");
        h.update(k.as_bytes());
    }
    h.finalize()
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn own_embed(
    node: NodeId,
    by_id: &BTreeMap<String, &CatalogNode>,
    embedder: &dyn Embedder,
) -> Vec<f32> {
    match by_id.get(&node.to_string()) {
        Some(n) => embedder.embed(&digest_text(n)),
        None => vec![0.0; embedder.dim()],
    }
}

/// (subtree_key, subtree_sum) for `node`, memoized per refresh pass.
/// Stored sums are reused when the key still matches (no re-embed of the
/// subtree); only changed chains pay embedding cost. `@sub` cycles break
/// deterministically at the cycled node's own-text contribution.
#[allow(clippy::too_many_arguments)]
fn subtree_digest(
    node: NodeId,
    graph: &Graph,
    by_id: &BTreeMap<String, &CatalogNode>,
    embedder: &dyn Embedder,
    digests: &BTreeMap<String, DigestEntry>,
    model: &str,
    memo: &mut BTreeMap<String, (String, Vec<f32>)>,
    visiting: &mut BTreeSet<String>,
) -> (String, Vec<f32>) {
    let id = node.to_string();
    if let Some(hit) = memo.get(&id) {
        return hit.clone();
    }
    let own_fp = by_id
        .get(&id)
        .map(|n| n.content_fingerprint.as_str())
        .unwrap_or("");
    if visiting.contains(&id) {
        return (subtree_hash(own_fp, &[]), own_embed(node, by_id, embedder));
    }
    visiting.insert(id.clone());
    let mut children = children_of(graph, node, &[RelationshipKind::Sub]);
    children.sort_by_key(|c| c.to_urn());
    let mut child_keys = Vec::with_capacity(children.len());
    let mut child_sums = Vec::with_capacity(children.len());
    for c in &children {
        let (ck, csum) = subtree_digest(*c, graph, by_id, embedder, digests, model, memo, visiting);
        child_keys.push(ck);
        child_sums.push(csum);
    }
    visiting.remove(&id);
    let key = subtree_hash(own_fp, &child_keys);
    let sum = match digests.get(&id) {
        Some(d) if d.model == model && d.content_key == key => d.vec.clone(),
        _ => {
            let mut s = own_embed(node, by_id, embedder);
            for cs in &child_sums {
                for (a, b) in s.iter_mut().zip(cs.iter()) {
                    *a += *b;
                }
            }
            s
        }
    };
    memo.insert(id, (key.clone(), sum.clone()));
    (key, sum)
}

fn digest_text(n: &CatalogNode) -> String {
    format!("{} {}", n.name.as_deref().unwrap_or_default(), n.type_name)
        .trim()
        .to_string()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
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

fn load_snapshot(dir: &Path) -> WeightsSnapshot {
    for name in [WEIGHTS_FILE, WEIGHTS_PREV_FILE] {
        if let Ok(bytes) = std::fs::read(dir.join(name))
            && let Ok(s) = serde_json::from_slice::<WeightsSnapshot>(&bytes)
        {
            return s;
        }
    }
    WeightsSnapshot::default()
}

fn load_expectations(dir: &Path) -> Vec<ExpectationRule> {
    let path = dir.join(EXPECTATIONS_FILE);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice::<Vec<ExpectationRule>>(&bytes).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

fn read_events(dir: &Path) -> (Vec<RouteEvent>, usize) {
    let path = dir.join(EVENTS_FILE);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return (Vec::new(), 0);
    };
    let mut out = Vec::new();
    let mut skipped = 0usize;
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<RouteEvent>(line) {
            Ok(ev) => out.push(ev),
            Err(_) => skipped += 1,
        }
    }
    out.sort_by_key(|e| e.seq);
    (out, skipped)
}

// --------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use hsht_core::Relationship;
    use hsht_graph::{Declarations, GraphBuilder};
    use hsht_index::Catalog;

    struct Tree {
        a: NodeId,
        s: NodeId,
        r: NodeId,
        p: NodeId,
        u: NodeId,
        cache: PathBuf,
        index: Index,
    }

    fn sub(target: NodeId) -> Relationship {
        Relationship::new(RelationshipKind::Sub, target)
    }

    fn make_tree(tag: &str) -> Tree {
        let a = NodeId::new_v7();
        let s = NodeId::new_v7();
        let r = NodeId::new_v7();
        let r1 = NodeId::new_v7();
        let p = NodeId::new_v7();
        let p1 = NodeId::new_v7();
        let u = NodeId::new_v7();
        let mut decls = Declarations::new();
        decls.nodes = vec![a, s, r, r1, p, p1, u];
        decls.outgoing = vec![
            (a, vec![sub(s), sub(r), sub(p), sub(u)]),
            (r, vec![sub(r1)]),
            (p, vec![sub(p1)]),
        ];
        let mut b = GraphBuilder::new();
        b.add_declarations(&decls);
        let graph = Graph::from_snapshot(b.build());
        let node = |id: NodeId, name: &str, fp: &str| CatalogNode {
            path: PathBuf::from(format!("{fp}.hsht")),
            id,
            content_fingerprint: fp.to_string(),
            type_name: "hsht.core.entity@1".to_string(),
            name: Some(name.to_string()),
            relationship_count: 0,
        };
        let catalog = Catalog {
            version: 1,
            source_root: PathBuf::from("."),
            nodes: vec![
                node(a, "assets", "fp-a"),
                node(s, "sketches handbag sketch drawing pencil", "fp-s"),
                node(r, "refs handbag moodboard reference", "fp-r"),
                node(r1, "ref palettes brown black tones", "fp-r1"),
                node(
                    p,
                    "production handbag black brown final shot polished",
                    "fp-p",
                ),
                node(p1, "production final polished handbag photo", "fp-p1"),
                node(u, "unsorted miscellaneous files", "fp-u"),
            ],
            errors: Vec::new(),
        };
        let cache =
            std::env::temp_dir().join(format!("hsht-pwe-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&cache);
        std::fs::create_dir_all(&cache).unwrap();
        let index = Index {
            catalog,
            graph,
            cache_dir: cache.clone(),
        };
        Tree {
            a,
            s,
            r,
            p,
            u,
            cache,
            index,
        }
    }

    fn open_with_digests(t: &Tree) -> PweStore {
        let emb = HashEmbedder::default();
        open_with_digests_emb(t, &emb)
    }

    fn open_with_digests_emb(t: &Tree, emb: &dyn Embedder) -> PweStore {
        let mut store = PweStore::open(&t.cache).unwrap();
        store.refresh_digests(&t.index, emb).unwrap();
        store
    }

    #[test]
    fn uniform_prior_semantic_match_wins() {
        let t = make_tree("uniform");
        let store = open_with_digests(&t);
        let emb = HashEmbedder::default();
        let opts = RouteOptions::default();
        let res = store.route(&t.index.graph, t.a, "handbag black brown", &emb, &opts);
        assert!(!res.unmatched, "route should match: {res:?}");
        assert_eq!(
            res.hops[0].to,
            t.p.to_urn(),
            "production must win hop 1: {res:?}"
        );
        // Deterministic: same generation, same result.
        let again = store.route(&t.index.graph, t.a, "handbag black brown", &emb, &opts);
        assert_eq!(res, again);
    }

    #[test]
    fn learned_prior_steers_route() {
        let t = make_tree("prior");
        let mut store = open_with_digests(&t);
        // refs historically dominant (0.97) — must beat production's better
        // raw similarity on a neutral query.
        let ew = |p: f64| EdgeWeight {
            m: p / (1.0 - p),
            p: p as f32,
            bonus: 0.0,
        };
        let mut row = BTreeMap::new();
        row.insert(t.s.to_string(), ew(0.01));
        row.insert(t.r.to_string(), ew(0.97));
        row.insert(t.p.to_string(), ew(0.01));
        row.insert(t.u.to_string(), ew(0.01));
        store.snapshot.weights.insert(t.a.to_string(), row);
        let emb = HashEmbedder::default();
        let res = store.route(
            &t.index.graph,
            t.a,
            "handbag black brown",
            &emb,
            &RouteOptions::default(),
        );
        assert_eq!(res.hops[0].to, t.r.to_urn(), "refs prior must win: {res:?}");
    }

    #[test]
    fn expectation_multiplier_fires_on_token() {
        let t = make_tree("expect");
        std::fs::create_dir_all(t.cache.join(PWE_DIR)).unwrap();
        let rules = vec![ExpectationRule {
            node: t.a.to_urn(),
            term: "prod".to_string(),
            child: t.u.to_urn(),
            factor: 20.0,
        }];
        std::fs::write(
            t.cache.join(PWE_DIR).join(EXPECTATIONS_FILE),
            serde_json::to_string(&rules).unwrap(),
        )
        .unwrap();
        let store = open_with_digests(&t);
        let emb = HashEmbedder::default();
        let opts = RouteOptions::default();
        let with = store.route(&t.index.graph, t.a, "prod handbag black brown", &emb, &opts);
        assert_eq!(
            with.hops[0].to,
            t.u.to_urn(),
            "prod token must boost unsorted: {with:?}"
        );
        let without = store.route(&t.index.graph, t.a, "handbag black brown", &emb, &opts);
        assert_ne!(
            without.hops[0].to,
            t.u.to_urn(),
            "no prod token — rule must not fire: {without:?}"
        );
    }

    #[test]
    fn no_match_stops_instead_of_wandering() {
        let t = make_tree("nomatch");
        // Construct an out-of-corpus query by disjointness: pick tokens whose
        // single-token embeddings share no bucket with any digest (hashing
        // is deterministic; hand-picked words can silently collide).
        let emb = HashEmbedder::new(4096);
        let store = open_with_digests_emb(&t, &emb);
        let doc_buckets: std::collections::BTreeSet<usize> = store
            .snapshot()
            .digests
            .values()
            .flat_map(|d| {
                d.vec
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| **v != 0.0)
                    .map(|(i, _)| i)
            })
            .collect();
        let query: Vec<String> = [
            "quantum",
            "zebra",
            "xylophone",
            "quasar",
            "velvet",
            "harbor",
            "obsidian",
            "marble",
            "cascade",
            "fjord",
            "tundra",
            "zephyr",
        ]
        .into_iter()
        .filter(|tok| {
            let v = emb.embed(tok);
            v.iter()
                .enumerate()
                .all(|(i, x)| *x == 0.0 || !doc_buckets.contains(&i))
        })
        .take(3)
        .map(|s| s.to_string())
        .collect();
        assert_eq!(query.len(), 3, "need 3 disjoint candidate tokens");
        let qstr = query.join(" ");
        let opts = RouteOptions::default();
        let res = store.route(&t.index.graph, t.a, &qstr, &emb, &opts);
        assert!(res.unmatched, "out-of-corpus query must not match: {res:?}");
        assert!(res.hops.is_empty(), "no hop may be taken: {res:?}");
        assert_eq!(res.path, vec![t.a.to_urn()]);
    }

    fn seed_uniform_row(store: &mut PweStore, t: &Tree) {
        // Seed mass 1.0 on every edge (prior 0.5) — the neutral start.
        let mut row = BTreeMap::new();
        for c in [t.s, t.r, t.p, t.u] {
            row.insert(
                c.to_string(),
                EdgeWeight {
                    m: 1.0,
                    p: 0.5,
                    bonus: 0.5,
                },
            );
        }
        store.snapshot.weights.insert(t.a.to_string(), row);
    }

    fn prior_p(store: &PweStore, t: &Tree) -> f64 {
        store
            .snapshot()
            .weights
            .get(&t.a.to_string())
            .and_then(|row| row.get(&t.r.to_string()))
            .map(|e| e.p as f64)
            .unwrap_or(0.0)
    }

    #[test]
    fn log_compaction_archives_applied_and_seq_stays_monotonic() {
        let t = make_tree("logcompact");
        let mut store = PweStore::open(&t.cache).unwrap();
        seed_uniform_row(&mut store, &t);
        for i in 0..3 {
            let seq = store
                .record_event(RouteEventDraft {
                    query: format!("q{i}"),
                    hops: vec![(t.a, t.r)],
                    source: EvalSource::User,
                    eval: 1.0,
                })
                .unwrap();
            assert_eq!(seq, i + 1);
        }
        store.apply_pending().unwrap();
        let pwe = t.cache.join(PWE_DIR);
        let hot = std::fs::read_to_string(pwe.join(EVENTS_FILE)).unwrap_or_default();
        assert_eq!(hot.lines().count(), 0, "hot log truncated after apply");
        let archive = std::fs::read_to_string(pwe.join(EVENTS_ARCHIVE_FILE)).unwrap_or_default();
        assert_eq!(archive.lines().count(), 3, "applied events archived");
        let seq = store
            .record_event(RouteEventDraft {
                query: "q3".to_string(),
                hops: vec![(t.a, t.r)],
                source: EvalSource::User,
                eval: 1.0,
            })
            .unwrap();
        assert_eq!(seq, 4, "seq stays monotonic across compaction");
    }

    #[test]
    fn regulator_damps_burst_and_sheds_hot_branch() {
        let t = make_tree("regulator");
        let mut store = PweStore::open(&t.cache).unwrap();
        seed_uniform_row(&mut store, &t);
        // 200 agent-tier +1 events on a->r in ONE apply batch (burst).
        for i in 0..200 {
            store
                .record_event(RouteEventDraft {
                    query: format!("spam {i}"),
                    hops: vec![(t.a, t.r)],
                    source: EvalSource::Agent,
                    eval: 1.0,
                })
                .unwrap();
        }
        store.apply_pending().unwrap();
        let p_burst = prior_p(&store, &t);
        // Unregulated damped-by-nothing equilibrium here is p~0.589
        // (m~1.43); winsorized pours + hot shed must sit well below.
        assert!(p_burst < 0.56, "burst must be damped+shed: p={p_burst}");
        assert!(p_burst > 0.5, "burst still teaches something: p={p_burst}");
    }

    #[test]
    fn tiered_learning_rates_differ() {
        let t1 = make_tree("tier-user");
        let mut user_store = PweStore::open(&t1.cache).unwrap();
        seed_uniform_row(&mut user_store, &t1);
        user_store
            .record_event(RouteEventDraft {
                query: "handbag black brown".to_string(),
                hops: vec![(t1.a, t1.r)],
                eval: 1.0,
                source: EvalSource::User,
            })
            .unwrap();
        let rep1 = user_store.apply_pending().unwrap();
        assert_eq!(rep1.applied, 1);
        assert_eq!(rep1.generation, 1);

        let t2 = make_tree("tier-agent");
        let mut agent_store = PweStore::open(&t2.cache).unwrap();
        seed_uniform_row(&mut agent_store, &t2);
        agent_store
            .record_event(RouteEventDraft {
                query: "handbag black brown".to_string(),
                hops: vec![(t2.a, t2.r)],
                eval: 1.0,
                source: EvalSource::Agent,
            })
            .unwrap();
        let rep2 = agent_store.apply_pending().unwrap();
        assert_eq!(rep2.applied, 1);

        let p_user = prior_p(&user_store, &t1);
        let p_agent = prior_p(&agent_store, &t2);
        assert!(
            p_user > p_agent,
            "user tier must move priors more: user={p_user} agent={p_agent}"
        );
        assert!(
            p_agent > 0.5,
            "agent tier still reinforces above seed: {p_agent}"
        );
        // No zero-sum coupling: untouched siblings stay exactly at seed
        // (success on one edge never suppresses its siblings).
        for (store, t) in [(&user_store, &t1), (&agent_store, &t2)] {
            let row = store.snapshot().weights.get(&t.a.to_string()).unwrap();
            for c in [&t.s, &t.p, &t.u] {
                let e = row.get(&c.to_string()).unwrap();
                assert_eq!(e.p, 0.5, "sibling must stay at seed prior");
                assert!((e.m - 1.0).abs() < 1e-9, "sibling mass at seed: {}", e.m);
            }
        }
        // Re-apply is a no-op (high-water mark).
        let rep = user_store.apply_pending().unwrap();
        assert_eq!(rep.applied, 0);
        assert_eq!(rep.generation, 1);
    }

    #[test]
    fn generation_retention_and_corrupt_fallback() {
        let t = make_tree("gen");
        let mut store = PweStore::open(&t.cache).unwrap();
        for i in 0..2 {
            store
                .record_event(RouteEventDraft {
                    query: "handbag".to_string(),
                    hops: vec![(t.a, t.r)],
                    eval: 1.0,
                    source: EvalSource::User,
                })
                .unwrap();
            let rep = store.apply_pending().unwrap();
            assert_eq!(rep.generation, i + 1);
        }
        let prev_path = t.cache.join(PWE_DIR).join(WEIGHTS_PREV_FILE);
        let prev: WeightsSnapshot =
            serde_json::from_slice(&std::fs::read(&prev_path).unwrap()).unwrap();
        assert_eq!(prev.generation, 1, "previous generation retained: {prev:?}");
        // Corrupt current snapshot — reopen must fall back to previous.
        std::fs::write(t.cache.join(PWE_DIR).join(WEIGHTS_FILE), b"not json").unwrap();
        let reopened = PweStore::open(&t.cache).unwrap();
        assert_eq!(reopened.generation(), 1);
    }

    #[test]
    fn refresh_is_idempotent() {
        let t = make_tree("refresh");
        let mut store = PweStore::open(&t.cache).unwrap();
        let emb = HashEmbedder::default();
        let n1 = store.refresh_digests(&t.index, &emb).unwrap();
        assert_eq!(n1, 7);
        let gen_before = store.generation();
        let n2 = store.refresh_digests(&t.index, &emb).unwrap();
        assert_eq!(n2, 0);
        assert_eq!(store.generation(), gen_before, "no change — no publish");
    }
}
