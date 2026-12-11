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

All crates are implemented and `cargo test --workspace` is green.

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
