# HSHT-CORE — HSHT v0.1.0

Status: normative for HSHT v0.1.0 (format 1.0). Keywords MUST / MUST NOT / SHOULD / MAY are RFC 2119. Reference implementation: `crates/hsht-core`. Where this spec and an implementation disagree, this spec wins for v0.1.0; file a bug, do not silently diverge.

## 1. Model
An HSHT document is one *node* in a directed multigraph. Core knows only: identity, layers, relationships, assets, extensions (Core does not know runtimes/execution — see CONTRIBUTING).

## 2. Identity
- `NodeId`, `LayerId`, `RelationshipId`: UUIDv7 (RFC 9562), 16 bytes, network byte order. Version nibble MUST be `7`, variant MUST be `8/9/a/b`. A well-formed non-v7 UUID is invalid in core fields.
- Identity is the UUID in the KDL body (`meta.id` for a node). It is immutable across file moves and renames; a locator changing never changes identity.
- IDs are never derived from position, line number, array index, or file path.

## 3. Fingerprints (routing hints, never identity)
| Fingerprint | Algorithm | Size | Context |
|---|---|---|---|
| Node route | `BLAKE3 derive_key(ctx, uuid_bytes)[..16]` | 16 B | `org.hsht.node-route.v1` |
| Layer route | first 8 bytes LE `u64` of `derive_key` output | 8 B | `org.hsht.layer-route.v1` |
| Content | `BLAKE3(body)` | 32 B / 64 hex | `org.hsht.document-content.v1` (context name reserved; content hash itself is plain BLAKE3-256 of body bytes in `hsht-core`) |
| Operation | reserved for execution profiles | — | `org.hsht.operation.v1` |

A fingerprint collision MUST NOT merge nodes and MUST NOT be treated as equality. On fingerprint match the full UUID MUST be compared. Fingerprints are stored in the container header (HSHT-CONTAINER).

## 4. Document structure (KDL body)
Exactly one root node `hsht`. Its children, in any order:

| Section | Cardinality | Content |
|---|---|---|
| `meta` | exactly 1 | `id` (below) |
| `layers` | 0..1 | `member "<LayerId>" role="..."` children |
| `relationships` | 0..1 | `@sub`/`@ref`/`@pipe` children (HSHT-RELATIONSHIPS) |
| `assets` | 0..1 | `asset "<name>" uri=.. media=.. role=.. size=..` |
| `extensions` | 0..1 | vendor namespaces, preserved semantically |

### 4.1 `meta`
- `id "<uuid>"` — exactly one occurrence, one positional string arg, MUST be valid UUIDv7. Missing, duplicated, or malformed is a validation error. This is the node's full identity.
- `type "<string>"` — exactly 1 occurrence, singleton, **required**. Conventional core value `hsht.core.entity@1`.
- `name "<string>"` — 0..1 occurrence, singleton, human-readable; never an address.
- Unknown child nodes/properties inside `meta` MUST be preserved on edit and MUST NOT be rejected solely for being unknown.

### 4.2 Singletons and duplicates
KDL itself permits duplicate properties; HSHT Core forbids reuse of a singleton: any property name that is singleton in a core node (e.g. `target`, `id`, `role` on one `member`, `uri` on one `asset`) appearing twice on the same node is a validation error. Repeated *nodes* are allowed only where the schema says so (`member`, relationship nodes, `asset`, extension children). Two `meta` sections, or two `id` nodes inside `meta`, are errors.

### 4.3 Layers
`layers/member` arg is a `LayerId` (UUIDv7 string); `role` is an optional singleton string property (e.g. `primary`, `secondary`). A node MAY be member of many layers. Membership is a grouping, not a relationship edge, and creates no `@sub` semantics by itself.

### 4.4 Assets
`assets/asset`: first arg is the asset name. Properties `uri` (string, required), `media` (string, optional), `role` (string, optional), `size` (non-negative integer, optional) are singletons. Duplicate asset names in one document are ambiguous — validators SHOULD reject them. `uri` is a locator/content address (HSHT-ADDRESSING), not identity. Embedded binaries are out of scope for v0.1.0.

### 4.5 Extensions
Unknown content under `extensions` MUST be preserved across read/edit/write round-trips by a lossless editor, and MUST NOT affect core validation. See HSHT-COMPATIBILITY for mandatory-extension handling.

## 5. Error behaviour (core validation)
Reject (document invalid): missing/duplicate `meta`; missing/duplicate/malformed/non-v7 `meta.id`; duplicate singleton property; unknown relationship kind; malformed UUID in any core UUID field; malformed target URN. Unknown extensions, unknown `meta` children, comments and formatting are never errors. A failed validation MUST NOT modify the source file.

## 6. Deferred beyond v0.1.0
Generation/workflow/data profiles, typed ports beyond `selector`, embedded assets, execution semantics of `@sub`/`@pipe` beyond HSHT-RELATIONSHIPS, and any runtime. None of these may change core identity, container layout, or this section's rules.
