//! Golden-fixture conformance: every file under fixtures/valid must parse
//! and validate; every file under fixtures/invalid must be rejected
//! (either unparseable KDL or a Core validation error). Examples'
//! .kdl bodies must also validate.

use hsht_kdl::CoreDocument;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn kdl_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(kdl_files(&p));
        } else if p.extension().map(|x| x == "kdl").unwrap_or(false) {
            out.push(p);
        }
    }
    out.sort();
    out
}

#[test]
fn valid_fixtures_validate() {
    let dir = repo_root().join("fixtures/valid");
    let files = kdl_files(&dir);
    assert!(
        !files.is_empty(),
        "no valid fixtures found in {}",
        dir.display()
    );
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        let doc = CoreDocument::parse_body(&text)
            .unwrap_or_else(|e| panic!("{} must parse as KDL: {e}", f.display()));
        doc.validate()
            .unwrap_or_else(|e| panic!("{} must validate: {e}", f.display()));
    }
}

#[test]
fn invalid_fixtures_rejected() {
    let dir = repo_root().join("fixtures/invalid");
    let files = kdl_files(&dir);
    assert!(
        !files.is_empty(),
        "no invalid fixtures found in {}",
        dir.display()
    );
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        let rejected = match CoreDocument::parse_body(&text) {
            Err(_) => true,
            Ok(doc) => doc.validate().is_err(),
        };
        assert!(rejected, "{} must be rejected", f.display());
    }
}

#[test]
fn example_bodies_validate() {
    let dir = repo_root().join("examples");
    let files = kdl_files(&dir);
    assert!(
        !files.is_empty(),
        "no example bodies found in {}",
        dir.display()
    );
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        let doc = CoreDocument::parse_body(&text)
            .unwrap_or_else(|e| panic!("{} must parse as KDL: {e}", f.display()));
        doc.validate()
            .unwrap_or_else(|e| panic!("{} must validate: {e}", f.display()));
    }
}
