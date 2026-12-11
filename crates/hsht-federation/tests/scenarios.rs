//! Federation scenario tests (M4 acceptance): cross-mount navigation,
//! late mounts, disconnects, replicas vs conflicts, CAS resolution, rescan.

use hsht_core::{
    HshtDocument, NodeFingerprint, NodeId, Relationship, RelationshipKind, content_fingerprint,
};
use hsht_federation::{Federation, Mount};
use hsht_graph::{Direction, TraversalOptions};
use hsht_kdl::{minimal_document, preview_from, render_document};
use hsht_resolver::ResolveStatus;
use std::path::{Path, PathBuf};
use std::str::FromStr;

fn tempdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("hsht-fed-scen-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn nid(n: u128) -> NodeId {
    NodeId::from_str(&format!("01900000-0000-7000-8000-{n:012x}")).unwrap()
}

fn write(dir: &Path, file: &str, id: NodeId, name: &str, rels: &[Relationship]) -> Vec<u8> {
    let core = if rels.is_empty() {
        minimal_document(&id, name, "hsht.core.entity@1")
    } else {
        render_document(&id, "hsht.core.entity@1", Some(name), &[], rels, &[]).unwrap()
    };
    let v = core.validate().unwrap();
    let body = core.to_body_string().into_bytes();
    let doc = HshtDocument::new(
        body.clone(),
        preview_from(&v),
        NodeFingerprint::derive(&id).0,
        hsht_kdl::primary_layer_fingerprint(&v),
    );
    doc.write_file_atomic(dir.join(file)).unwrap();
    body
}

#[test]
fn chain_traversal_across_three_mounts() {
    let (a, b, c) = (nid(1), nid(2), nid(3));
    let da = tempdir("chain-a");
    let db = tempdir("chain-b");
    let dc = tempdir("chain-c");
    write(
        &da,
        "a.hsht",
        a,
        "A",
        &[Relationship::new(RelationshipKind::Ref, b)],
    );
    write(
        &db,
        "b.hsht",
        b,
        "B",
        &[Relationship::new(RelationshipKind::Sub, c)],
    );
    write(&dc, "c.hsht", c, "C", &[]);

    let mut fed = Federation::new();
    fed.add_mount(Mount::new("pa", "A", &da).unwrap());
    fed.add_mount(Mount::new("pb", "B", &db).unwrap());
    fed.add_mount(Mount::new("pc", "C", &dc).unwrap());

    let mut opts = TraversalOptions::new();
    opts.direction = Direction::Outgoing;
    opts.max_depth = 5;
    let trav = fed.traverse_global(a, &opts);
    assert!(trav.nodes.contains(&a));
    assert!(trav.nodes.contains(&b), "B reachable: {:?}", trav.nodes);
    assert!(
        trav.nodes.contains(&c),
        "C reachable across 2 mounts: {:?}",
        trav.nodes
    );
    assert_eq!(fed.resolve_global(c).handles[0].mount_id, "pc");
    for d in [&da, &db, &dc] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn missing_target_unresolved_and_traversal_incomplete() {
    let (a, missing) = (nid(11), nid(99));
    let da = tempdir("missing");
    write(
        &da,
        "a.hsht",
        a,
        "A",
        &[Relationship::new(RelationshipKind::Ref, missing)],
    );

    let mut fed = Federation::new();
    fed.add_mount(Mount::new("pa", "A", &da).unwrap());
    assert_eq!(
        fed.resolve_global(missing).status,
        ResolveStatus::Unresolved
    );

    let mut opts = TraversalOptions::new();
    opts.direction = Direction::Outgoing;
    opts.include_unresolved = false;
    let trav = fed.traverse_global(a, &opts);
    assert!(
        !trav.complete,
        "filtered unresolved neighbor must make traversal incomplete"
    );
    let _ = std::fs::remove_dir_all(&da);
}

#[test]
fn remove_mount_disconnects_and_rescan_picks_up_new_files() {
    let (a, b, c) = (nid(21), nid(22), nid(23));
    let da = tempdir("rm-a");
    let db = tempdir("rm-b");
    write(
        &da,
        "a.hsht",
        a,
        "A",
        &[Relationship::new(RelationshipKind::Ref, b)],
    );
    write(&db, "b.hsht", b, "B", &[]);

    let mut fed = Federation::new();
    fed.add_mount(Mount::new("pa", "A", &da).unwrap());
    fed.add_mount(Mount::new("pb", "B", &db).unwrap());
    assert_eq!(fed.resolve_global(b).status, ResolveStatus::Resolved);

    assert!(fed.remove_mount("pb"));
    assert_eq!(fed.resolve_global(b).status, ResolveStatus::Unresolved);

    // C appears on disk after construction; only rescan() may see it.
    write(&da, "c.hsht", c, "C", &[]);
    assert_eq!(fed.resolve_global(c).status, ResolveStatus::Unresolved);
    fed.rescan().unwrap();
    assert_eq!(fed.resolve_global(c).status, ResolveStatus::Resolved);
    for d in [&da, &db] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn replica_resolves_and_cas_finds_content() {
    let b = nid(32);
    let da = tempdir("rep-a");
    let db = tempdir("rep-b");
    let body = write(&da, "b.hsht", b, "B", &[]);
    write(&db, "b-copy.hsht", b, "B", &[]);

    let mut fed = Federation::new();
    fed.add_mount(Mount::new("pa", "A", &da).unwrap());
    fed.add_mount(Mount::new("pb", "B", &db).unwrap());

    let r = fed.resolve_global(b);
    assert_eq!(
        r.status,
        ResolveStatus::Resolved,
        "identical replica must resolve"
    );
    assert_eq!(r.handles.len(), 2);
    assert!(fed.conflicts().is_empty());

    let digest = content_fingerprint(&body);
    let by_content = fed.resolve_content(&digest);
    assert_eq!(by_content.len(), 2);
    assert!(by_content.iter().all(|h| h.id == b));
    for d in [&da, &db] {
        let _ = std::fs::remove_dir_all(d);
    }
}
