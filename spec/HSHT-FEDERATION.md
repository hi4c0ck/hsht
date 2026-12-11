# HSHT-FEDERATION — HSHT v0.1.0

Status: normative for HSHT v0.1.0. Keywords MUST / MUST NOT / SHOULD / MAY are RFC 2119.

## 1. Principle
Federation is a *virtual* graph over independent sources. Sources keep their own local indexes; no global index copies other projects' files, and **federation never merges or moves physical files**. Only the logical space of identities and relationships is joined.

## 2. Mounts and handles (conceptual API)
- `Mount { id, name, source }` — a named attachment of one source (e.g. `hsht mount add project-b D:\Projects\ProjectB`). Mounting the same source twice under different names is permitted by the API, but the two mounts are distinct sources for ambiguity purposes.
- `NodeHandle { mount_id, local_ordinal }` — a source-local reference. It is an implementation detail: it MUST never be stored in a `.hsht` document and MUST NOT leak into addresses.
- Operations: `mount`, `resolve_global(id) -> [NodeHandle]`, `traverse_global(start, options)`.

## 3. Cross-source traversal
On crossing an edge to a target in another source the federation: consults the current source's local index → determines local vs external → resolves via HSHT-RESOLVER → obtains the target `NodeHandle` → continues in that source's local index. Local snapshots/CSR are never rebuilt globally to allow a crossing.

## 4. Identity conflicts
The same `NodeId` in two sources:
- Identical content (same content fingerprint): declared replicas — resolution returns the replicas; traversal may use any, results must be identical.
- Differing content: `AMBIGUOUS` (surfaced as `IDENTITY_CONFLICT` in diagnostics). A resolver/federation MUST NOT silently choose one (e.g. first directory scanned). Picking one requires an explicit caller/operator decision.
Duplicate UUID *within* one source is likewise an ambiguity/conflict, never a silent overwrite. On a routing-fingerprint collision, full UUIDs are compared; collisions never merge nodes (HSHT-CORE §3).

## 5. What never enters a `.hsht` document
Mount paths, filesystem state, SQLite/index records, CSR arrays, cache generations, watcher events. A document carries identity and declared relationships only; the environment decides where they resolve. (The on-disk index cache, e.g. `.hsht-cache/catalog.sqlite` + `graph.snapshot`, is implementation cache — deletable and rebuildable, not part of the standard.)

## 6. Disconnect / partiality
Each source publishes its own outgoing and incoming relationships; federation builds the global reverse catalog from published indexes. Disconnecting a source makes its nodes `UNAVAILABLE` (not `UNRESOLVED`) and its contributions to reverse lookup incomplete; traversal results MUST be flagged partial. Sources without a reverse index are honestly marked incomplete for global reverse lookup. Reconnecting/restoring a source restores resolution with no document changes.

## 7. Deferred beyond v0.1.0
HTTP federation, remote reverse-index protocol, package registries, cross-machine consistency guarantees.
