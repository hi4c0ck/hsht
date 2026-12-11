# HSHT benchmarks — targets (task §4.5), NOT measured results

> Everything below is a **target / test-load definition**, not a measurement.
> No number here claims achieved performance. Measured results must be
> published separately (with hardware, build, and commit) at the M7 gate.

## Test loads
| Profile | Nodes | Relationships |
|---|---|---|
| Small | 10k | 1M |
| Medium | 100k | 10M |
| Dense | 100k | 30M |
| Large (stress) | 1M | 100M |

Additional shapes to cover: nodes with 300 / 500 / 1 000 relationships,
cyclic graphs, dense subgraphs, many parallel (repeated-target) edges,
one node with 10 000 outgoing edges.

## Preliminary P95 targets (warm index) — targets, not measured
| Operation | Target |
|---|---|
| Node ID lookup | ≤ 1 ms |
| Emit 500 outgoing edges | ≤ 1 ms |
| Emit 500 incoming edges | ≤ 1 ms |
| Traversal up to 10k visited edges | ≤ 10 ms |

Metrics to collect separately: cold start, warm start, incremental update,
traversal; plus RSS and on-disk cache size. Benchmark areas planned:
`header_scan/`, `graph_build/`, `traversal/`, `federation/` (directories
created with the benchmark harness, M3+).
