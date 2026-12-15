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
