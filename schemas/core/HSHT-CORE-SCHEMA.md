# HSHT Core Schema — normative description (v0.1.0)

This document normatively describes the KDL 2.0 **body** schema validated by the
reference HSHT Validator. It is a specialised AST validator, not a generic
schema engine (no universal schema engine in v0.1.0). Companion specs:
`spec/HSHT-CORE.md`, `spec/HSHT-RELATIONSHIPS.md`, `spec/HSHT-ADDRESSING.md`.

Conventions: "arg" = positional KDL argument; "prop" = KDL property (`name=value`);
types are KDL types (string / integer). Cardinalities are per parent node.
Singleton props MUST NOT repeat on one node (KDL allows duplicates; HSHT forbids).

## Root
```
hsht { ... }        // exactly one root node, named `hsht`, no args/props
```
Any other root, or a second root, is invalid. Root children (any order, each ≤1
unless noted): `meta` (exactly 1), `layers` (0..1), `relationships` (0..1),
`assets` (0..1), `extensions` (0..1). Unknown root children: preserved, ignored
by core (HSHT-COMPATIBILITY).

## meta (exactly 1)
| Child / prop | Kind | Type | Cardinality |
|---|---|---|---|
| `id` | node | arg0: string, UUIDv7 | exactly 1 node; exactly 1 arg; no props |
| `type` — required singleton string (conventional `hsht.core.entity@1`)
| `name` | node | arg0: string | 0..1 node (singleton) |
| anything else | node/prop | any KDL | preserved on edit, ignored by core |

A second `meta`, a missing `id`, two `id` nodes, or a non-UUIDv7/non-string
`id` arg is a validation error.

## layers (0..1) — children: `member` (0..n)
| Field | Kind | Type | Cardinality |
|---|---|---|---|
| (arg0 of `member`) | arg | string, UUIDv7 (`LayerId`) | exactly 1 |
| `role` | prop | string | 0..1 (singleton) |
No children under `member`. Malformed LayerId arg → error.

## relationships (0..1) — children: `@sub`/`@ref`/`@pipe` (0..n)
Node name is the kind (`@sub`=1, `@ref`=2, `@pipe`=3). No positional args, no
child nodes in v0.1.0 core representation. Properties (each 0..1, singleton):
| Prop | Type | Cardinality |
|---|---|---|
| `id` | string, UUIDv7 (`RelationshipId`) | exactly 1 |
| `target` | string, `urn:hsht:<uuidv7>` (bare UUID accepted, normalised; raw retained) | exactly 1 |
| `trigger` | string | 0..1 |
| `selector` | string (`port:<name>` / `asset:<name>` / `object:<uuid>` standardised in v0.1.0) | 0..1 |
| `event` | string | 0..1 |
| `order` | integer | 0..1 |

Unknown kind (any other `@…`/name) → error. Unknown props → preserved, ignored.
Missing `id`/`target`, duplicated singleton prop, malformed UUID/target → error.
Parallel edges (same source+target+kind) are valid and distinct by `id`.

> Spike note (M1): canonical node spelling `@sub/@ref/@pipe`; parser acceptance
> to be verified in M1. See spec/HSHT-RELATIONSHIPS.md §2.

## assets (0..1) — children: `asset` (0..n)
| Field | Kind | Type | Cardinality |
|---|---|---|---|
| (arg0 of `asset`) | arg | string (asset name) | exactly 1 |
| `uri` | prop | string (locator/content address) | exactly 1 |
| `media` | prop | string (MIME) | 0..1 |
| `role` | prop | string | 0..1 |
| `size` | prop | integer ≥ 0 | 0..1 |

Duplicate asset name within one document: ambiguous — validator SHOULD reject.
Unknown props preserved/ignored. Duplicate singleton prop → error.

## extensions (0..1)
Arbitrary vendor subtrees, e.g. `vendor.example { custom_field 123 }`. Core
validation MUST NOT reject, reinterpret, or drop unknown extension content;
lossless editors MUST preserve it. Mandatory-extension semantics: HSHT-COMPATIBILITY.

## Validator algorithm (normative behaviour)
1. Parse KDL 2.0; a parse failure is invalid (not a core-semantic error).
2. Walk the AST; do not use "last value wins" `get()` for singleton props/nodes —
   collect occurrences and reject duplicates explicitly.
3. Check cardinalities, arg counts/types, UUIDv7 shape (version nibble `7`,
   variant `8/9/a/b`) for `meta.id`, `member` arg, relationship `id`/`target`.
4. Unknown content: only `extensions` subtree and unknown nodes/props are
   pass-through; unknown relationship *kind* is an error.
5. On any error: report, do not modify the source file.

## Deferred beyond v0.1.0
Generic/universal schema engine, profile schemas under `schemas/profiles/`,
typed ports beyond `selector`, child nodes under relationship nodes.
