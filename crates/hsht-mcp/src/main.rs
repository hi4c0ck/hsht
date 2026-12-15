//! HSHT MCP server over STDIO (v0.1.0 minimal JSON-RPC transport).
//!
//! The plan targets the official `rmcp` SDK; v0.1.0 ships a small
//! hand-rolled JSON-RPC 2.0 stdio loop so the plugin/project can consume
//! the tools now, with the transport swappable behind the same tool
//! surface later. stdout carries only protocol messages; logs go to stderr.
//!
//! Tools are navigation over an already-built federation/index — this
//! binary never invents graph state on its own.

use hsht_core::{HshtDocument, RelationshipKind, parse_node_urn};
use hsht_federation::{Federation, Mount};
use hsht_graph::{Direction, TraversalOptions};
use hsht_index::{Index, default_cache_dir};
use hsht_kdl::CoreDocument;
use hsht_pwe::{EvalSource, HashEmbedder, PweStore, RouteEventDraft, RouteOptions};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::PathBuf;

fn main() {
    let root = parse_root();
    eprintln!("hsht-mcp ready, root={}", root.display());
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim().to_owned();
        if line.is_empty() {
            continue;
        }
        let Some(resp) = handle(&line, &root) else {
            continue;
        };
        let _ = writeln!(stdout, "{resp}");
        let _ = stdout.flush();
    }
}

fn parse_root() -> PathBuf {
    let args: Vec<String> = std::env::args().collect();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--root"
            && let Some(v) = args.get(i + 1)
        {
            return PathBuf::from(v);
        }
        if let Some(v) = args[i].strip_prefix("--root=") {
            return PathBuf::from(v);
        }
        i += 1;
    }
    std::env::var("HSHT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

fn federation(root: &PathBuf) -> Result<Federation, String> {
    let mut fed = Federation::new();
    fed.add_mount(Mount::new("main", "main", root).map_err(|e| e.to_string())?);
    let mounts_file = default_cache_dir(root).join("mounts.json");
    if let Ok(bytes) = std::fs::read(&mounts_file)
        && let Ok(mounts) = serde_json::from_slice::<Vec<(String, PathBuf)>>(&bytes)
    {
        for (id, path) in mounts {
            if id != "main" {
                fed.add_mount(Mount::new(id.clone(), id, path).map_err(|e| e.to_string())?);
            }
        }
    }
    Ok(fed)
}

fn handle(line: &str, root: &PathBuf) -> Option<String> {
    let req: Value = serde_json::from_str(line).ok()?;
    let id = req.get("id")?;
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(Value::Null);
    let result: Result<Value, (i64, String)> = match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "hsht-mcp", "version": "0.1.0"}
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let args = params["arguments"].clone();
            match call_tool(name, &args, root) {
                Ok(v) => Ok(
                    json!({"content": [{"type": "text", "text": v.to_string()}], "isError": false}),
                ),
                Err(e) => Ok(json!({"content": [{"type": "text", "text": e}], "isError": true})),
            }
        }
        other => Err((-32601, format!("method not found: {other}"))),
    };
    let resp = match result {
        Ok(v) => json!({"jsonrpc": "2.0", "id": id, "result": v}),
        Err((code, msg)) => {
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": msg}})
        }
    };
    Some(resp.to_string())
}

fn tools() -> Value {
    let obj = |props: Value| json!({"type": "object", "properties": props});
    json!([
        {"name": "hsht_resolve", "description": "Resolve a hsht URN to mounts/handles.", "inputSchema": obj(json!({"urn": {"type": "string"}}))},
        {"name": "hsht_inspect", "description": "Header/preview + validated summary for a node.", "inputSchema": obj(json!({"urn": {"type": "string"}}))},
        {"name": "hsht_read_fragment", "description": "Validated core view, optionally filtered by selector (port:<name>, asset:<name>, object:<uuid>).", "inputSchema": obj(json!({"urn": {"type": "string"}, "selector": {"type": "string"}}))},
        {"name": "hsht_traverse", "description": "BFS traversal with relation filters and limits.", "inputSchema": obj(json!({"urn": {"type": "string"}, "relations": {"type": "array", "items": {"type": "string"}}, "depth": {"type": "integer"}, "limit": {"type": "integer"}}))},
        {"name": "hsht_find_references", "description": "Incoming edges plus reverse completeness.", "inputSchema": obj(json!({"urn": {"type": "string"}, "kind": {"type": "string"}}))},
        {"name": "hsht_index_status", "description": "Persistent index status for the root (builds if absent).", "inputSchema": obj(json!({}))},
        {"name": "hsht_list_mounts", "description": "List federation mounts.", "inputSchema": obj(json!({}))},
        {"name": "hsht_validate", "description": "Validate one node (by urn) or the whole root scan.", "inputSchema": obj(json!({"urn": {"type": "string"}}))},
        {"name": "hsht_route", "description": "Learned routing (pee embedding): route a goal query from a URN through @sub edges by per-node weights x discriminative relevance.", "inputSchema": obj(json!({"urn": {"type": "string"}, "query": {"type": "string"}, "depth": {"type": "integer"}, "beam": {"type": "integer"}}))},
        {"name": "hsht_record_event", "description": "Record one learning outcome for a hop (from -> to URNs): eval in [-1, 1], source user|outcome|agent (agent is the weakest tier). Returns the assigned event seq.", "inputSchema": obj(json!({"from": {"type": "string"}, "to": {"type": "string"}, "eval": {"type": "number"}, "source": {"type": "string"}, "query": {"type": "string"}}))},
        {"name": "hsht_pwe_apply", "description": "Cold path: apply pending learning events (tiered pours + traffic regulator), publish a new weights generation, compact applied events into the archive.", "inputSchema": obj(json!({}))},
    ])
}

fn urn_arg(args: &Value) -> Result<hsht_core::NodeId, String> {
    let urn = args["urn"].as_str().ok_or("missing `urn` argument")?;
    parse_node_urn(urn).map_err(|e| e.to_string())
}

fn call_tool(name: &str, args: &Value, root: &PathBuf) -> Result<Value, String> {
    let fed = federation(root)?;
    match name {
        "hsht_resolve" => {
            let id = urn_arg(args)?;
            let r = fed.resolve_global(id);
            Ok(json!({"urn": id.to_urn(), "status": format!("{}", r.status), "handles": r.handles}))
        }
        "hsht_inspect" => {
            let id = urn_arg(args)?;
            let r = fed.resolve_global(id);
            let Some(h) = r.handles.first() else {
                return Ok(json!({"urn": id.to_urn(), "status": format!("{}", r.status)}));
            };
            let mut f = std::fs::File::open(&h.path).map_err(|e| e.to_string())?;
            let (header, preview) =
                HshtDocument::read_prefix_from(&mut f).map_err(|e| e.to_string())?;
            let doc = HshtDocument::read_file(&h.path).map_err(|e| e.to_string())?;
            let v = CoreDocument::from_container(&doc)
                .map_err(|e| e.to_string())?
                .validate()
                .map_err(|e| e.to_string())?;
            Ok(
                json!({"urn": id.to_urn(), "status": format!("{}", r.status), "mount": h.mount_id,
                      "header": header, "preview": preview, "slug": preview.slug(),
                      "type": v.type_name, "name": v.name, "relationships": v.relationships.len(), "assets": v.assets.len()}),
            )
        }
        "hsht_read_fragment" => {
            let id = urn_arg(args)?;
            let r = fed.resolve_global(id);
            let Some(h) = r.handles.first() else {
                return Err(format!("unresolved: {}", r.status));
            };
            let doc = HshtDocument::read_file(&h.path).map_err(|e| e.to_string())?;
            let mut v = CoreDocument::from_container(&doc)
                .map_err(|e| e.to_string())?
                .validate()
                .map_err(|e| e.to_string())?;
            if let Some(sel) = args["selector"].as_str() {
                if let Some(port) = sel.strip_prefix("port:") {
                    v.relationships.retain(|r| {
                        r.selector.as_deref() == Some(port) || r.selector.as_deref() == Some(sel)
                    });
                } else if let Some(asset) = sel.strip_prefix("asset:") {
                    v.assets.retain(|a| a.name == asset);
                } else if let Some(obj) = sel.strip_prefix("object:") {
                    v.relationships
                        .retain(|r| r.id.to_string() == obj || r.target.to_string() == obj);
                } else {
                    return Err(format!(
                        "unsupported selector: {sel} (use port:, asset:, object:)"
                    ));
                }
            }
            Ok(serde_json::to_value(&v).map_err(|e| e.to_string())?)
        }
        "hsht_traverse" => {
            let id = urn_arg(args)?;
            let mut opts = TraversalOptions::new();
            opts.direction = Direction::Both;
            opts.max_depth = args["depth"].as_u64().unwrap_or(4) as u32;
            let limit = args["limit"].as_u64().unwrap_or(500) as usize;
            opts.max_nodes = limit;
            opts.max_edges = limit;
            if let Some(rels) = args["relations"].as_array() {
                for r in rels {
                    let t = r.as_str().unwrap_or("");
                    opts.kinds
                        .push(RelationshipKind::parse_token(t).map_err(|e| e.to_string())?);
                }
            }
            let r = fed.traverse_global(id, &opts);
            Ok(
                json!({"start": id.to_urn(), "nodes": r.nodes, "edges": r.edges, "complete": r.complete, "truncated": r.truncated}),
            )
        }
        "hsht_find_references" => {
            let id = urn_arg(args)?;
            let kind = match args["kind"].as_str() {
                Some(t) => Some(RelationshipKind::parse_token(t).map_err(|e| e.to_string())?),
                None => None,
            };
            let (edges, complete) = fed.incoming_global(id, kind);
            Ok(json!({"urn": id.to_urn(), "edges": edges, "complete": complete}))
        }
        "hsht_index_status" => {
            let cache = default_cache_dir(root);
            let idx = match Index::load(&cache) {
                Ok(i) => i,
                Err(_) => Index::build(root, &cache).map_err(|e| e.to_string())?,
            };
            let st = idx.status(root).map_err(|e| e.to_string())?;
            Ok(serde_json::to_value(&st).map_err(|e| e.to_string())?)
        }
        "hsht_list_mounts" => {
            let mounts: Vec<Value> = fed.mounts().iter().map(|m| json!({"id": m.id, "name": m.name, "root": m.source.root(), "nodes": m.source.entries().len(), "errors": m.source.errors().len()})).collect();
            Ok(json!({"mounts": mounts}))
        }
        "hsht_validate" => {
            if args["urn"].is_string() {
                let id = urn_arg(args)?;
                let r = fed.resolve_global(id);
                let Some(h) = r.handles.first() else {
                    return Ok(
                        json!({"urn": id.to_urn(), "valid": false, "error": format!("unresolved: {}", r.status)}),
                    );
                };
                let doc = HshtDocument::read_file(&h.path).map_err(|e| e.to_string())?;
                match CoreDocument::from_container(&doc).and_then(|d| d.validate()) {
                    Ok(v) => Ok(json!({"urn": id.to_urn(), "valid": true, "id": v.id})),
                    Err(e) => {
                        Ok(json!({"urn": id.to_urn(), "valid": false, "error": e.to_string()}))
                    }
                }
            } else {
                let mut errors = Vec::new();
                let mut nodes = 0usize;
                for m in fed.mounts() {
                    nodes += m.source.entries().len();
                    for e in m.source.errors() {
                        errors.push(json!({"path": e.path, "message": e.message}));
                    }
                }
                Ok(json!({"valid": errors.is_empty(), "nodes": nodes, "errors": errors}))
            }
        }
        "hsht_route" => {
            let id = urn_arg(args)?;
            let query = args["query"].as_str().ok_or("missing `query` argument")?;
            let cache = default_cache_dir(root);
            let idx = match Index::load(&cache) {
                Ok(i) => i,
                Err(_) => Index::build(root, &cache).map_err(|e| e.to_string())?,
            };
            let mut store = PweStore::open(&cache).map_err(|e| e.to_string())?;
            let emb = HashEmbedder::default();
            store
                .refresh_digests(&idx, &emb)
                .map_err(|e| e.to_string())?;
            let mut opts = RouteOptions::default();
            if let Some(d) = args["depth"].as_u64() {
                opts.depth = d as u32;
            }
            if let Some(b) = args["beam"].as_u64() {
                opts.beam = b as usize;
            }
            let res = store.route(&idx.graph, id, query, &emb, &opts);
            Ok(serde_json::to_value(&res).map_err(|e| e.to_string())?)
        }
        "hsht_record_event" => {
            let from_s = args["from"].as_str().ok_or("missing `from` argument")?;
            let to_s = args["to"].as_str().ok_or("missing `to` argument")?;
            let eval = args["eval"]
                .as_f64()
                .ok_or("missing numeric `eval` argument")?;
            let source = EvalSource::parse(args["source"].as_str().unwrap_or("agent"))
                .map_err(|e| e.to_string())?;
            let query = args["query"].as_str().unwrap_or("").to_string();
            let cache = default_cache_dir(root);
            let mut store = PweStore::open(&cache).map_err(|e| e.to_string())?;
            let seq = store
                .record_event(RouteEventDraft {
                    query,
                    hops: vec![(
                        parse_node_urn(from_s).map_err(|e| e.to_string())?,
                        parse_node_urn(to_s).map_err(|e| e.to_string())?,
                    )],
                    eval,
                    source,
                })
                .map_err(|e| e.to_string())?;
            Ok(json!({"seq": seq}))
        }
        "hsht_pwe_apply" => {
            let cache = default_cache_dir(root);
            let mut store = PweStore::open(&cache).map_err(|e| e.to_string())?;
            let rep = store.apply_pending().map_err(|e| e.to_string())?;
            Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
        }
        other => Err(format!("unknown tool: {other}")),
    }
}
