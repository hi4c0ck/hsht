# HSHT-CONTAINER — HSHT v0.1.0

Status: normative for HSHT v0.1.0 (format 1.0). Keywords MUST / MUST NOT / SHOULD / MAY are RFC 2119. Reference implementation: `crates/hsht-core`.

## 1. Layout
A `.hsht` file is: 64-byte header + 32-byte preview + KDL 2.0 body (UTF-8). Fixed prefix = 96 bytes. Readers MUST read exactly `body_len` body bytes after the prefix and MUST reject a body CRC mismatch. Trailing bytes after the body in v0.1.0 are an error for a strict reader (see HSHT-COMPATIBILITY).

## 2. Header — 64 bytes, little-endian
| Offset | Size | Field | v0.1.0 value / rule |
|---|---|---|---|
| 0x00 | 4 | Magic | ASCII `HSHT` |
| 0x04 | 1 | Major | `1` |
| 0x05 | 1 | Minor | `0` |
| 0x06 | 2 | Header size | `64` |
| 0x08 | 4 | Flags | `0` in 1.0; unknown bits reserved (HSHT-COMPATIBILITY) |
| 0x0C | 8 | Layer routing fingerprint | u64 LE, HSHT-CORE §3 |
| 0x14 | 16 | Node routing fingerprint | bytes, HSHT-CORE §3 |
| 0x24 | 8 | Body length | u64 LE |
| 0x2C | 2 | Preview length | `32` |
| 0x2E | 2 | Preview schema | `1` |
| 0x30 | 4 | Body CRC32C | CRC-32C (Castagnoli) of body, u32 LE |
| 0x34 | 4 | Header CRC32C | CRC-32C of all 64 header bytes with this field zeroed |
| 0x38 | 8 | Reserved | MUST be `0` |

## 3. Preview — 32 bytes
| Offset | Size | Field |
|---|---|---|
| 0x00 | 4 | Accent RGBA |
| 0x04 | 2 | Glyph ID (u16 LE) |
| 0x06 | 1 | Animation ID |
| 0x07 | 1 | UI flags |
| 0x08 | 1 | Input count |
| 0x09 | 1 | Output count |
| 0x0A | 2 | Asset count (u16 LE) |
| 0x0C | 2 | Relationship count (u16 LE) |
| 0x0E | 16 | Short slug: UTF-8, NUL-padded, truncated to 16 bytes |
| 0x1E | 2 | Reserved, MUST be `0` |

Preview is derived from the document and is never a source of truth. A writer that changes the document MUST regenerate affected preview fields (counts, slug) in the same write.

## 4. Body
UTF-8 KDL 2.0 document per `schemas/core/HSHT-CORE-SCHEMA.md`. Maximum accepted body size in the reference reader: 256 MiB (`MAX_BODY_SIZE`); a larger `body_len` MUST be rejected before allocation (`BodyTooLarge`).

## 5. Checks and error behaviour (reference `hsht-core` errors)
A reader MUST NOT return a document that fails any check:
1. Short read of header/preview/body → `Truncated`.
2. Magic ≠ `HSHT` → `InvalidMagic`.
3. Major ≠ `1` → `UnsupportedVersion{major,minor}`.
4. Header size ≠ 64 → `HeaderSizeMismatch`; preview length ≠ 32 → `PreviewSizeMismatch`.
5. Reserved (header or preview) ≠ 0 → `ReservedNonZero`.
6. Header CRC mismatch → `CrcMismatch{what:"header"}`; body CRC mismatch or body length mismatch → `CrcMismatch{what:"body"}` / `Truncated{what:"body"}`.
7. Body not UTF-8 / not valid KDL / core-invalid → `InvalidBody` (core rules: HSHT-CORE).

A prefix-only read (header+preview, Stage A catalog scan, `read_prefix_from`) applies checks 1–6 for the prefix and does not read the body.

## 6. Atomic write
Writers MUST: write to a sibling temp file, flush + fsync, re-read and verify the temp file (incl. body CRC), then replace the destination (on Windows remove-then-rename if platform rename cannot overwrite). A failed write MUST leave the previous destination intact. Publishing a change event to an indexer is the caller's/index layer's job, not the container's.

## 7. Deferred beyond v0.1.0
Compression, encryption, appended sections, preview schema ≠ 1, flags semantics, body_len > 256 MiB. Any such change requires a version bump per HSHT-COMPATIBILITY.
