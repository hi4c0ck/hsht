//! End-to-end CLI test: build .hsht documents with real relationships
//! through the library, then drive the `hsht` binary (init/validate/
//! index/graph/resolve/import) over them.

use hsht_core::{HshtDocument, NodeFingerprint, NodeId, Relationship, RelationshipKind};
use hsht_kdl::{preview_from, render_document};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::str::FromStr;

fn write_doc(dir: &Path, file: &str, id: NodeId, name: &str, rels: &[Relationship]) {
    let core = render_document(&id, "hsht.core.entity@1", Some(name), &[], rels, &[]).unwrap();
    let v = core.validate().unwrap();
    let doc = HshtDocument::new(
        core.to_body_string().into_bytes(),
        preview_from(&v),
        NodeFingerprint::derive(&id).0,
        0,
    );
    doc.write_file_atomic(dir.join(file)).unwrap();
}

fn run(args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_hsht"))
        .args(args)
        .output()
        .expect("run hsht binary");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr),
    )
}

#[test]
fn cli_end_to_end() {
    let root: PathBuf = std::env::temp_dir().join(format!("hsht-cli-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let a = NodeId::from_str("01900000-0000-7000-8000-000000000001").unwrap();
    let b = NodeId::from_str("01900000-0000-7000-8000-000000000002").unwrap();
    let rel = Relationship::new(RelationshipKind::Ref, b);
    write_doc(&root, "a.hsht", a, "A", &[rel]);
    write_doc(&root, "b.hsht", b, "B", &[]);

    let root_s = root.to_string_lossy().into_owned();

    let (ok, out) = run(&["validate", &root_s]);
    assert!(ok, "validate failed: {out}");
    assert!(out.contains("0 failure(s)"), "{out}");

    let (ok, out) = run(&["--json", "show", &root.join("a.hsht").to_string_lossy()]);
    assert!(ok, "show failed: {out}");
    assert!(out.contains("\"relationships\""), "{out}");

    let (ok, out) = run(&["index", "build", "--root", &root_s]);
    assert!(ok, "index build failed: {out}");

    let (ok, out) = run(&["graph", "incoming", &b.to_urn(), "--root", &root_s]);
    assert!(ok, "incoming failed: {out}");
    assert!(out.contains("1 edge(s)"), "{out}");

    let (ok, out) = run(&["graph", "traverse", &a.to_urn(), "--root", &root_s]);
    assert!(ok, "traverse failed: {out}");
    assert!(out.contains("complete=true"), "{out}");

    let (ok, out) = run(&["resolve", &a.to_urn(), "--root", &root_s]);
    assert!(ok, "resolve failed: {out}");
    assert!(out.contains("RESOLVED"), "{out}");

    // init a fresh node, then import its exported body back out
    let c_path = root.join("c.hsht");
    let (ok, out) = run(&["init", &c_path.to_string_lossy(), "--name", "C"]);
    assert!(ok, "init failed: {out}");
    let (ok, out) = run(&["export", &c_path.to_string_lossy()]);
    assert!(ok, "export failed: {out}");
    assert!(out.contains("hsht {"), "{out}");

    let _ = std::fs::remove_dir_all(&root);
}
