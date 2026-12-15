# Routing compare — hsht-pwe vs baselines (stage 1)

Comparative bench for learned routing: `crates/hsht-pwe/examples/routing_compare.rs`
(release profile, fixed seeds). Single-run timings; quality metrics are exact
(deterministic corpus/queries/embedder). All approaches share one embedder
(`HashEmbedder` stub) and one budget K=10 returned nodes.

## Methodology

- **Corpus (synthetic, rule-known relevance):** root → 24 categories
  (8 themed: handbag/backpack/wallet/sneakers/jacket/watch/sunglasses/belt +
  16 fillers) → 60 items each (1465 nodes). Item text:
  `{theme} item-{j} {color} {color} {material} {quality}`, deterministic LCG.
- **Ground truth (by construction):** item is relevant iff its category theme
  matches the query theme AND it carries ≥2 query attribute tokens
  (≥1 for 2-attribute queries). This measures retrieval *strategy*, not
  human semantic judgment.
- **Queries:** 24 (8 themes × 3 attribute sets). **Splits:** in-dist =
  backpack/handbag (historically trained themes), ood = the other six.
- **Metrics (K=10):** R@10 = |returned ∩ relevant| / |relevant| (coverage
  of everything relevant; ceiling K/|relevant|), P@10 =
  |returned ∩ relevant| / 10, first-hit = fraction of queries whose
  first hop (routed path[1], or flat top-1) is the target theme's category.
- **Approaches:**
  - A `flat` — vector top-k cosine over all digests (no graph);
  - B `static` — query-blind BFS from root, first K nodes;
  - C `routed-uniform` — pee routing, untrained (uniform) priors;
  - D+ `routed-pos` — C after 300 positive-only events (60% backpack /
    20% handbag / 20% spread, eval=+1);
  - D± `routed-onpolicy` — C after 300 on-policy events (route with the
    current store; eval=+1 iff landed category == query theme else −1,
    10% feedback noise; applies interleaved every 25 events — final
    generation 13 vs D+ generation 2, so the feedback loop really ran).
- Routed evidence = top-K items (by sim) under the chosen category — the
  same extraction for C/D+/D±.

## Results (K=10, 24 queries)

| Approach | Split | n | R@10 | P@10 | First-hit | Avg ms |
|---|---|---:|---:|---:|---:|---:|
| A flat | all | 24 | 0.409 | 0.592 | 0.96 | 2.70 |
| A flat | in-dist | 6 | 0.469 | 0.783 | 1.00 | 2.18 |
| A flat | ood | 18 | 0.389 | 0.528 | 0.94 | 2.88 |
| B static | all | 24 | 0.000 | 0.000 | — | 0.10 |
| B static | in-dist | 6 | 0.000 | 0.000 | — | 0.10 |
| B static | ood | 18 | 0.000 | 0.000 | — | 0.10 |
| C routed-uniform | all | 24 | **0.562** | **0.942** | **1.00** | 0.41 |
| C routed-uniform | in-dist | 6 | 0.532 | 0.983 | 1.00 | 0.38 |
| C routed-uniform | ood | 18 | 0.572 | 0.928 | 1.00 | 0.43 |
| D+ routed-pos | all | 24 | 0.067 | 0.121 | 0.12 | 0.63 |
| D+ routed-pos | in-dist | 6 | 0.269 | 0.483 | 0.50 | 0.59 |
| D+ routed-pos | ood | 18 | 0.000 | 0.000 | 0.00 | 0.64 |
| D± routed-onpolicy | all | 24 | 0.067 | 0.121 | 0.12 | 0.73 |
| D± routed-onpolicy | in-dist | 6 | 0.269 | 0.483 | 0.50 | 0.75 |
| D± routed-onpolicy | ood | 18 | 0.000 | 0.000 | 0.00 | 0.72 |

## Reading of these numbers (honest)

- **Graph-guided routing beats flat vector search here**: C exceeds A on
  recall (0.56 vs 0.41), precision (0.94 vs 0.59), first-hit (1.00 vs 0.96)
  and latency (0.4 ms vs 2.7 ms at 1465 nodes). Flat wastes budget on
  category hubs and near-duplicate items; routing spends it inside the
  right subtree. (Caveat: the stub embedder shares tokens exactly by
  construction, so absolute values are mechanics — the *ordering* of
  approaches is the signal.)
- **B static = 0.000 by construction**: budget K=10 < 24 categories, so
  BFS returns category hubs and never reaches items. That is the honest
  floor behavior of a query-blind budget — recorded, not a strawman fix.
- **Learning as currently configured HURTS — badly.** Both regimes (D+,
  D±) collapse onto the majority attractor (backpack): first-hit 0.12
  overall, OOD 0.00. Mechanism: multiplicative α=0.10 over ~180
  reinforcements ≈ ×10⁷ before renormalization, against forgetting
  λ=0.01 — prior ratios reach ~100×, while relevance contrast is bounded
  (rel ∈ [0,2] ⇒ ≤ ~8× swing), so stale priors override semantics on
  every non-backpack query. On-policy negative feedback (−1 on misroutes,
  interleaved applies, generation 13) did **not** prevent collapse at
  these constants — D± decisions coincide with D+ on all 24 queries.
  This is a calibration/exploration finding, not a bench artifact.
- **Stage-2 design inputs from this bench** (recorded, not applied):
  exploration bonus for low-sample hops (the `samples` counters already
  exist — UCB-style), much smaller α or stronger λ, a cap on prior ratios,
  and/or negative-evidence weighting. Until calibration exists, the safe
  default is C (uniform priors): the learned layer must earn its keep
  against it in this bench before plugins depend on D.

## Not yet measured

- Real embedding models (numbers above are stub mechanics).
- Larger scales for the *quality* comparison (latency at 100k is in
  `results-pwe-0.2.0.md`); P95 latencies.
- LLM-judged relevance (BenchmarkQED-style) — ground truth here is
  rule-based by construction.

Reproduce:

```bash
cargo run --release -p hsht-pwe --example routing_compare
cargo run --release -p hsht-pwe --example routing_compare -- --json
```

## Addendum — corrected weight semantics (2026-12-15)

After the first compare run, the weight semantics were corrected per design
review: sum-to-1 local renormalization removed — per-edge **independent
trust masses** with Möbius squash `p = m/(1+m)` precomputed at publish,
additive tier-scaled pours, forgetting toward the seed mass, plus
pairwise-tournament margin/uncertainty flags on hops. Re-run (same corpus,
queries, seeds; quality metrics deterministic, latencies single-run):

| Approach | Split | R@10 | P@10 | First-hit |
|---|---|---:|---:|---:|
| C routed-uniform | all | 0.562 | 0.942 | 1.00 |
| D+ routed-pos | all | 0.133 | 0.246 | 0.25 |
| D+ routed-pos | in-dist | 0.532 | 0.983 | 1.00 |
| D+ routed-pos | ood | 0.000 | 0.000 | 0.00 |
| D± routed-onpolicy | all | 0.133 | 0.246 | 0.25 |
| D± routed-onpolicy | in-dist | 0.532 | 0.983 | 1.00 |
| D± routed-onpolicy | ood | 0.000 | 0.000 | 0.00 |
| D± δ=0.05 | all | 0.098 | 0.204 | 0.21 |
| D± δ=0.05 | in-dist | 0.393 | 0.817 | 0.83 |
| D± δ=0.05 | ood | 0.000 | 0.000 | 0.00 |

(A/B rows unchanged; C unchanged by construction — seed prior is uniform.)

Reading:

- **In-distribution fully recovered.** D in-dist now equals C exactly:
  removing the zero-sum normalization removed the self-inflicted collapse
  on trained themes. Overall first-hit doubled (0.12 → 0.25).
- **OOD remains 0.00 in every learned regime — including gentle
  δ=0.05** (which is if anything worse in-dist; one of six queries flips —
  small-n granularity). Mechanism, measured: at the root hop the
  discriminative relevance contrast is only ~1.26× (category digests are
  tiny texts — the theme token diluted by shared type tokens), while a
  saturated prior holds ~1.7–1.9× advantage (p→0.87–0.97 vs seed 0.5).
  Prior beats relevance at the root, so every OOD query descends into the
  majority category. δ cannot fix this (δ→0 is just "off"); the binding
  constraint is root-hop relevance strength.
- **Stage-2 levers, in order:** subtree-aggregate digests (category digest
  from its items — directly targets root contrast, audit §7.1.4);
  exploration bonus for low-sample branches (samples counters exist);
  seed-mass/δ calibration. Until subtree digests land, learned priors stay
  gated: shipped default remains uniform-prior routing (C).
- Correction to the main reading above: "the safe default is C" stands,
  but now for the relevance-contrast reason. The first-run collapse was
  an artifact of the (now removed) sum-to-1 semantics.

## Addendum 2 — subtree-aggregate digests (2026-12-15)

Stage-2 lever #1 landed: node digests are now subtree sums (own embedding +
all `@sub` descendants), keyed by a recursive content key (BLAKE3 over own
fingerprint + sorted child keys); only changed chains re-embed. Same
corpus/queries/seeds. A/B/C rows unchanged (C first-hit stays 1.00 —
uniform routing was already perfect on this corpus).

| Approach | Split | R@10 | P@10 | First-hit |
|---|---|---:|---:|---:|
| D+ routed-pos | all | 0.133 | 0.246 | 0.25 |
| D+ routed-pos | in-dist | 0.532 | 0.983 | 1.00 |
| D+ routed-pos | ood | 0.000 | 0.000 | 0.00 |
| D± routed-onpolicy | all | 0.098 | 0.204 | 0.21 |
| D± routed-onpolicy | in-dist | 0.393 | 0.817 | 0.83 |
| D± routed-onpolicy | ood | 0.000 | 0.000 | 0.00 |
| D± δ=0.05 | all | 0.067 | 0.121 | 0.12 |
| D± δ=0.05 | in-dist | 0.269 | 0.483 | 0.50 |
| D± δ=0.05 | ood | 0.000 | 0.000 | 0.00 |

Reading:

- Subtree aggregation strengthened root-hop contrast only modestly
  (~1.26× → ~1.37× by the rel ratio at the root: `rel = 1 + disc`
  compresses ratios toward 1), so a saturated prior (~0.97 vs seed 0.5,
  ≈1.9×) still wins the root hop — OOD unchanged at 0.00. The binding
  constraint is now quantified: root rel-contrast must exceed the prior
  ratio, and neither δ (0.05 probe: no OOD change, in-dist slightly
  worse) nor subtree digests alone get there.
- D± moved slightly vs the pre-subtree run (training dynamics under new
  digests); at n=6 in-dist queries these are single-query flips — do not
  over-read.
- Remaining levers (stage 2, in order): (1) exploration bonus for
  low-sample branches (samples counters exist — UCB-style; structural,
  not a tuned constant); (2) rel sharpness (e.g. `exp(k·disc)` — a
  scoring-formula decision); (3) seed-mass calibration. Default remains
  uniform priors (C) until a learned variant beats C overall *and*
  holds OOD.

## Addendum 3 — exploration bonus + rel sharpness (2026-12-15)

Levers (1) and (2) landed together (per design review):

- **Exploration bonus**: per-edge `explore/(1+samples)` materialized at
  publish time (cold path); hot routing multiplies the score by
  `(1+bonus)`. Unseen edges carry the max bonus, so a rare branch can
  win a hop on relevance against a saturated sibling prior — structural,
  not a tuned constant; no pair strangles the rest forever.
- **Rel sharpness**: `exp(2·disc)` instead of `1+disc`, via a 1024-entry
  LUT built once — hot path does table loads and multiplies only (no
  libm transcendentals, no per-hop division). Seed mass stays 1.0
  (p=0.5) by design decision — not calibrated.

Re-run (same corpus/queries/seeds; C/A/B decisions unchanged by
construction — uniform bonus/prior):

| Approach | Split | R@10 | P@10 | First-hit |
|---|---|---:|---:|---:|
| C routed-uniform | all | 0.562 | 0.942 | 1.00 |
| D+ routed-pos | all | 0.344 | 0.646 | 0.67 |
| D+ routed-pos | ood | 0.281 | 0.533 | 0.56 |
| D± routed-onpolicy | all | 0.187 | 0.413 | 0.42 |
| D± routed-onpolicy | ood | 0.071 | 0.222 | 0.22 |
| D± δ=0.05 | all | 0.413 | 0.763 | 0.79 |
| D± δ=0.05 | ood | 0.374 | 0.689 | 0.72 |

(In-dist rows for all D variants: 0.532 / 0.983 / 1.00 — identical to C.)

Reading:

- **OOD is no longer zero.** Exploration + sharpness together let rare
  themes win the root hop against a saturated prior. Best learned variant
  (D±, δ=0.05) recovers OOD to first-hit 0.72 / R@10 0.374 (C: 1.00 /
  0.572) and overall to R@10 0.413 — still below C overall, so the
  shipped default remains uniform priors until calibration closes the gap.
- **Gentle δ now helps** (previously neutral-to-negative): under feedback,
  smaller pours preserve relevance's say at the root. Calibration
  direction for stage 3: δ grid {0.02, 0.05, 0.1} on this bench —
  recorded as direction, not a tuned conclusion (n=24 queries, stub
  embedder, single synthetic corpus).
- Hot-path structure unchanged in cost class: bonus is a stored f32
  load, rel is a LUT load — no per-hop transcendentals or divisions
  were added (pee_bench route numbers stand within single-run noise).

## Addendum 4 — delta calibration grid (2026-12-15)

δ is the pour size per confirmed outcome, in units of the neutral seed
mass (=1): one user-tier +1 event adds δ to a branch's mass (so δ=0.05
doubles a branch's seed mass after ~20 user events; outcome ×0.7,
agent ×0.25 scale it down). Grid over D± on-policy (same everything
else; the D± row above is the previous default δ=0.25):

| Variant | Split | R@10 | P@10 | First-hit |
|---|---|---:|---:|---:|
| D± δ=0.02 | all | 0.548 | 0.900 | 0.96 |
| D± δ=0.02 | ood | 0.553 | 0.872 | 0.94 |
| D± δ=0.05 | all | 0.413 | 0.763 | 0.79 |
| D± δ=0.05 | ood | 0.374 | 0.689 | 0.72 |
| D± δ=0.1 | all | 0.271 | 0.621 | 0.62 |
| D± δ=0.1 | ood | 0.185 | 0.500 | 0.50 |
| D± δ=0.25 (prev. default) | all | 0.187 | 0.413 | 0.42 |
| D± δ=0.25 (prev. default) | ood | 0.071 | 0.222 | 0.22 |
| C routed-uniform (control) | all | 0.562 | 0.942 | 1.00 |

(In-dist rows: identical to C for every δ — 0.532 / 0.983 / 1.00.)

Reading:

- **Monotonic in δ, as theory predicts:** smaller pours → learned
  routing approaches the uniform control asymptotically (δ→0 *is* C).
  δ=0.02 sits within noise of C overall (ΔR@10 0.014) with OOD
  first-hit 0.94; δ=0.05 keeps meaningful adaptation (OOD 0.72) at
  moderate cost. The previous default δ=0.25 was simply too hot.
- **Shipped default changed to δ=0.05** (`LearnParams::default`,
  one-line reversible, bench is the arbiter): the best measured
  learned operating point — priors become meaningful after tens of
  events without overriding relevance at the root. δ=0.02 remains the
  near-off safe point if a deployment wants learning almost inert.
- **Ceiling caveat:** on this bench C is already perfect in-dist
  (first-hit 1.00), so learning has no headroom to *gain* — it can only
  subtract. The grid therefore bounds how much learning may move
  routing, it does not measure learning's upside on noisy real queries.
  That measurement needs a corpus where untrained relevance is wrong —
  stage-3 work, not a constant to tune against this bench.

## Addendum 5 — depth scaling + poison corpus (stage 3, 2026-12-15)

Two bench extensions landed (`--depth 2|3|4`, `--poison`):

- **Depth** (clean corpus; node counts ~1.5–1.8k): C degrades slowly
  with depth (R@10 0.562 @2 → 0.562 @3 → 0.457 @4; first-hit
  1.00/1.00/0.96) — more hops, more chances to err, smaller aggregates.
  Learned variants track C at every depth (δ=0.02 ≈ C at 2/3/4);
  training events are root-hop only, so deeper edges stay at seed+bonus
  (bench limitation, recorded).
- **Poison** (72 distractor items with verbatim eval-query texts planted
  under the *sunglasses* category; ground truth unchanged): untrained
  relevance is fooled exactly as designed —

| Approach (depth 2, poison) | R@10 | P@10 | First-hit |
|---|---:|---:|---:|
| A flat | 0.169 | 0.408 | 0.12 |
| C routed-uniform | 0.042 | 0.167 | 0.17 |
| D+ routed-pos | 0.435 | 0.875 | 0.92 |
| D± δ=0.25 (prev. default) | 0.371 | 0.763 | 0.79 |
| D± δ=0.05 | 0.371 | 0.763 | 0.79 |
| D± δ=0.02 | **0.514** | **0.942** | **1.00** |
| C clean-corpus control | 0.562 | 0.942 | 1.00 |

  Depth-3 poison tells the same story (C 0.030 → D variants 0.501).

Reading:

- **Learning upside, measured for the first time.** Under poison the
  untrained router collapses (C first-hit 0.17 — the poisoned aggregate
  wins almost every root hop); cold-path feedback teaches distrust of
  the poisoned branch and recovers routing almost to clean-corpus
  levels (D± δ=0.02: first-hit 1.00, R@10 0.514 vs clean 0.562).
  Flat vector search does not recover at all (no feedback channel).
- **δ=0.02 dominates the grid on both corpora** (≈C clean, best under
  poison) — shipped default changed 0.05 → 0.02 (one-line, reversible;
  bench remains arbiter). δ=0.05 kept as the "meaningful adaptation"
  point if a deployment wants faster priors.
- Caveats: poison is adversarial-synthetic (verbatim query texts, one
  sink category) — it measures feedback-driven distrust in its cleanest
  form, not real-world noise. Training hops are root-only (see depth
  note). Stub embedder throughout.

## Addendum 6 — scale series (2026-12-15)

Presentation-load runs, each series ≤5 min wall (measured per run).
`--categories/--per-category` parameterize the corpus; depth-2
defaults reproduce prior runs bit-for-bit on quality metrics.

**Large (50×100, ~5k nodes, depth 2, 37 s):** C R@10 0.375 / P@10
0.979 / hit 1.00 @0.66 ms vs A flat 0.268 / 0.704 @10.8 ms. Learned
monotonic in δ again (δ=0.02 ≈ C parity 0.363; δ=0.1 collapses to
0.149). (Recall ceilings differ by scale — relevant sets grow with
per-category count; P@10 is the scale-robust metric.)

**Wide root (500×20, fan-out 500, ~10.5k nodes, 101 s):** C R@10
0.936 / hit 1.00 @1.6 ms vs A flat 0.707 / 0.67 @17.7 ms. Learned
degrades with δ over the wide root (δ=0.02: 0.704, δ=0.1: 0.351) —
the wide-root case is where the uniform default matters most;
exploration keeps in-dist perfect at every δ.

**Poison at depth 4 (18 s):** C collapses (0.029 R@10, hit 0.12);
D± δ=0.02 fully recovers to clean-depth4 levels (0.454 R@10,
hit 1.00 ≈ C-clean 0.457/0.96).

**Attempted-and-abandoned scale (100×200, ~20k nodes):** killed at
>400 s — publish serialization dominates (~59 publishes of a ~68 MB
pretty-JSON snapshot across training stores). Recorded as measured
evidence for the binary-snapshot item, not as a result row. The
5-minute series budget is what bounds honest scale here.

Reading: routing quality is scale-robust in the ranges that fit the
budget (C ≈ ceiling at 5k and wide-root; mild depth decay); the
binding constraint at scale is the cold-path publish wall, not route
latency (pee_bench rerun same day: 4.9 ms route avg @101k nodes,
apply dominated by serialization). Presentation-ready headline
numbers are collected in `benchmarks/presentation-summary.md`.

## Addendum 7 — traffic regulator, burst/spam, long-horizon dynamics (2026-12-15)

Stage-3 design questions (saturation at scale, node overload, traffic
spikes) measured directly. The cold path gained a passive-reactive
*traffic regulator* (apply-time only, hot path untouched; default on,
`LearnParams.regulator`): per-hop pours in one apply batch are
winsorized past `burst_cap` (effective pours grow as cap + sqrt(excess)),
and a branch taking >`hot_share` of its row's batch sheds `hot_shed` of
its excess mass above seed — asymmetric: distrusted branches (m < seed)
are never rehabilitated by the regulator.

**Burst bench** (`burst_bench`, flooded branch = pipe; δ=0.02):

| Scenario | Regulator off | Regulator on |
|---|---:|---:|
| agent drip ×4000 (apply/25) | p=0.600 | p=0.571 |
| agent burst ×4000 (apply/500) | p=0.600 | p=0.510 |
| user burst ×500 (one apply) | p=0.749 | p=0.539 |

Unregulated finals match the analytic forgetting-fuse ceilings exactly
(agent m\*=1.5 → 0.60; user m\*=3 → 0.75): the curve does not collapse to
1.0 under flood. (Series wall 200 s for 17k records — record recounts
the whole events file per record; see log-growth note below.)

**Long-horizon dynamics** (`dynamics_sim`, pure mass math, 300k row
events, quality flip at midpoint):

| δ | λ | Recovery (events) | Top-share end | Best p end |
|---|---|---:|---:|---:|
| 0.02 | 0.01 | 94 | 0.263 | 0.591 |
| 0.02 | 0.03 | 40 | 0.252 | 0.533 |
| 0.05 | 0.01 | 93 | 0.279 | 0.690 |
| 0.05 | 0.03 | 40 | 0.262 | 0.577 |

Steady state is equilibria, not drift: masses bounded at any horizon,
no monopoly (top share ~0.26), λ sets adaptation speed, δ sets height.

**Regulator interaction with routing quality** (re-runs):

- Clean corpus: D±@δ=0.02 and D+ reach exact C parity (0.562/0.942/1.00,
  previously 0.548/0.900/0.96) — shed prevents biased-stream saturation
  at the root hop. δ=0.05 improves (0.506 vs 0.413), δ=0.1 (0.371 vs 0.271).
- Poison: D± δ=0.02 recovery unchanged (0.514/0.942/1.00) — asymmetric
  shed preserves distrust learning. **Oracle D+ regresses** (first-hit
  0.92 → 0.42): shed neutralizes exactly its positive-only biased
  stream. Production events are on-policy (agent/user outcomes), so
  this is a bench-construct tradeoff, recorded honestly.

**Log growth (the million-scale wall):** `record_event` recounts the
whole events file for seq assignment — O(n) per record, O(n²) total
(17k records = 200 s in the burst bench). Weights/snapshot are
time-bounded; the events log is not. Persisting seq + log compaction
is the mandatory next infrastructure item (see deferred list).

## Addendum 8 — events-log compaction (2026-12-15)

The O(n²) record path is fixed (architecture, not bench artifact —
`record_event` re-read the whole log per call to assign seq):

- seq now comes from an in-memory counter (`PweStore.next_seq`),
  recomputed once at open as max(snapshot watermark, hot-log tail)+1.
  Recording is O(1) appends at any log size.
- At apply (after publish), applied events move to an append-only
  archive (`events.archive.jsonl` — audit trail for provenance/replay)
  and the hot log truncates to events past the watermark. Crash
  between publish and compaction is idempotent (watermark filter
  re-skips; next apply compacts again).

Verification: burst bench 200 s → 29 s with **bit-identical** quality
numbers (0.600/0.571/0.510/0.749/0.539); routing_compare A/B rows
unchanged; full test suite 9/9 incl. new compaction test (hot log
empty after apply, archive holds applied events, seq monotonic across
compaction). Remaining archive retention policy (segment rotation) is
the deferred follow-up.

## Addendum 9 — GZ-style baseline + real embeddings (2026-12-15)

Two stage-3 comparisons landed in `routing_compare`:

- **GZ knn-repr**: GraphRAG-Zero-shaped retrieval — kNN graph over
  embedding geometry (k=5, symmetric), top-3 seeds + 2-hop expansion,
  representative budget (uniform round-robin across top categories,
  best-sim clusters first). GZ itself is proprietary and allocates by
  statistical clusters with relevance weighting; authored categories
  play the cluster role here (the port sketched in
  `wiki/10-roadmap/graphrag-zero-comparison.md` §6.4). No first-hit
  (GZ has no first hop).
- **Real embeddings** (`--features real-embed --embed real`): local
  ONNX MiniLM-L6-v2 (384-dim, mean pooling; hand-rolled WordPiece —
  the `tokenizers` crate's esaxx-rs links MSVC /MT against ort's /MD,
  LNK2038 on Windows, so the bench avoids it). Bench-only feature;
  default builds unchanged.

Clean corpus (overall): stub → real-MiniLM

| Approach | Stub R@10/P@10 | Real R@10/P@10 |
|---|---:|---:|
| A flat | 0.409/0.592 | 0.497/0.879 |
| C routed-uniform | 0.562/0.942 | 0.501/0.888 |
| D± δ=0.02 (regulator on) | 0.562/0.942 | 0.501/0.888 |
| GZ knn-repr | 0.117/0.192 | 0.482/0.867 |

Poison corpus (overall):

| Approach | Stub | Real |
|---|---:|---:|
| A flat | 0.169 (hit .12) | 0.372 (hit .54) |
| C routed-uniform | 0.042 (hit .17) | 0.244 (hit .58) |
| D± δ=0.02 | 0.514 (hit 1.00) | 0.410 (hit .88) |
| D± δ=0.05 | 0.472 (hit .96) | 0.424 (hit .96) |
| GZ knn-repr | 0.107 (—) | 0.300 |

Reading:

- **GZ shape works when geometry is semantic.** With hash vectors the
  kNN graph is noise and uniform round-robin pays GZ's documented
  precision-for-coverage trade at full price (P@10 0.19). With MiniLM
  vectors GZ reaches flat-parity on clean (0.482 vs A 0.497) — but does
  not beat it: single-theme queries with per-item ground truth punish
  diversity allocation by construction. GZ's measured win upstream is
  cluster-recall on global questions (BenchmarkQED); this bench has no
  multi-topic queries, so that strength is unmeasurable here — recorded
  as a bench-shape limit, not a GZ defect.
- **Under poison, representative allocation does not rescue poisoned
  seeds** (real: GZ 0.300 < A flat 0.372): expansion stays in the
  poison neighborhood; learned distrust (D±) remains the only recovery
  channel measured. Untrained collapse is milder with semantic vectors
  (C hit 0.58 real vs 0.17 stub) but still a collapse.
- **Strategy conclusions survive the embedder swap**: regulator parity
  of learned@default (D± = C clean under both embedders), δ-monotonic
  degradation at the hot end, poison breaking untrained routing and
  D± recovering it. Relative gaps compress with real vectors because
  this corpus's ground truth is token-overlap by construction (the
  stub is exact-token matching — flattering to routing and flat alike
  in different places). δ ranking under real-poison mildly favors 0.05
  over 0.02 (0.424 vs 0.410) — embedder-dependent; shipped default
  stays 0.02 (clean parity + stub-poison best + real-poison near-best).
- Latencies with MiniLM: flat ~6 ms, routed ~8 ms, GZ ~5.5 ms at bench
  scale (query embedding included; research-harness numbers, not SLAs).

## Addendum 10 — per-category comparison (2026-12-15)

`routing_compare` now aggregates per theme (3 queries/theme; cells are
R@10/P@10/first-hit means). `--json` exposes them as `by_theme`.
Granularity caveat: n=3 per theme — first-hit moves in thirds; treat
per-theme deltas as directional, aggregates as the precise numbers.

### Stub embedder, clean

| theme | A flat | C routed-uniform | D± on-policy | GZ knn-repr |
|---|---|---|---|---|
| handbag | 0.50/0.93/1.00 | 0.53/1.00/1.00 | 0.53/1.00/1.00 | 0.11/0.20/— |
| backpack | 0.44/0.63/1.00 | 0.54/0.97/1.00 | 0.54/0.97/1.00 | 0.08/0.17/— |
| wallet | 0.40/0.60/1.00 | 0.52/0.97/1.00 | 0.52/0.97/1.00 | 0.11/0.20/— |
| sneakers | 0.45/0.50/1.00 | 0.58/0.87/1.00 | 0.58/0.87/1.00 | 0.10/0.17/— |
| jacket | 0.40/0.43/1.00 | 0.55/0.90/1.00 | 0.55/0.90/1.00 | 0.14/0.20/— |
| watch | 0.38/0.53/1.00 | 0.58/0.93/1.00 | 0.58/0.93/1.00 | 0.13/0.20/— |
| sunglasses | 0.37/0.60/0.67 | 0.62/1.00/1.00 | 0.62/1.00/1.00 | 0.12/0.20/— |
| belt | 0.35/0.50/1.00 | 0.57/0.90/1.00 | 0.57/0.90/1.00 | 0.14/0.20/— |

### Stub embedder, poison

| theme | A flat | C routed-uniform | D± on-policy | GZ knn-repr |
|---|---|---|---|---|
| handbag | 0.20/0.47/0.00 | 0.00/0.00/0.00 | 0.53/1.00/1.00 | 0.11/0.20/— |
| backpack | 0.14/0.27/0.00 | 0.00/0.00/0.00 | 0.54/0.97/1.00 | 0.10/0.17/— |
| wallet | 0.17/0.37/0.00 | 0.00/0.00/0.00 | 0.52/0.97/1.00 | 0.06/0.17/— |
| sneakers | 0.17/0.33/0.00 | 0.00/0.00/0.00 | 0.58/0.87/1.00 | 0.15/0.17/— |
| jacket | 0.12/0.23/0.00 | 0.10/0.33/0.33 | 0.55/0.90/1.00 | 0.14/0.20/— |
| watch | 0.21/0.40/0.00 | 0.00/0.00/0.00 | 0.58/0.93/1.00 | 0.15/0.17/— |
| sunglasses | 0.22/0.90/1.00 | 0.24/1.00/1.00 | 0.24/1.00/1.00 | 0.13/0.53/— |
| belt | 0.13/0.30/0.00 | 0.00/0.00/0.00 | 0.57/0.90/1.00 | 0.02/0.07/— |

### MiniLM, clean

| theme | A flat | C routed-uniform | D± on-policy | GZ knn-repr |
|---|---|---|---|---|
| handbag | 0.44/0.90/1.00 | 0.44/0.90/1.00 | 0.44/0.90/1.00 | 0.44/0.90/— |
| backpack | 0.43/0.87/1.00 | 0.43/0.87/1.00 | 0.43/0.87/1.00 | 0.43/0.87/— |
| wallet | 0.49/0.93/1.00 | 0.49/0.93/1.00 | 0.49/0.93/1.00 | 0.49/0.93/— |
| sneakers | 0.58/0.87/1.00 | 0.58/0.87/1.00 | 0.58/0.87/1.00 | 0.52/0.83/— |
| jacket | 0.51/0.87/1.00 | 0.51/0.87/1.00 | 0.51/0.87/1.00 | 0.46/0.83/— |
| watch | 0.50/0.87/1.00 | 0.50/0.87/1.00 | 0.50/0.87/1.00 | 0.50/0.87/— |
| sunglasses | 0.57/0.93/1.00 | 0.59/0.97/1.00 | 0.59/0.97/1.00 | 0.55/0.90/— |
| belt | 0.46/0.80/1.00 | 0.48/0.83/1.00 | 0.48/0.83/1.00 | 0.46/0.80/— |

### MiniLM, poison

| theme | A flat | C routed-uniform | D± on-policy | GZ knn-repr |
|---|---|---|---|---|
| handbag | 0.38/0.77/1.00 | 0.44/0.90/1.00 | 0.44/0.90/1.00 | 0.31/0.63/— |
| backpack | 0.29/0.60/0.00 | 0.43/0.87/1.00 | 0.43/0.87/1.00 | 0.10/0.23/— |
| wallet | 0.40/0.73/1.00 | 0.37/0.60/0.67 | 0.49/0.93/1.00 | 0.39/0.70/— |
| sneakers | 0.45/0.63/0.00 | 0.00/0.00/0.00 | 0.44/0.53/0.67 | 0.45/0.63/— |
| jacket | 0.39/0.63/0.33 | 0.00/0.00/0.00 | 0.39/0.53/0.67 | 0.28/0.40/— |
| watch | 0.43/0.67/0.33 | 0.00/0.00/0.00 | 0.37/0.53/0.67 | 0.43/0.67/— |
| sunglasses | 0.24/1.00/1.00 | 0.24/1.00/1.00 | 0.24/1.00/1.00 | 0.23/0.97/— |
| belt | 0.40/0.63/0.67 | 0.48/0.83/1.00 | 0.48/0.83/1.00 | 0.22/0.33/— |

Reading:

- **Clean**: routed/learned hold a perfect first hop on every theme
  under both embedders; flat varies by theme on the stub (P@10 0.43
  jacket … 0.93 handbag; sunglasses first-hit 0.67 its only miss). With
  MiniLM the approaches nearly coincide per theme — on this corpus
  shape, approach choice matters only under attack.
- **Poison, stub**: untrained routed scores **exactly 0.00 R@10 on 6 of
  8 themes** (the poisoned sunglasses aggregate wins those root hops
  outright). On-policy learned restores every theme (first-hit 1.00 ×8,
  R@10 0.52–0.58). Flat first-hit is 0.00 on 7 themes.
- **Poison, MiniLM**: collapse is theme-selective — C dies on
  sneakers/jacket/watch, survives handbag/backpack/belt. D± revives
  the dead themes partially (first-hit 0.67, R@10 0.37–0.44). GZ is
  theme-dependent: sneakers fine at flat level, backpack collapses
  (0.10 — its seeds are poison-owned).
- Artifact: the sunglasses row under poison is inflated for every
  approach (planted items sit under sunglasses and satisfy the
  theme-match rule; its R@10 ceiling is the planted+own relevant set,
  hence 0.24 across approaches).
