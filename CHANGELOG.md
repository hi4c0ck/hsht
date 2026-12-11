# Changelog

All notable changes to HSHT are recorded here. Versioning follows the
policy in `wiki/10-roadmap/deferred-and-versioning.md`: the file format
stays at 1.0 until a breaking format change; crate versions move
independently of the format version.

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
