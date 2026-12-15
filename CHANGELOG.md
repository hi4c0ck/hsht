# Changelog

All notable changes to HSHT are recorded here. Versioning follows the
policy in `wiki/10-roadmap/deferred-and-versioning.md`: the file format
stays at 1.0 until a breaking format change; crate versions move
independently of the format version.

## [Unreleased]

### Added
- `hsht-pwe` crate (pee embedding, stage 1): subtree-aggregate content
  digests keyed by NodeId + recursive BLAKE3 subtree key, independent per-edge trust masses
  with a saturating squash (no sibling normalization; fat nodes meaningful),
  tiered cold-path events (user > outcome > agent) with forgetting toward
  the seed, generation-pinned routing with discriminative relevance, a beam
  search, and pairwise-tournament margin/uncertainty flags. Exploration
  bonuses are materialized at publish (hot path stays free of
  transcendentals and divisions); relevance sharpness uses a 1024-entry
  exp LUT. Default pour delta=0.02 (bench-calibrated grid incl. poison
  corpus; see `benchmarks/results-routing-compare-0.2.0.md`).  Traffic regulator (burst winsorize + asymmetric hot-branch shed,
  default on)  bounds spam floods at apply time; see addendum 7. Event seq is an
  in-memory counter; applied events compact into an append-only archive
  at apply (record no longer re-reads the log). Bench gained a
  GZ-style approach (kNN expansion + representative budget) and an
  optional real-embedding mode (feature `real-embed`, local ONNX
  MiniLM); see addendum 9. MCP gained `hsht_record_event` +
  `hsht_pwe_apply` — the full learning loop (route → outcome → apply)
  is now available to external agents over MCP.
  `HashEmbedder` is a deterministic lexical stub behind the
  `Embedder` trait (mechanics only; real models plug in later). Entirely a
  sidecar overlay under `.hsht-cache/pwe/` — zero changes to format 1.0.
- CLI: `hsht route <urn> "<query>"`, `hsht pwe record`, `hsht pwe apply`;
  MCP tool `hsht_route`.
- Bench: `crates/hsht-pwe/examples/pee_bench.rs` +
  `benchmarks/results-pwe-0.2.0.md` — measured mechanics (hot path fine at
  100k nodes) and the honestly recorded JSON-snapshot scale wall (349 MB at
  100k nodes; binary snapshot format deferred with the SQLite item).
  `routing_compare` gained scale/depth/poison variants
  (`--depth/--categories/--per-category/--poison`); presentation-ready
  headline numbers in `benchmarks/presentation-summary.md`.

## [0.2.0] — 2026-12-12

Hardening, synthetic suites, measured performance, and the wiki.
Format remains 1.0.

### Changed
- Core validator: UUIDv7 now enforced on relationship targets as well
  as ids and layer members.
- Layer routing fingerprint convention fixed: derived from the first
  declared layer (or 0); the CLI validator cross-checks both header
  fingerprints against the body.
- `hsht-cli`: collapsed conditionals from clippy; no behaviour change.

### Added
- `Federation::rescan()` and `Federation::resolve_content()` (CAS
  lookup across all mounts).
- Synthetic suites: 1500-document container test (atomic write,
  Stage-A prefix scan, full read, corruption detection); graph
  vs naive-model test; federation scenario tests (3-mount chain,
  missing target, remove/rescan, replica/CAS).
- `benchmarks/results-0.2.0.md` — measured numbers, including the
  honestly superlinear CSR build at 1M nodes (optimization debt).
- Wiki (26 pages): format convention, BLAKE3/fingerprint methodology,
  CRC32C, UUIDv7, integrity model, graph engine, resolver/federation,
  indexing, CLI/MCP/Rust API references, conformance, guides, roadmap.
- GitHub Actions CI (fmt, clippy -D warnings, workspace tests).
- `.gitattributes` (LF normalization, binary .hsht).

## [0.1.0] — 2026-12-11

Initial reference implementation of the HSHT format (1.0).

### Added
- Binary container: 64-byte header + 32-byte preview + KDL 2.0 body;
  UUIDv7 identity; BLAKE3 routing fingerprints (node 16B, layer 8B);
  CRC32C integrity; atomic writer with verify-by-reread.
- `hsht-kdl`: lossless KDL parsing and the Core validator (singleton
  properties, required meta.id/type, @sub/@ref/@pipe relationships).
- `hsht-graph`: directed multigraph, forward/reverse CSR snapshot,
  delta overlay, BFS traversal and shortest path.
- `hsht-resolver` / `hsht-federation`: URN/CAS/locator addressing,
  local filesystem source, independent mounts, identity-conflict
  detection (AMBIGUOUS, never first-wins).
- `hsht-index`: `.hsht-cache/` JSON catalog + graph snapshots with
  fingerprint-based reconciliation.
- `hsht-cli` (`init`/`import`/`validate`/`inspect`/`show`/`export`/
  `index`/`graph`/`resolve`/`mount`/`doctor`, `--json` everywhere) and
  `hsht-mcp` (8 navigation tools over stdio JSON-RPC).
- Normative spec pack (`spec/`, `schemas/core/`), golden fixtures
  (valid/invalid), examples with generated `.hsht` binaries.
