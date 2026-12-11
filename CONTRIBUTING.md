# Contributing to HSHT

## The three architectural restrictions (acceptance criteria)

1. **Core does not know about Runtime.** Core knows Node, Layer, Relationship,
   URI, Type and Asset. It does not know how to run ComfyUI, call a model, or
   execute a workflow. Execution belongs to profiles/runtimes, never to
   `hsht-core`.
2. **Navigation does not depend on the filesystem after indexing.** The
   filesystem is for discovering and refreshing sources; all hot graph
   operations run through the index. No traversal may re-read files per step.
3. **Federation does not require merging physical files.** Each source stays
   independent. Only the logical space of identities and relationships is
   joined. Mount paths, index records and cache state never enter `.hsht`
   documents.

Any change violating one of these is out of scope regardless of other merit.

## Working rules

- Spec is normative: `spec/HSHT-*.md` + `schemas/core/HSHT-CORE-SCHEMA.md`.
  If code and spec disagree, fix the code or amend the spec explicitly —
  never diverge silently. Layout/field changes need a version decision
  (spec/HSHT-COMPATIBILITY.md).
- Identity is UUIDv7 in the KDL body; fingerprints are routing hints only,
  never equality. Never deduplicate relationships by (source, target):
  parallel edges are distinct and carry their own IDs.
- Edits are lossless: preserve unknown extensions, comments and formatting.
  Do not round-trip documents through a struct-only serialisation.
- Writes are atomic (temp file → fsync → verify → replace); a failed write
  leaves the previous file intact.
- Fixtures first: behaviour changes add/adjust files under `fixtures/`
  (valid bodies must be Core-valid; invalid ones must name the violated rule
  in a leading comment).
- One shared set of types from `hsht-core`; crates do not redefine identity
  or container types locally.
- Roadmap order matters: no Graph Engine before Core round-trips, no
  Federation before local Delta/reverse/traversal are proven, no MCP logic
  of its own — MCP/CLI are consumers of core APIs, not their owners.
