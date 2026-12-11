# HSHT-RESOLVER — HSHT v0.1.0

Status: normative for HSHT v0.1.0. Keywords MUST / MUST NOT / SHOULD / MAY are RFC 2119.
Scope note: this spec fixes *semantics and result states*. The local-filesystem implementation is the v0.1.0 target; remote/package/plugin sources are deferred (below).

## 1. Source interface (conceptual contract)
A source provides, for its own documents: lookup by `NodeId`, read a document, outgoing relationships of a node. The reference shape is the task's `NodeSource` trait (`source_id`, `lookup`, `read_document`, `get_outgoing`); implementations may adapt it (e.g. async wrappers) but MUST preserve the result semantics in §2. All components use the shared types from `hsht-core`; no crate redefines its own identity types.

## 2. Resolution results — exactly one per query
| Result | Meaning | Parse error? |
|---|---|---|
| `RESOLVED` | Exactly one matching node found in an available source. | no |
| `UNRESOLVED` | No matching node in any available source (not yet, or gone). | no — a dangling reference is valid data |
| `AMBIGUOUS` | Same `NodeId` found in multiple sources with differing content. | no |
| `STALE` | A previously resolved node/locator no longer matches (file moved, content fingerprint changed). | no |
| `UNAVAILABLE` | Source is disconnected/erroring; absence cannot be asserted. | no |

A resolver MUST NOT invent a hit, MUST NOT pick an arbitrary file when several match, and MUST distinguish `UNAVAILABLE` from `UNRESOLVED` (over a disconnected source, "not found" is unknown, not false). Malformed input addresses are errors before resolution (HSHT-ADDRESSING) and are not any of the five states.

## 3. Source kinds in v0.1.0
| Source | v0.1.0 |
|---|---|
| Local filesystem (`.hsht` files under a root) | yes |
| External mounted folder (another project root) | yes, via Federation mounts |
| Content-addressed storage (`cas:blake3:`) | yes, as address form; storage backends implementation-defined |
| Package registry | deferred |
| Remote HTTP source | deferred |
| Plugin-provided source | API-shaped only; no plugin mechanism in v0.1.0 |

## 4. Behaviour notes
- Resolution is by identity first; a locator is only a hint for discovery. Two locators for the same URN with identical content are replicas (HSHT-FEDERATION), not ambiguity.
- A node deleted from its source: references to it become `UNRESOLVED`; index layers remove its outgoing edges — documents referencing it are never rewritten.
- Reverse lookup completeness: a source that has not finished indexing its documents MUST report results as partial (`partial=true` at the API level) rather than presenting an incomplete incoming-edge list as complete. Sources without a reverse index are incomplete for global reverse lookup, and must say so. Forward navigation may work during lazy expansion; reverse navigation is guaranteed complete only for fully indexed sources.

## 5. Deferred beyond v0.1.0
HTTP federation, package sources, caching/TTL policy, and any network protocol. Nothing in v0.1.0 requires a daemon or a network.
