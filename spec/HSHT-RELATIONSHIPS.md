# HSHT-RELATIONSHIPS — HSHT v0.1.0

Status: normative for HSHT v0.1.0. Keywords MUST / MUST NOT / SHOULD / MAY are RFC 2119. Reference model: `Relationship` in `crates/hsht-core` (`id, kind, target, raw_target, trigger, selector, event, order`).

## 1. Model
A relationship is a directed edge from the owning node (source = the document's `meta.id`) to a target node. The graph is a directed **multigraph**: parallel edges between the same pair are distinct edges and MUST be preserved. Deduplication by (source, target) is forbidden.

## 2. Syntax (canonical spelling)
```kdl
relationships {
    @sub  id="<RelationshipId>" target="urn:hsht:<uuid>" trigger="start" select="port:main" order=10
    @ref  id="<RelationshipId>" target="urn:hsht:<uuid>" select="port:result"
    @pipe id="<RelationshipId>" target="urn:hsht:<uuid>" event="changed"
}
```
> **Open spike (M1):** the canonical spelling above (`@sub` / `@ref` / `@pipe` as KDL node names) is normative; **parser acceptance is to be verified in M1** against the KDL 2.0 Rust/JS/Python parsers. Do not invent a different canonical form before that spike concludes; if a parser cannot accept it, the spelling — not the semantics below — is what gets amended.

## 3. Fields (all properties are singletons on the node)
| Field | Type | Req | Meaning |
|---|---|---|---|
| `id` | UUIDv7 string | MUST | This edge's own `RelationshipId`; parallel edges have different ids, so each edge is individually addressable. |
| `target` | string | MUST | `urn:hsht:<uuid>` (canonical; a bare UUID is accepted by the reference parser and normalised on read) of the target `NodeId`. The verbatim string is retained as `raw_target`. |
| kind | node name | MUST | exactly one of `@sub`, `@ref`, `@pipe` (codes 1/2/3). Any other kind is a validation error. |
| `trigger` | string | opt | `@sub`-oriented trigger label (e.g. `start`). Opaque to core. |
| `selector` | string | opt | Addressed part of the target; v0.1.0 standardised forms only: `port:<name>`, `asset:<name>`, `object:<uuid>` (HSHT-ADDRESSING). Opaque beyond that in core. |
| `event` | string | opt | `@pipe` event label (e.g. `changed`). Opaque to core. |
| `order` | integer | opt | Caller-defined ordering hint among edges; core MUST NOT treat it as identity or as a correctness sort key. |

Unknown properties on a relationship node MUST be preserved by a lossless editor and MUST NOT be rejected (HSHT-COMPATIBILITY), except duplicated singleton core properties, which are errors.

## 4. Kind semantics (v0.1.0)
- `@ref` — a reference. It MUST NOT trigger execution of anything; it only declares that the target is depended upon / pointed at.
- `@sub` — structural subordination / composition dependency in v0.1.0. It does **not** in v0.1.0 assert an execution dependency, and it does not require physical nesting of the target document inside the source file. Whether a future execution profile treats `@sub` as an execution dependency is a profile decision, not core.
- `@pipe` — a declared data/event coupling. Permitted states/signals are profile-defined; core only carries the optional `event` label and target. Core MUST NOT execute, subscribe, or deliver anything because of `@pipe`.

Self-edges and cycles are structurally permitted. Cycle avoidance is a traversal/runtime concern (visited sets), never a document-validity rule in core.

## 5. Errors
Reject the document as core-invalid: missing/duplicate/malformed `id`; missing `target`; malformed target (not a hsht URN and not a bare UUID, or non-v7 UUID); unknown kind (e.g. `@link`); duplicate singleton property. An *unresolved* target (well-formed, not found) is NOT an error — see HSHT-RESOLVER (`UNRESOLVED`).

## 6. Deferred beyond v0.1.0
Execution semantics, `@pipe` state machines/subscriptions, kind-specific required fields, and any additional kinds. New kinds require a spec revision; readers finding an unknown kind MUST reject as invalid (not silently drop the edge).
