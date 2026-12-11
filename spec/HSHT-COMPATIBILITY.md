# HSHT-COMPATIBILITY — HSHT v0.1.0

Status: normative for HSHT v0.1.0. Keywords MUST / MUST NOT / SHOULD / MAY are RFC 2119.

## 1. Versions
- Container format version `1.0` (header major/minor), preview schema `1`, core type convention `hsht.core.entity@1`, BLAKE3 contexts `*.v1`.
- Readers MUST reject a different major (`UnsupportedVersion`). For a higher minor, a reader may proceed only if it can ignore unknown optional features per §2.

## 2. Unknown content — the core rule
Unknown features split into *optional* (safe to skip/preserve) and *mandatory* (must understand to use safely):
- Unknown nodes/properties in the KDL body, unknown content under `extensions`, unknown `meta` children: **preserve** on lossless edit; ignoring them for core semantics is always allowed. This is the default.
- Unknown **relationship kind**: NOT an optional extension — kind changes graph semantics, so a reader MUST reject the document as core-invalid rather than drop/misread the edge (HSHT-RELATIONSHIPS §5).
- Header `flags` bits and `reserved` fields: reserved MUST be zero in 1.0; a reader seeing non-zero reserved rejects (`ReservedNonZero`). In v0.1.0 there are no mandatory flags and no execution profiles. General rule for future revisions: unknown mandatory features may prohibit *execution* but MUST NOT prohibit *reading*, and MUST NOT be silently dropped on write.

## 3. Round-trip guarantee (v0.1.0 acceptance bar)
Reading a valid document and writing it back without semantic edits MUST preserve: all relationships (incl. parallel edges), unknown extensions, comments and formatting (lossless AST editing; do not use body → struct → text serialisation as the only representation). If an edit touches a node, only that node's span changes.

## 4. Duplicate properties
KDL permits them; HSHT core singleton properties MUST NOT be duplicated (HSHT-CORE §4.2, `schemas/core/HSHT-CORE-SCHEMA.md`). This is a rule of HSHT, not of KDL — a cross-language parser may accept such a file at KDL level while HSHT validation rejects it. Fixture: `fixtures/invalid/duplicate-singleton-property.kdl`.

## 5. Cross-language conformance
KDL 2.0 is the interchange syntax; conformance is judged on the *normalised core semantic representation* (meta/layers/relationships/assets/extensions), not byte-identical formatting. The M1 spike (Rust `kdl`, JS, Python) validates this; see the spike note in HSHT-RELATIONSHIPS.

## 6. Deferred beyond v0.1.0
Minor-version feature negotiation, mandatory-extension registry, deprecation policy for kinds/selectors, and migration tooling.
