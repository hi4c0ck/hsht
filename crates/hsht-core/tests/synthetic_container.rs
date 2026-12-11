//! Synthetic container suite: the .hsht file convention at scale.
//!
//! Generates 1500 deterministic documents, writes them atomically,
//! then proves: Stage-A prefix scan (header+preview only, fingerprints
//! match derived identity), full read + CRC verification, and
//! corruption detection in both header and body.

use hsht_core::{Error, Header, HshtDocument, NodeFingerprint, NodeId, Preview};
use std::io::Read;
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Instant;

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 11
    }
}

/// Deterministic UUIDv7-shaped id from a counter (version nibble 7, variant 8).
fn v7(counter: u64) -> NodeId {
    let s = format!(
        "019{:05x}-{:04x}-7000-8000-{:012x}",
        (counter >> 32) & 0xFFFFF,
        (counter >> 12) & 0xFFFF,
        counter & 0xFFFF_FFFF_FFFF
    );
    NodeId::from_str(&s).unwrap_or_else(|_| panic!("bad generated uuid {s}"))
}

fn body_for(id: NodeId, name: &str, rels: &[String]) -> Vec<u8> {
    let mut s = format!(
        "hsht {{\n    meta {{\n        id \"{id}\"\n        type \"hsht.core.entity@1\"\n        name \"{name}\"\n    }}\n"
    );
    if !rels.is_empty() {
        s.push_str("    relationships {\n");
        for (i, target) in rels.iter().enumerate() {
            s.push_str(&format!(
                "        @ref id=\"{}\" target=\"urn:hsht:{target}\"\n",
                v7(9_000_000 + i as u64 * 7919 + target.len() as u64)
            ));
        }
        s.push_str("    }\n");
    }
    s.push_str("}\n");
    s.into_bytes()
}

#[test]
fn synthetic_container_1500_docs() {
    const N: u64 = 1500;
    let dir: PathBuf =
        std::env::temp_dir().join(format!("hsht-synth-container-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let mut rng = Lcg(42);
    let mut ids: Vec<NodeId> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut paths: Vec<PathBuf> = Vec::new();

    let t_write = Instant::now();
    for i in 0..N {
        let id = v7(0x1000 + i * 104_729);
        let name = format!("node-{i}");
        let rel_count = (rng.next() % 5) as usize;
        let rels: Vec<String> = (0..rel_count)
            .map(|k| v7(0x2000 + (i * 31 + k as u64 * 977)).to_string())
            .collect();
        let body = body_for(id, &name, &rels);
        let mut preview = Preview::default().with_slug(&name);
        preview.relationship_count = rels.len() as u16;
        let doc = HshtDocument::new(body, preview, NodeFingerprint::derive(&id).0, 0);
        let path = dir.join(format!("node-{i:05}.hsht"));
        doc.write_file_atomic(&path).unwrap();
        ids.push(id);
        names.push(name);
        paths.push(path);
    }
    let write_ms = t_write.elapsed().as_secs_f64() * 1000.0;

    // Stage A: header+preview only; fingerprint must match derived identity.
    let t_prefix = Instant::now();
    for (idx, path) in paths.iter().enumerate() {
        let mut f = std::fs::File::open(path).unwrap();
        let (header, preview) = HshtDocument::read_prefix_from(&mut f).unwrap();
        assert_eq!(
            header.node_fingerprint,
            NodeFingerprint::derive(&ids[idx]).0,
            "node fingerprint mismatch for {path:?}"
        );
        assert_eq!(header.body_len > 0, true);
        assert_eq!(preview.slug(), names[idx], "slug mismatch for {path:?}");
        assert_eq!(header.preview_len, 32);
    }
    let prefix_ms = t_prefix.elapsed().as_secs_f64() * 1000.0;

    // Full read + CRC verify for every file; body must carry its meta id.
    let t_read = Instant::now();
    for (idx, path) in paths.iter().enumerate() {
        let doc = HshtDocument::read_file(path).unwrap();
        doc.verify().unwrap();
        let text = doc.body_text().unwrap();
        assert!(
            text.contains(&ids[idx].to_string()),
            "body missing id for {path:?}"
        );
        assert!(text.contains(&names[idx]), "body missing name for {path:?}");
    }
    let read_ms = t_read.elapsed().as_secs_f64() * 1000.0;

    // Corruption: body byte flip -> body CRC; header byte flip -> header CRC.
    for sample in [0usize, 777, 1499] {
        let mut bytes = std::fs::read(&paths[sample]).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        let mut cur = &bytes[..];
        assert!(
            matches!(
                HshtDocument::read_from(&mut cur),
                Err(Error::CrcMismatch { what: "body", .. })
            ),
            "body corruption must fail body CRC (sample {sample})"
        );

        let mut hbytes = std::fs::read(&paths[sample]).unwrap();
        hbytes[0x08] ^= 0xFF; // flags byte inside header
        assert!(
            matches!(
                Header::decode(&hbytes[..64.min(hbytes.len())]),
                Err(Error::CrcMismatch { what: "header", .. })
            ),
            "header corruption must fail header CRC (sample {sample})"
        );
    }

    // Truncated file -> Truncated error, no panic.
    let short = dir.join("short.hsht");
    std::fs::write(&short, b"HSHT").unwrap();
    let mut f = std::fs::File::open(&short).unwrap();
    let mut sink = Vec::new();
    let _ = f.read_to_end(&mut sink);
    assert!(HshtDocument::read_file(&short).is_err());

    println!(
        "synthetic_container: n={N} write_ms={write_ms:.1} prefix_scan_ms={prefix_ms:.1} full_read_ms={read_ms:.1}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
