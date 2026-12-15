# pee-embedding bench results — hsht-pwe stage 1

Measured manually (release profile), generator: `crates/hsht-pwe/examples/pee_bench.rs`
(fixed-seed LCG, asset-root shape: root → categories → items). Timings are
single-run wall-clock deltas — treat as order-of-magnitude, not P95 statistics.
The embedder is the deterministic `HashEmbedder` stub: refresh numbers measure
hashing mechanics only; with a real embedding model, inference dominates.

## Results

| Nodes | Refresh (ms) | µs/node | Route avg (ms) | apply×1000 events (ms) | weights.json |
|---:|---:|---:|---:|---:|---:|
| 111 | 2.9 | 25.8 | 0.033 | 23.0 | 384 KB |
| 10 101 | 2 447.1 | 242.3 | 1.126 | 2 877.3 | 34.9 MB |
| 101 001 | 29 682.5 | 293.9 | 6.970 | 57 826.7 | 349 MB |

Golden scenarios (in-bench assertions, process exits non-zero on failure):
S1 semantic-first-hop PASS, S2 learned-prior steer PASS.

## Reading of these numbers (honest)

- **Hot path is fine.** Route averages 0.033 ms (111 nodes) → 1.1 ms (10k) →
  7.0 ms (101k nodes, 1000 root children). Routing cost is not the problem.
- **The JSON snapshot is the wall** — predicted by the design audit
  (`wiki/10-roadmap/graphrag-zero-comparison.md` §7.2), now measured. Digest
  vectors stored as JSON float arrays cost ~3.4 KB/node → 349 MB at 100k
  nodes. Cold-path publish (serialize + atomic write + previous-generation
  copy) dominates `apply`: 57.8 s for 1000 events at 100k nodes is mostly
  re-serializing 349 MB of floats, not update math. Same class of problem as
  the deferred SQLite/packed-snapshot migration for `catalog.json`/`graph.json`.
- **Refresh at scale is publish-bound, not embed-bound.** ~294 µs/node at 100k
  includes one full snapshot publish; per-token BLAKE3 hashing is minor.
- **Known stage-1 costs, recorded not hidden:** single-writer event log
  (seq = line count; O(n) read per record → O(n²) over a long session);
  digests and weights share one snapshot file (weights are the precious
  state, digests are rebuildable — splitting them is the obvious stage-2 fix);
  exactly one previous generation retained (full retention = shared index
  roadmap item).

## Not yet measured

- Real embedding-model inference cost (stub embedder only).
- P95 route latency; cold vs warm start separation.
- Subtree-aggregate digests (stage-2 design; needs canonical CAS keys).
- Cross-mount routing (undefined by design decision, comparison §7.2).
- Retrieval-quality metrics (BenchmarkQED-style harness not built yet).

Reproduce:

```bash
cargo run --release -p hsht-pwe --example pee_bench
cargo run --release -p hsht-pwe --example pee_bench -- --json
```
