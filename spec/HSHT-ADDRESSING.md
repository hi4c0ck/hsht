# HSHT-ADDRESSING — HSHT v0.1.0

Status: normative for HSHT v0.1.0. Keywords MUST / MUST NOT / SHOULD / MAY are RFC 2119.

## 1. Address categories
| Category | Form | Role |
|---|---|---|
| Identity | `urn:hsht:<uuidv7>` | Primary address. Names a node regardless of where it lives. |
| Content | `cas:blake3:<64-hex>` | Immutable content address (BLAKE3-256 of the resource bytes). |
| Local locator | `file://...` | Where something may be found on this machine. Never identity. |
| Remote locator | `https://...` | Remote location; interpreted by a resolver, deferred in v0.1.0. |
| Package locator | `package://...` | Versioned package; deferred in v0.1.0. |

The first two are standard addresses. The rest are interpreted only by an appropriate resolver.

## 2. Identity URN
- Canonical form: `urn:hsht:` + lowercase hyphenated UUIDv7 (36 chars).
- Parsers MUST accept a bare UUID where a target is expected and normalise it to URN form internally, retaining the verbatim string (`raw_target`) where exposed. Anything else is `InvalidAddress`.
- The UUID in a URN MUST be v7 in core fields; a v4 (etc.) UUID is invalid even if syntactically a UUID.
- A file may move or be renamed; its `urn:hsht:` address does not change. A `file://` locator changing is not an identity change and MUST NOT rewrite documents.

## 3. Content address
`cas:blake3:<digest>`: digest is exactly 64 hex chars (32-byte BLAKE3-256). A document content fingerprint (HSHT-CORE §3) can be written in this form. Parsers SHOULD accept uppercase hex and normalise; writers MUST emit lowercase. Malformed length/hex is `InvalidAddress`.

## 4. Selectors (addressing a part of a node)
Only these are standardised in v0.1.0, used as the `selector` property of a relationship:
- `port:<name>` — named port of the target.
- `asset:<name>` — named asset (`assets/asset "<name>"`) of the target.
- `object:<uuid>` — fragment/object identified by UUID inside the target.

Anything else is profile-defined and opaque to core/resolver. A selector never changes the node identity it is attached to; resolving `urn:X` + selector first resolves X, then applies the selector.

## 5. Locators
`file://`, `https://`, `package://` are locators only. They MAY be stored in asset `uri` properties or resolver configuration, MUST NOT be used as `meta.id`, relationship `target`, or any core UUID field, and MUST NOT be copied into `.hsht` documents as mount paths or filesystem state (HSHT-FEDERATION §5).

## 6. Errors
Malformed URN/UUID/digest/selector → `InvalidAddress` (detail string explains). A well-formed address for a non-existent entity is not an addressing error; it is resolver `UNRESOLVED` (HSHT-RESOLVER).

## 7. Deferred beyond v0.1.0
HTTP/package resolution, selector forms beyond the three above, and any global name service.
