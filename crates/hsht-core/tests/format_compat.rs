//! Format-compatibility pinning tests.
//!
//! The header carries the **format** version (major/minor), which is
//! independent from the crate semver: crates 0.2.x implement format 1.0.
//! These tests freeze that contract so a future crate bump (0.2 -> 0.3,
//! refactoring, writer changes) cannot silently break files written by
//! older builds:
//!
//! 1. `format_version_is_pinned` — FORMAT_MAJOR/MINOR are 1.0; changing
//!    them requires a spec bump + fixture regeneration, on purpose.
//! 2. `header_layout_is_pinned` — exact byte offsets/encodings of a
//!    known document (magic, version bytes, LE lengths, CRC fields,
//!    reserved zero, preview slug offset).
//! 3. `version_acceptance_matrix` — minor revisions within major 1 are
//!    accepted (forward compatible); any other major is rejected even
//!    with a valid header CRC.
//! 4. `committed_examples_roundtrip_byte_identical` — the .hsht files
//!    committed under examples/ (written by this writer) must still
//!    parse, verify (CRC + fingerprint vs embedded meta.id), and
//!    re-serialise byte-for-byte identically. If a future writer
//!    changes any byte for the same document, this test fails loudly.

use hsht_core::{
    Error, FORMAT_MAJOR, FORMAT_MINOR, Header, HshtDocument, NodeFingerprint, NodeId, Preview,
};
use std::path::PathBuf;
use std::str::FromStr;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn sample_body() -> Vec<u8> {
    b"hsht {\n    meta {\n        id \"01900000-0000-7000-8000-000000000001\"\n        type \"hsht.core.entity@1\"\n        name \"Compat\"\n    }\n}\n".to_vec()
}

#[test]
fn format_version_is_pinned() {
    // Format 1.0 is frozen for the whole 0.x crate line. Bumping this
    // requires: spec bump (HSHT-COMPATIBILITY), fixture regeneration,
    // and a migration note — never a silent change.
    assert_eq!(FORMAT_MAJOR, 1);
    assert_eq!(FORMAT_MINOR, 0);
}

#[test]
fn header_layout_is_pinned() {
    let id = NodeId::from_str("01900000-0000-7000-8000-000000000001").unwrap();
    let body = sample_body();
    let doc = HshtDocument::new(
        body.clone(),
        Preview::default().with_slug("Compat"),
        NodeFingerprint::derive(&id).0,
        0,
    );
    let mut buf = Vec::new();
    doc.write_to(&mut buf).unwrap();

    // Magic + version bytes.
    assert_eq!(&buf[0x00..0x04], b"HSHT");
    assert_eq!(buf[0x04], 1, "major at 0x04");
    assert_eq!(buf[0x05], 0, "minor at 0x05");
    // Header size u16 LE at 0x06.
    assert_eq!(u16::from_le_bytes(buf[0x06..0x08].try_into().unwrap()), 64);
    // Flags zero at 0x08.
    assert_eq!(u32::from_le_bytes(buf[0x08..0x0C].try_into().unwrap()), 0);
    // Layer fingerprint (0 = no layers) at 0x0C.
    assert_eq!(u64::from_le_bytes(buf[0x0C..0x14].try_into().unwrap()), 0);
    // Node fingerprint at 0x14 must be derive(id).
    assert_eq!(&buf[0x14..0x24], NodeFingerprint::derive(&id).as_slice());
    // Body length u64 LE at 0x24.
    assert_eq!(
        u64::from_le_bytes(buf[0x24..0x2C].try_into().unwrap()),
        body.len() as u64
    );
    // Preview length/schema at 0x2C/0x2E.
    assert_eq!(u16::from_le_bytes(buf[0x2C..0x2E].try_into().unwrap()), 32);
    assert_eq!(u16::from_le_bytes(buf[0x2E..0x30].try_into().unwrap()), 1);
    // Body CRC at 0x30 must verify against the body.
    let header = Header::decode(&buf[..64]).unwrap();
    header.verify_body(&body).unwrap();
    // Reserved zero at 0x38.
    assert_eq!(u64::from_le_bytes(buf[0x38..0x40].try_into().unwrap()), 0);
    // Preview starts at 0x40; slug at preview+0x0E.
    assert_eq!(&buf[0x40 + 0x0E..0x40 + 0x0E + 6], b"Compat");
    // Total size = 96 + body.
    assert_eq!(buf.len(), 96 + body.len());
    // Body starts exactly at 0x60.
    assert_eq!(&buf[0x60..], body.as_slice());
}

#[test]
fn version_acceptance_matrix() {
    let id = NodeId::from_str("01900000-0000-7000-8000-000000000001").unwrap();
    let body = sample_body();
    let base = Header::new(&body, NodeFingerprint::derive(&id).0, 0);

    // Same major, any minor: accepted (forward compatible within 1.x).
    for minor in [0u8, 1, 99] {
        let mut h = base.clone();
        h.minor = minor;
        let h = h.with_header_crc();
        let decoded = Header::decode(&h.encode()).unwrap();
        assert_eq!(decoded.minor, minor);
        decoded.verify_body(&body).unwrap();
    }

    // Other majors: rejected even with a correct CRC.
    for major in [0u8, 2, 255] {
        let mut h = base.clone();
        h.major = major;
        let h = h.with_header_crc();
        assert!(
            matches!(
                Header::decode(&h.encode()),
                Err(Error::UnsupportedVersion { major: m, .. }) if m == major
            ),
            "major {major} must be rejected"
        );
    }
}

#[test]
fn committed_examples_roundtrip_byte_identical() {
    let root = repo_root();
    let golden = [
        "examples/minimal/node.hsht",
        "examples/nested/root.hsht",
        "examples/nested/child.hsht",
        "examples/nested/grandchild.hsht",
        "examples/cross-project/A/root.hsht",
        "examples/cross-project/B/target.hsht",
        "examples/cross-project/B/detail.hsht",
    ];
    for rel in golden {
        let path = root.join(rel);
        let original =
            std::fs::read(&path).unwrap_or_else(|e| panic!("golden file {rel} unreadable: {e}"));
        let doc = HshtDocument::read_file(&path)
            .unwrap_or_else(|e| panic!("golden file {rel} must still parse: {e}"));
        doc.verify().unwrap();

        // Header fingerprints must still match the identity embedded in
        // the body (extract meta.id textually — compat corpus pinning
        // must not depend on validator internals).
        let text = doc.body_text().unwrap();
        let id_part = text
            .split("id \"")
            .nth(1)
            .and_then(|s| s.split('"').next())
            .unwrap_or_else(|| panic!("golden file {rel}: no meta.id in body"));
        let id = NodeId::from_str(id_part)
            .unwrap_or_else(|e| panic!("golden file {rel}: meta.id unparseable: {e}"));
        assert_eq!(
            doc.header.node_fingerprint,
            NodeFingerprint::derive(&id).0,
            "golden file {rel}: node fingerprint drift"
        );
        assert_eq!(
            doc.header.major, FORMAT_MAJOR,
            "golden file {rel}: major drift"
        );

        // Writer determinism: re-serialising the parsed container must
        // reproduce the committed bytes exactly.
        let mut reser = Vec::new();
        doc.write_to(&mut reser).unwrap();
        assert_eq!(reser, original, "golden file {rel}: writer output drift");
    }
}
