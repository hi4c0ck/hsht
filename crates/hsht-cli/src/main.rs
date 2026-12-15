//! HSHT CLI: works on single files without any index/federation setup,
//! and on a root directory with mounts + persistent index when asked.
//! Every command supports `--json`.

use clap::{Parser, Subcommand};
use hsht_core::{
    HshtDocument, NodeFingerprint, NodeId, RelationshipKind, Result, hex, parse_node_urn,
};
use hsht_federation::{Federation, Mount};
use hsht_graph::{Direction, TraversalOptions};
use hsht_index::{Index, default_cache_dir};
use hsht_kdl::{CoreDocument, minimal_document, preview_from, primary_layer_fingerprint};
use hsht_pwe::{EvalSource, HashEmbedder, PweStore, RouteEventDraft, RouteOptions};
use hsht_resolver::LocalSource;
use serde::Serialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr;

#[derive(Parser)]
#[command(
    name = "hsht",
    version,
    about = "HSHT: custom .hsht document type tooling"
)]
struct Cli {
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create a new .hsht document
    Init {
        path: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long = "type", default_value = "hsht.core.entity@1")]
        type_name: String,
        #[arg(long)]
        id: Option<String>,
    },
    /// Validate one or more .hsht files (or every .hsht under a directory)
    Validate { paths: Vec<PathBuf> },
    /// Read only header + preview (fast catalog scan)
    Inspect { path: PathBuf },
    /// Show the validated Core view of a document
    Show { path: PathBuf },
    /// Print the raw KDL body
    Export { path: PathBuf },
    /// Import a raw KDL 2.0 body file into a .hsht container
    Import { body: PathBuf, out: PathBuf },
    /// Resolve an identity URN inside a root (+ persisted mounts)
    Resolve {
        urn: String,
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
    /// Persistent index commands
    Index {
        #[command(subcommand)]
        action: IndexCmd,
    },
    /// Graph navigation over a root
    Graph {
        #[command(subcommand)]
        action: GraphCmd,
    },
    /// Mount management (persisted under <root>/.hsht-cache/mounts.json)
    Mount {
        #[command(subcommand)]
        action: MountCmd,
    },
    /// Scan health: errors, identity conflicts, index staleness
    Doctor {
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
    /// Learned routing (pee embedding): route a goal query through @sub edges
    Route {
        urn: String,
        query: String,
        #[arg(long, default_value = ".")]
        root: PathBuf,
        #[arg(long, default_value = "6")]
        depth: u32,
        #[arg(long, default_value = "2")]
        beam: usize,
    },
    /// Pee-embedding sidecar commands (events + cold-path apply)
    Pwe {
        #[command(subcommand)]
        action: PweCmd,
    },
}

#[derive(Subcommand)]
enum IndexCmd {
    Build {
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
    Status {
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
}

#[derive(Subcommand)]
enum GraphCmd {
    Traverse {
        urn: String,
        #[arg(long, default_value = ".")]
        root: PathBuf,
        #[arg(long, default_value = "4")]
        depth: u32,
        #[arg(long, default_value = "500")]
        limit: usize,
        #[arg(long)]
        relations: Option<String>,
    },
    Incoming {
        urn: String,
        #[arg(long, default_value = ".")]
        root: PathBuf,
        #[arg(long)]
        kind: Option<String>,
    },
    Outgoing {
        urn: String,
        #[arg(long, default_value = ".")]
        root: PathBuf,
        #[arg(long)]
        kind: Option<String>,
    },
}

#[derive(Subcommand)]
enum MountCmd {
    Add {
        id: String,
        path: PathBuf,
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
    List {
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
}

#[derive(Subcommand)]
enum PweCmd {
    /// Append one evaluation event (single hop, cold-path input)
    Record {
        from: String,
        to: String,
        #[arg(long, default_value = "1.0")]
        eval: f64,
        #[arg(long, default_value = "user")]
        source: String,
        #[arg(long, default_value = "")]
        query: String,
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
    /// Apply pending events (cold path): update weights, publish generation
    Apply {
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn emit<T: Serialize>(json_flag: bool, value: &T, human: String) {
    if json_flag {
        println!("{}", serde_json::to_string_pretty(value).unwrap());
    } else {
        println!("{human}");
    }
}

fn run(cli: Cli) -> Result<ExitCode> {
    let j = cli.json;
    match cli.command {
        Cmd::Init {
            path,
            name,
            type_name,
            id,
        } => {
            let id = match id {
                Some(s) => {
                    NodeId::from_str(&s).map_err(|_| hsht_core::Error::InvalidUuid(s.clone()))?
                }
                None => NodeId::new_v7(),
            };
            let name = name.unwrap_or_else(|| "Untitled".to_string());
            let core = minimal_document(&id, &name, &type_name);
            let v = core.validate()?;
            let doc = HshtDocument::new(
                core.to_body_string().into_bytes(),
                preview_from(&v),
                NodeFingerprint::derive(&id).0,
                0,
            );
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent)?;
            }
            doc.write_file_atomic(&path)?;
            emit(
                j,
                &json!({"id": id.to_string(), "urn": id.to_urn(), "path": path}),
                format!("created {} ({})", id.to_urn(), path.display()),
            );
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Validate { paths } => {
            let mut files: Vec<PathBuf> = Vec::new();
            for p in &paths {
                if p.is_dir() {
                    collect(&p.clone(), &mut files);
                } else {
                    files.push(p.clone());
                }
            }
            files.sort();
            let mut results = Vec::new();
            let mut failures = 0usize;
            for f in &files {
                match validate_file(f) {
                    Ok(v) => {
                        results.push(json!({"path": f, "valid": true, "id": v.id.to_string()}))
                    }
                    Err(e) => {
                        failures += 1;
                        results.push(json!({"path": f, "valid": false, "error": e.to_string()}));
                    }
                }
            }
            if j {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({"files": results, "failures": failures}))
                        .unwrap()
                );
            } else {
                for r in &results {
                    if r["valid"].as_bool().unwrap_or(false) {
                        println!("ok      {}", r["path"].as_str().unwrap_or(""));
                    } else {
                        println!(
                            "INVALID {}: {}",
                            r["path"].as_str().unwrap_or(""),
                            r["error"].as_str().unwrap_or("")
                        );
                    }
                }
                println!("{} file(s), {} failure(s)", results.len(), failures);
            }
            Ok(if failures == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        Cmd::Inspect { path } => {
            let mut f = std::fs::File::open(&path)?;
            let (h, p) = HshtDocument::read_prefix_from(&mut f)?;
            emit(
                j,
                &json!({"header": h, "preview": p, "slug": p.slug()}),
                format!(
                    "hsht {}.{} node_fp={} layer_fp={:#x} body={}B slug={:?}",
                    h.major,
                    h.minor,
                    hex(&h.node_fingerprint),
                    h.layer_fingerprint,
                    h.body_len,
                    p.slug()
                ),
            );
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Show { path } => {
            let v = validate_file(&path)?;
            emit(
                j,
                &json!({"id": v.id, "urn": v.id.to_urn(), "type": v.type_name, "name": v.name,
                            "layers": v.layers, "relationships": v.relationships, "assets": v.assets}),
                format!(
                    "{} {} type={} rels={} assets={}",
                    v.id.to_urn(),
                    v.name.clone().unwrap_or_default(),
                    v.type_name,
                    v.relationships.len(),
                    v.assets.len()
                ),
            );
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Export { path } => {
            let doc = HshtDocument::read_file(&path)?;
            print!("{}", doc.body_text()?);
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Import { body, out } => {
            let text = std::fs::read_to_string(&body)?;
            let core = CoreDocument::parse_body(&text)?;
            let v = core.validate()?;
            let doc = HshtDocument::new(
                core.to_body_string().into_bytes(),
                preview_from(&v),
                NodeFingerprint::derive(&v.id).0,
                primary_layer_fingerprint(&v),
            );
            if let Some(parent) = out.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent)?;
            }
            doc.write_file_atomic(&out)?;
            emit(
                j,
                &json!({"id": v.id, "urn": v.id.to_urn(), "out": out}),
                format!("imported {} -> {}", v.id.to_urn(), out.display()),
            );
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Resolve { urn, root } => {
            let id = parse_node_urn(&urn)?;
            let fed = federation_for(&root)?;
            let r = fed.resolve_global(id);
            emit(
                j,
                &json!({"urn": id.to_urn(), "status": format!("{}", r.status), "handles": r.handles}),
                format!(
                    "{} -> {} ({} handle(s))",
                    id.to_urn(),
                    r.status,
                    r.handles.len()
                ),
            );
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Route {
            urn,
            query,
            root,
            depth,
            beam,
        } => {
            let id = parse_node_urn(&urn)?;
            let cache = default_cache_dir(&root);
            let idx = match Index::load(&cache) {
                Ok(i) => i,
                Err(_) => Index::build(&root, &cache)?,
            };
            let mut store = PweStore::open(&cache)?;
            let emb = HashEmbedder::default();
            store.refresh_digests(&idx, &emb)?;
            let opts = RouteOptions {
                depth,
                beam,
                ..Default::default()
            };
            let res = store.route(&idx.graph, id, &query, &emb, &opts);
            let human = if res.unmatched {
                format!("no match from {} for \"{query}\"", id.to_urn())
            } else {
                format!(
                    "{} (score {:.4}, generation {})",
                    res.path.join(" -> "),
                    res.path_score,
                    res.generation
                )
            };
            emit(j, &res, human);
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Pwe { action } => match action {
            PweCmd::Record {
                from,
                to,
                eval,
                source,
                query,
                root,
            } => {
                let cache = default_cache_dir(&root);
                let mut store = PweStore::open(&cache)?;
                let seq = store.record_event(RouteEventDraft {
                    query,
                    hops: vec![(parse_node_urn(&from)?, parse_node_urn(&to)?)],
                    eval,
                    source: EvalSource::parse(&source)?,
                })?;
                emit(j, &json!({"seq": seq}), format!("recorded event seq={seq}"));
                Ok(ExitCode::SUCCESS)
            }
            PweCmd::Apply { root } => {
                let cache = default_cache_dir(&root);
                let mut store = PweStore::open(&cache)?;
                let rep = store.apply_pending()?;
                emit(
                    j,
                    &rep,
                    format!(
                        "applied {} event(s), generation {} (skipped {})",
                        rep.applied, rep.generation, rep.skipped
                    ),
                );
                Ok(ExitCode::SUCCESS)
            }
        },
        Cmd::Index { action } => match action {
            IndexCmd::Build { root } => {
                let idx = Index::build(&root, default_cache_dir(&root))?;
                emit(
                    j,
                    &json!({"nodes": idx.catalog.nodes.len(), "errors": idx.catalog.errors.len(), "cache": idx.cache_dir}),
                    format!(
                        "indexed {} node(s), {} error(s); cache {}",
                        idx.catalog.nodes.len(),
                        idx.catalog.errors.len(),
                        idx.cache_dir.display()
                    ),
                );
                Ok(ExitCode::SUCCESS)
            }
            IndexCmd::Status { root } => {
                let cache = default_cache_dir(&root);
                let idx = Index::load(&cache)?;
                let st = idx.status(&root)?;
                emit(
                    j,
                    &st,
                    format!(
                        "indexed={} current={} stale={} (+{} ~{} -{})",
                        st.indexed_nodes,
                        st.current_nodes,
                        st.stale,
                        st.added.len(),
                        st.changed.len(),
                        st.removed.len()
                    ),
                );
                Ok(ExitCode::SUCCESS)
            }
        },
        Cmd::Graph { action } => {
            let (urn, root, kind_s, depth_limit) = match &action {
                GraphCmd::Traverse {
                    urn,
                    root,
                    depth,
                    limit,
                    relations,
                } => (
                    urn.clone(),
                    root.clone(),
                    relations.clone(),
                    Some((*depth, *limit)),
                ),
                GraphCmd::Incoming { urn, root, kind } => {
                    (urn.clone(), root.clone(), kind.clone(), None)
                }
                GraphCmd::Outgoing { urn, root, kind } => {
                    (urn.clone(), root.clone(), kind.clone(), None)
                }
            };
            let id = parse_node_urn(&urn)?;
            let fed = federation_for(&root)?;
            match action {
                GraphCmd::Traverse { .. } => {
                    let (depth, limit) = depth_limit.unwrap();
                    let mut opts = TraversalOptions::new();
                    opts.direction = Direction::Both;
                    opts.max_depth = depth;
                    opts.max_nodes = limit;
                    opts.max_edges = limit;
                    opts.kinds = parse_kinds(kind_s.as_deref())?;
                    let r = fed.traverse_global(id, &opts);
                    emit(
                        j,
                        &json!({"start": id.to_urn(), "nodes": r.nodes, "edges": r.edges, "complete": r.complete, "truncated": r.truncated}),
                        format!(
                            "traverse {}: {} node(s), {} edge(s), complete={} truncated={}",
                            id,
                            r.nodes.len(),
                            r.edges.len(),
                            r.complete,
                            r.truncated
                        ),
                    );
                }
                GraphCmd::Incoming { .. } => {
                    let kind = parse_kind(kind_s.as_deref())?;
                    let (edges, complete) = fed.incoming_global(id, kind);
                    emit(
                        j,
                        &json!({"id": id.to_urn(), "edges": edges, "complete": complete}),
                        format!(
                            "incoming {}: {} edge(s), complete={}",
                            id,
                            edges.len(),
                            complete
                        ),
                    );
                }
                GraphCmd::Outgoing { .. } => {
                    let kind = parse_kind(kind_s.as_deref())?;
                    let edges = fed.outgoing_global(id, kind);
                    emit(
                        j,
                        &json!({"id": id.to_urn(), "edges": edges}),
                        format!("outgoing {}: {} edge(s)", id, edges.len()),
                    );
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Mount { action } => match action {
            MountCmd::Add { id, path, root } => {
                let mut mounts = load_mounts(&root);
                mounts.retain(|m| m.0 != id);
                mounts.push((id.clone(), path.clone()));
                save_mounts(&root, &mounts)?;
                emit(
                    j,
                    &json!({"id": id, "path": path}),
                    format!("mounted {id} -> {}", path.display()),
                );
                Ok(ExitCode::SUCCESS)
            }
            MountCmd::List { root } => {
                let mounts = load_mounts(&root);
                let v: Vec<_> = mounts
                    .iter()
                    .map(|(i, p)| json!({"id": i, "path": p}))
                    .collect();
                emit(
                    j,
                    &json!({"mounts": v}),
                    format!("{} mount(s)", mounts.len()),
                );
                Ok(ExitCode::SUCCESS)
            }
        },
        Cmd::Doctor { root } => {
            let src = LocalSource::new("main", &root)?;
            let fed = federation_for(&root)?;
            let conflicts = fed.conflicts();
            let stale = match Index::load(default_cache_dir(&root)) {
                Ok(idx) => idx.status(&root).map(|s| s.stale).unwrap_or(true),
                Err(_) => true,
            };
            emit(
                j,
                &json!({"root": root, "nodes": src.entries().len(), "scan_errors": src.errors(),
                            "conflicts": conflicts, "reverse_complete": fed.reverse_complete(), "index_stale": stale}),
                format!(
                    "root {}: {} node(s), {} scan error(s), {} conflict(s), reverse_complete={} index_stale={}",
                    root.display(),
                    src.entries().len(),
                    src.errors().len(),
                    conflicts.len(),
                    fed.reverse_complete(),
                    stale
                ),
            );
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn validate_file(path: &Path) -> Result<hsht_kdl::ValidatedDocument> {
    let doc = HshtDocument::read_file(path)?;
    let v = CoreDocument::from_container(&doc)?.validate()?;
    // Header fingerprints must agree with the declared identity.
    let expect = NodeFingerprint::derive(&v.id).0;
    if doc.header.node_fingerprint != expect {
        return Err(hsht_core::Error::InvalidBody(format!(
            "header node fingerprint does not match meta.id {} (routing hint mismatch)",
            v.id
        )));
    }
    let expect_layer = primary_layer_fingerprint(&v);
    if doc.header.layer_fingerprint != expect_layer {
        return Err(hsht_core::Error::InvalidBody(format!(
            "header layer fingerprint mismatch: expected {expect_layer:#x} (first declared layer or 0), got {:#x}",
            doc.header.layer_fingerprint
        )));
    }
    Ok(v)
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().map(|n| n == ".hsht-cache").unwrap_or(false) {
                continue;
            }
            collect(&p, out);
        } else if p.extension().map(|x| x == "hsht").unwrap_or(false) {
            out.push(p);
        }
    }
}

fn parse_kind(s: Option<&str>) -> Result<Option<RelationshipKind>> {
    match s {
        None => Ok(None),
        Some(t) => Ok(Some(RelationshipKind::parse_token(t)?)),
    }
}

fn parse_kinds(s: Option<&str>) -> Result<Vec<RelationshipKind>> {
    match s {
        None => Ok(Vec::new()),
        Some(t) => t
            .split(',')
            .map(|x| RelationshipKind::parse_token(x.trim()))
            .collect(),
    }
}

fn mounts_file(root: &Path) -> PathBuf {
    default_cache_dir(root).join("mounts.json")
}

fn load_mounts(root: &Path) -> Vec<(String, PathBuf)> {
    let Ok(bytes) = std::fs::read(mounts_file(root)) else {
        return Vec::new();
    };
    serde_json::from_slice::<Vec<(String, PathBuf)>>(&bytes).unwrap_or_default()
}

fn save_mounts(root: &Path, mounts: &[(String, PathBuf)]) -> Result<()> {
    let cache = default_cache_dir(root);
    std::fs::create_dir_all(&cache)?;
    let f = mounts_file(root);
    let tmp = f.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(mounts).unwrap())?;
    if f.exists() {
        std::fs::remove_file(&f)?;
    }
    std::fs::rename(&tmp, &f)?;
    Ok(())
}

fn federation_for(root: &Path) -> Result<Federation> {
    let mut fed = Federation::new();
    fed.add_mount(Mount::new("main", "main", root)?);
    for (id, path) in load_mounts(root) {
        if id != "main" {
            fed.add_mount(Mount::new(id.clone(), id, path)?);
        }
    }
    Ok(fed)
}
