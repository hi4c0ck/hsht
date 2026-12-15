# HSHT

[![CI](https://github.com/hi4c0ck/hsht/actions/workflows/ci.yml/badge.svg)](https://github.com/hi4c0ck/hsht/actions/workflows/ci.yml)

HSHT is a document format and navigation engine for directed multigraphs of
nodes: a binary container (64-byte header + 32-byte preview) wrapping a
human-editable **KDL 2.0** body, stable **UUIDv7** identity, BLAKE3 routing
and content fingerprints, and relationships (`@sub` / `@ref` / `@pipe`) that
can cross files and whole projects without merging their files.

Status: **v0.2.0.** Format is 1.0.
See `spec/` for the seven normative documents and `wiki/` for the full
living documentation (format rationale, BLAKE3 methodology, engine,
resolver/federation, benchmarks, measured performance).

> **Crate version ≠ format version.** The `0.2.0` above is the Rust
> workspace (semver) version. The header carries the **format** version
> (major/minor bytes at `0x04`/`0x05`, currently `1.0`) — a separate
> axis. Format 1.0 is frozen for the whole 0.x crate line: compat tests
> (`crates/hsht-core/tests/format_compat.rs`) pin the exact byte layout,
> the version-acceptance matrix, and byte-identical round-trips of
> committed `.hsht` files, so a future crate bump (0.2 → 0.3) cannot
> silently change the schema.

## Binary format — the `.hsht` container, byte by byte

A `.hsht` file is a fixed **96-byte prefix** + a UTF-8 **KDL 2.0** body.
The prefix is designed so a catalog can fingerprint and preview a file
without parsing its body. All integers are **little-endian**; UUID bytes
inside fingerprints are in RFC 9562 network byte order.

```
offset 0x00                         offset 0x60 (96)
┌──────────────────────┬──────────────┬───────────────────────────────┐
│ header (64 bytes)    │ preview(32B) │ KDL 2.0 body (body_len bytes) │
└──────────────────────┴──────────────┴───────────────────────────────┘
```

### Header — 64 bytes

| Offset | Size | Field | Value / rule |
|---|---|---|---|
| `0x00` | 4 | Magic | ASCII `HSHT` |
| `0x04` | 1 | Format **major** | `1` (other → `UnsupportedVersion`) |
| `0x05` | 1 | Format **minor** | `0` in format 1.0 |
| `0x06` | 2 | Header size (u16 LE) | must be `64` |
| `0x08` | 4 | Flags (u32 LE) | `0` in 1.0; unknown bits reserved |
| `0x0C` | 8 | Layer fingerprint (u64 LE) | BLAKE3 `derive_key("org.hsht.layer-route.v1", layer_uuid)[0..8]` of the **first declared** layer, or `0` |
| `0x14` | 16 | Node fingerprint | BLAKE3 `derive_key("org.hsht.node-route.v1", node_uuid)[0..16]` |
| `0x24` | 8 | Body length (u64 LE) | exact KDL body size; >256 MiB rejected before allocation |
| `0x2C` | 2 | Preview length (u16 LE) | must be `32` |
| `0x2E` | 2 | Preview schema (u16 LE) | `1` |
| `0x30` | 4 | Body CRC32C | CRC-32C (Castagnoli) of the body |
| `0x34` | 4 | Header CRC32C | CRC-32C of all 64 header bytes with this field zeroed |
| `0x38` | 8 | Reserved | must be `0` |

Fingerprints are **routing hints, never identity**: full identity is the
UUIDv7 in the body (`meta.id`); on a fingerprint match the full UUID is
always compared. Content identity is BLAKE3-256 of the body
(`cas:blake3:<hex>`).

### Preview — 32 bytes (derived, never a source of truth)

| Offset | Size | Field |
|---|---|---|
| `0x00` | 4 | Accent RGBA |
| `0x04` | 2 | Glyph ID (u16 LE) |
| `0x06` | 1 | Animation ID |
| `0x07` | 1 | UI flags |
| `0x08` | 1 | Input count |
| `0x09` | 1 | Output count |
| `0x0A` | 2 | Asset count (u16 LE) |
| `0x0C` | 2 | Relationship count (u16 LE) |
| `0x0E` | 16 | Short slug: UTF-8, NUL-padded, truncated to 16 bytes (from `meta.name`) |
| `0x1E` | 2 | Reserved (must be `0`) |

### Real bytes: `examples/minimal/node.hsht`, first 96 bytes

```
00000000: 48 53 48 54 01 00 40 00 00 00 00 00 00 00 00 00  HSHT..@.........
00000010: 00 00 00 00 c8 4a 48 f3 0d f8 ab a7 0b 80 36 8a  .....JH.......6.
00000020: 82 33 f7 c8 cc 00 00 00 00 00 00 00 20 00 01 00  .3.......... ...
00000030: 14 b4 8e 3c 18 f6 60 d8 00 00 00 00 00 00 00 00  ...<..`.........
00000040: 00 00 00 ff 00 00 00 00 00 00 00 00 00 00 4d 69  ..............Mi
00000050: 6e 69 6d 61 6c 00 00 00 00 00 00 00 00 00 00 00  nimal...........
         │            │           │                     │         │
         │            │           │                     │         └ slug "Minimal" @0x4E (preview)
         │            │           │                     └ preview_len=32 @0x2C, schema=1 @0x2E
         │            │           └ body_len=204 @0x24; body_crc @0x30, header_crc @0x34
         │            └ flags=0 @0x08; layer_fp=0 (no layers) @0x0C
         └ "HSHT", major=1 minor=0, header_size=64 @0x06
Node fingerprint @0x14 = c8 4a 48 f3 0d f8 ab a7 0b 80 36 8a 82 33 f7 c8
```

Full normative layout: [`spec/HSHT-CONTAINER.md`](spec/HSHT-CONTAINER.md);
rationale and BLAKE3/CRC32C/UUIDv7 methodology: [`wiki/02-format/`](wiki/02-format/container.md),
[`wiki/03-methodology/`](wiki/03-methodology/blake3-and-fingerprints.md).

## Layers

| Layer | Where | What |
|---|---|---|
| Specification | `spec/HSHT-*.md`, `schemas/core/` | Identity, container, relationships, addressing, resolver, federation, compatibility |
| Core library | `crates/hsht-core` | UUIDv7 IDs, fingerprints, container read/write (atomic), preview |
| KDL / validation | `crates/hsht-kdl` | KDL 2.0 parsing, lossless editing, Core schema validator |
| Graph engine | `crates/hsht-graph` | Node catalog, CSR + reverse CSR, Delta, traversal |
| Resolver / Federation | `crates/hsht-resolver`, `crates/hsht-federation` | URN/CAS resolution, mounts, cross-source navigation |
| Index | `crates/hsht-index` | Persistent cache, incremental indexing |
| CLI | `crates/hsht-cli` | Human interface; `--json` on every command |
| MCP | `crates/hsht-mcp` | Agent interface over the same core APIs (STDIO, minimal JSON-RPC) |
| Learned routing | `crates/hsht-pwe` | Pee embedding: per-node content digests + cold-path learned weights; `hsht route` / `hsht_route` (stage 1: stub embedder, see benchmarks) |

All crates are implemented and `cargo test --workspace` is green.

## Positioning vs. graph-guided retrieval (GraphRAG Zero, MSFT Nov 2026)

Microsoft's GraphRAG Zero is the fourth generation of the GraphRAG line: a graph **derived from
embedding geometry** — no LLM at index time, no generative calls in the real-time configuration,
sub-second assembly of *representative* evidence (coverage of topical clusters, not just
top-k similarity). Shipped in Foundry IQ (Azure AI Search) and GitHub Repo Mind Light; proprietary.

Different stack layers, same philosophy (connected context beats top-k for agents):

| | GraphRAG Zero | HSHT |
|---|---|---|
| Layer | retrieval algorithm | document format + navigation engine |
| Graph | derived from embedding co-occurrence | authored in KDL (`@sub`/`@ref`/`@pipe`, typed parallel edges) |
| Identity | none (vectors, chunks) | UUIDv7 + BLAKE3 CAS, frozen 96-byte prefix |
| Query semantics | semantic, local–global | structural: URN/CAS traversal, `complete=false` until all mounts scanned |
| Models | embeddings mandatory; generation only for the answer | none — fully deterministic |
| Evidence readable/editable | no | yes (KDL body, lossless) |

**Honest gap:** GraphRAG Zero answers the question class HSHT cannot — "what themes recur across
this corpus" — and HSHT has no retrieval-quality metrics (our tests pin bytes, not usefulness).
**Honest counter-point:** what GZ Zero deliberately gives up (readable entities, stable
re-identifiable nodes, integrity, cross-project federation) is HSHT's core. The synthesis — a
GZ-style semantic layer on an authored graph (vector cache keyed by NodeId, layer-based budget
allocation, `extensions` payload, no format 1.0 change) — is sketched in the full review:
[`wiki/10-roadmap/graphrag-zero-comparison.md`](wiki/10-roadmap/graphrag-zero-comparison.md).
Stage-1 implementation shipped as `crates/hsht-pwe` (sidecar overlay, zero format changes;
measured mechanics + the honest JSON-snapshot scale wall in
[`benchmarks/results-pwe-0.2.0.md`](benchmarks/results-pwe-0.2.0.md)).

## Quickstart

```sh
cargo build --workspace      # binaries: hsht, hsht-mcp in target/debug/

hsht init node.hsht --name node --type hsht.core.entity@1   # new .hsht document
hsht import node.kdl node.hsht        # wrap a KDL body into a .hsht container
hsht validate node.hsht              # core-validate one document (or a whole dir)
hsht inspect node.hsht               # header + preview only, no body parse
hsht show node.hsht                  # validated Core view
hsht export node.hsht                # print the raw KDL body
hsht index build --root .            # build the persistent index cache
hsht index status --root .           # cache freshness / staleness
hsht graph traverse urn:hsht:<uuid> --root . --relations sub,ref,pipe --depth 4 --limit 500
hsht graph incoming urn:hsht:<uuid> --root .
hsht graph outgoing urn:hsht:<uuid> --root .
hsht resolve urn:hsht:<uuid> --root .     # via root scan + persisted mounts
hsht mount add project-b D:\Projects\ProjectB --root .
hsht mount list --root .
hsht doctor --root .                   # health: errors, identity conflicts, staleness
```

Every command accepts a global `--json` flag for machine-readable output.

MCP server (agent interface, STDIO JSON-RPC):

```sh
hsht-mcp --root <dir>
```

Working examples: `examples/minimal/`, `examples/nested/`,
`examples/cross-project/` (each `.kdl` has a generated `.hsht` sibling;
per-source READMEs explain generation).
Golden fixtures: `fixtures/valid/`, `fixtures/invalid/`.
Performance targets (not measurements): `benchmarks/README.md`.

## Deferred beyond v0.1.0

- `rmcp` SDK transport for `hsht-mcp` (replacing the minimal built-in JSON-RPC server)
- SQLite catalog + packed binary CSR snapshot index (replacing JSON snapshots)
- HTTP federation / remote sources
- async `NodeSource`
- generation profiles (`hsht.generation.image@1`, …) and any execution runtime

## Licence

MIT — see `LICENSE`. Contributing rules (incl. the three architectural
restrictions): `CONTRIBUTING.md`.
