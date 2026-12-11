# Synthetic benchmark results — HSHT v0.1.0 codebase (+ uncommitted graph/federation work)

Measured manually (release profile), generator: `crates/hsht-graph/examples/synthetic.rs`
(`--nodes N --edges-per-node 10 --seed 42`, deterministic LCG, kinds rotating
sub/ref/pipe). Timings are wall-clock `Instant` deltas printed by the example:
generation, CSR build, 1000 identity lookups, hub outgoing/incoming single
queries, BFS traversal to depth 3. Single run per size — treat small numbers
as order-of-magnitude, not P95 statistics.

## Results

| Nodes | Edges | gen_ms | csr_build_ms | lookup ×1000 (ms) | outgoing hub (µs) | incoming hub (µs) | traverse d3 nodes | traverse (ms) |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 10 000 | 100 000 | 36.7 | 114.9 | 0.077 | 8.0 | 7.6 | 1 047 | 0.478 |
| 100 000 | 1 000 000 | 398.9 | 1 941 | 2.388 | 53.8 | 65.0 | 1 104 | 1.217 |
| 1 000 000 | 10 000 000 | 6 183.8 | 201 079 | 78.1 | 361.8 | 58 125 | 1 110 | 413.0 |

All traversals reported `complete=true`; all 1000 sampled lookups found their node.

## Reading of these numbers (honest)

- **Small/medium scale is fast.** At 10k–100k nodes: CSR build 0.1–1.9 s,
  lookups are microseconds total per thousand, depth-3 traversal ~0.5–1.2 ms.
  This comfortably covers realistic per-project document counts.
- **CSR build is superlinear.** 10× data costs ~17× (100k) then ~100× (1M):
  201 s at 1M nodes / 10M edges. Something in snapshot construction scales
  worse than O((n+m) log n) — optimisation target before claiming the
  "Large" stress profile from the plan (§4.5). Recorded as known issue;
  see wiki `04-engine/csr-snapshot.md` and `10-roadmap/deferred.md`.
- **Incoming hub query degrades at 1M** (58 ms single query vs 0.36 ms
  outgoing for a comparable hub). Reverse lookup path needs profiling at
  large scale; at ≤100k nodes it is ~65 µs and unproblematic.
- **Traversal cost at 1M is dominated by per-step index lookups**, not by
  visited-node count (~1.1k nodes took 413 ms). Same optimisation target.

## Not yet measured

- Container write/read/scan throughput over many real files (synthetic
  container test in `hsht-core/tests/synthetic_container.rs` prints timings).
- Index build/reconcile over a real tree at scale.
- RSS / on-disk cache size.
- Cold vs warm start separation; P95 latency statistics (current example
  reports single-sample timings).

Reproduce:

```bash
cargo run --release -p hsht-graph --example synthetic -- --nodes 100000 --edges-per-node 10
```
