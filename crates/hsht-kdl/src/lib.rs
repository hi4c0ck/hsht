//! HSHT KDL 2.0 document model: lossless parsing, Core extraction and validation.
//!
//! Format spike result (kdl 6.7.1): `@` is a legal KDL 2.0 identifier
//! character (it is not in the parser's disallowed-ident set), so relationship
//! nodes are written bare as `@sub` / `@ref` / `@pipe`. The validator also
//! accepts the unprefixed spellings `sub` / `ref` / `pipe` on read.
//!
//! Editing is lossless: the original `KdlDocument` AST (formatting,
//! comments, unknown `extensions`) is retained and only the addressed
//! nodes are modified. The document is never round-tripped through a
//! Rust struct.

use hsht_core::{
    Error, HshtDocument, LayerId, NodeId, Preview, Relationship, RelationshipId, RelationshipKind,
    Result, parse_node_urn,
};
use kdl::{KdlDocument, KdlEntry, KdlNode, KdlValue};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::str::FromStr;

fn err(msg: impl Into<String>) -> Error {
    Error::InvalidBody(msg.into())
}

// ---------------------------------------------------------------- types

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerMember {
    pub id: LayerId,
    pub role: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub uri: String,
    pub media: Option<String>,
    pub role: Option<String>,
    pub size: Option<i64>,
}

/// The Core-schema view extracted from a document. Unknown extensions are
/// not represented here; they live in the retained AST (`CoreDocument`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ValidatedDocument {
    pub id: NodeId,
    pub type_name: String,
    pub name: Option<String>,
    pub layers: Vec<LayerMember>,
    pub relationships: Vec<Relationship>,
    pub assets: Vec<Asset>,
}

// ---------------------------------------------------------------- document

/// A parsed KDL body with its original formatting preserved.
#[derive(Clone, Debug, PartialEq)]
pub struct CoreDocument {
    doc: KdlDocument,
}

impl CoreDocument {
    pub fn parse_body(text: &str) -> Result<Self> {
        let doc = KdlDocument::parse_v2(text).map_err(|e| err(format!("KDL parse error: {e}")))?;
        Ok(Self { doc })
    }

    pub fn from_container(container: &HshtDocument) -> Result<Self> {
        Self::parse_body(container.body_text()?)
    }

    pub fn document(&self) -> &KdlDocument {
        &self.doc
    }

    pub fn document_mut(&mut self) -> &mut KdlDocument {
        &mut self.doc
    }

    pub fn to_body_string(&self) -> String {
        self.doc.to_string()
    }

    pub fn validate(&self) -> Result<ValidatedDocument> {
        let nodes = self.doc.nodes();
        if nodes.len() != 1 {
            return Err(err(format!(
                "expected exactly one top-level `hsht` node, found {}",
                nodes.len()
            )));
        }
        let root = &nodes[0];
        if root.name().value() != "hsht" {
            return Err(err(format!(
                "top-level node must be `hsht`, found `{}`",
                root.name().value()
            )));
        }
        check_dup_props(root, "hsht")?;
        let empty: &[KdlNode] = &[];
        let children: &[KdlNode] = root.children().map(|d| d.nodes()).unwrap_or(empty);
        let mut meta: Option<&KdlNode> = None;
        let mut layers_node: Option<&KdlNode> = None;
        let mut rels_node: Option<&KdlNode> = None;
        let mut assets_node: Option<&KdlNode> = None;
        let mut seen_extensions = false;
        for child in children {
            match child.name().value() {
                "meta" => {
                    if meta.is_some() {
                        return Err(err("duplicate `meta` node"));
                    }
                    meta = Some(child);
                }
                "layers" => {
                    if layers_node.is_some() {
                        return Err(err("duplicate `layers` node"));
                    }
                    layers_node = Some(child);
                }
                "relationships" => {
                    if rels_node.is_some() {
                        return Err(err("duplicate `relationships` node"));
                    }
                    rels_node = Some(child);
                }
                "assets" => {
                    if assets_node.is_some() {
                        return Err(err("duplicate `assets` node"));
                    }
                    assets_node = Some(child);
                }
                "extensions" => {
                    if seen_extensions {
                        return Err(err("duplicate `extensions` node"));
                    }
                    seen_extensions = true;
                }
                other => {
                    return Err(err(format!(
                        "unknown Core child `{other}` of `hsht` (allowed: meta, layers, relationships, assets, extensions)"
                    )));
                }
            }
        }
        let meta = meta.ok_or_else(|| err("missing required `meta` node"))?;
        let (id, type_name, name) = extract_meta(meta)?;
        let layers = match layers_node {
            Some(n) => extract_layers(n)?,
            None => Vec::new(),
        };
        let relationships = match rels_node {
            Some(n) => extract_relationships(n)?,
            None => Vec::new(),
        };
        let assets = match assets_node {
            Some(n) => extract_assets(n)?,
            None => Vec::new(),
        };
        Ok(ValidatedDocument {
            id,
            type_name,
            name,
            layers,
            relationships,
            assets,
        })
    }

    pub fn set_meta_name(&mut self, name: &str) {
        set_meta_single(&mut self.doc, "name", name);
    }

    pub fn set_meta_type(&mut self, type_name: &str) {
        set_meta_single(&mut self.doc, "type", type_name);
    }
}

// ---------------------------------------------------------------- extraction

fn arg_values(node: &KdlNode) -> Vec<&KdlValue> {
    node.entries()
        .iter()
        .filter(|e| e.name().is_none())
        .map(|e| e.value())
        .collect()
}

fn prop_values<'a>(node: &'a KdlNode, key: &str) -> Vec<&'a KdlValue> {
    node.entries()
        .iter()
        .filter(|e| e.name().map(|n| n.value()) == Some(key))
        .map(|e| e.value())
        .collect()
}

fn check_dup_props(node: &KdlNode, ctx: &str) -> Result<()> {
    let mut seen: HashSet<&str> = HashSet::new();
    for e in node.entries() {
        if let Some(n) = e.name() {
            if !seen.insert(n.value()) {
                return Err(err(format!(
                    "duplicate property `{}` on {ctx} (Core properties are singletons)",
                    n.value()
                )));
            }
        }
    }
    Ok(())
}

fn single_string_arg(node: &KdlNode, ctx: &str) -> Result<String> {
    let args = arg_values(node);
    if args.len() != 1 {
        return Err(err(format!(
            "{ctx} must have exactly one argument, found {}",
            args.len()
        )));
    }
    args[0]
        .as_string()
        .map(str::to_owned)
        .ok_or_else(|| err(format!("{ctx} argument must be a string")))
}

fn opt_string_prop(node: &KdlNode, key: &str, ctx: &str) -> Result<Option<String>> {
    match prop_values(node, key).as_slice() {
        [] => Ok(None),
        [v] => v
            .as_string()
            .map(|s| Some(s.to_owned()))
            .ok_or_else(|| err(format!("property `{key}` on {ctx} must be a string"))),
        _ => Err(err(format!("duplicate property `{key}` on {ctx}"))),
    }
}

fn req_string_prop(node: &KdlNode, key: &str, ctx: &str) -> Result<String> {
    opt_string_prop(node, key, ctx)?
        .ok_or_else(|| err(format!("missing required property `{key}` on {ctx}")))
}

fn opt_int_prop(node: &KdlNode, key: &str, ctx: &str) -> Result<Option<i64>> {
    match prop_values(node, key).as_slice() {
        [] => Ok(None),
        [v] => {
            let n = v
                .as_integer()
                .ok_or_else(|| err(format!("property `{key}` on {ctx} must be an integer")))?;
            i64::try_from(n)
                .map(Some)
                .map_err(|_| err(format!("property `{key}` on {ctx} out of i64 range")))
        }
        _ => Err(err(format!("duplicate property `{key}` on {ctx}"))),
    }
}

fn children_of(node: &KdlNode) -> &[KdlNode] {
    node.children().map(|d| d.nodes()).unwrap_or(&[])
}

fn extract_meta(meta: &KdlNode) -> Result<(NodeId, String, Option<String>)> {
    check_dup_props(meta, "meta")?;
    let mut id: Option<NodeId> = None;
    let mut type_name: Option<String> = None;
    let mut name: Option<String> = None;
    for child in children_of(meta) {
        let ctx = format!("meta.{}", child.name().value());
        check_dup_props(child, &ctx)?;
        match child.name().value() {
            "id" => {
                if id.is_some() {
                    return Err(err("duplicate `meta.id`"));
                }
                let s = single_string_arg(child, "meta.id")?;
                let parsed = NodeId::from_str(&s)
                    .map_err(|_| err(format!("meta.id is not a valid UUID: {s}")))?;
                if !parsed.is_v7() {
                    return Err(err(format!(
                        "meta.id must be UUIDv7, got version nibble {}: {s}",
                        s.chars().nth(14).unwrap_or('?')
                    )));
                }
                id = Some(parsed);
            }
            "type" => {
                if type_name.is_some() {
                    return Err(err("duplicate `meta.type`"));
                }
                type_name = Some(single_string_arg(child, "meta.type")?);
            }
            "name" => {
                if name.is_some() {
                    return Err(err("duplicate `meta.name`"));
                }
                name = Some(single_string_arg(child, "meta.name")?);
            }
            _ => {}
        }
    }
    let id = id.ok_or_else(|| err("missing required `meta.id`"))?;
    let type_name = type_name.ok_or_else(|| err("missing required `meta.type`"))?;
    Ok((id, type_name, name))
}

fn extract_layers(node: &KdlNode) -> Result<Vec<LayerMember>> {
    check_dup_props(node, "layers")?;
    let mut out = Vec::new();
    for child in children_of(node) {
        if child.name().value() != "member" {
            return Err(err(format!(
                "unknown child `{}` of `layers` (allowed: member)",
                child.name().value()
            )));
        }
        check_dup_props(child, "layers.member")?;
        let s = single_string_arg(child, "layers.member")?;
        let id = LayerId::from_str(&s)
            .map_err(|_| err(format!("layers.member is not a valid UUID: {s}")))?;
        if !id.is_v7() {
            return Err(err(format!("layers.member must be UUIDv7: {s}")));
        }
        let role = opt_string_prop(child, "role", "layers.member")?;
        out.push(LayerMember { id, role });
    }
    Ok(out)
}

fn extract_relationships(node: &KdlNode) -> Result<Vec<Relationship>> {
    check_dup_props(node, "relationships")?;
    let mut out = Vec::new();
    for child in children_of(node) {
        let raw = child.name().value();
        let ctx = format!("relationships.{raw}");
        let kind = RelationshipKind::parse_token(raw).map_err(|_| {
            err(format!(
                "unknown relationship kind `{raw}` (allowed: @sub, @ref, @pipe)"
            ))
        })?;
        check_dup_props(child, &ctx)?;
        let id_s = req_string_prop(child, "id", &ctx)?;
        let id = RelationshipId::from_str(&id_s)
            .map_err(|_| err(format!("{ctx} id is not a valid UUID: {id_s}")))?;
        if !id.is_v7() {
            return Err(err(format!("{ctx} id must be UUIDv7: {id_s}")));
        }
        let target_s = req_string_prop(child, "target", &ctx)?;
        let target = parse_node_urn(&target_s).map_err(|_| {
            err(format!(
                "{ctx} target is not a valid hsht URN/UUID: {target_s}"
            ))
        })?;
        if !target.is_v7() {
            return Err(err(format!("{ctx} target must be UUIDv7: {target_s}")));
        }
        out.push(Relationship {
            id,
            kind,
            target,
            raw_target: target_s,
            trigger: opt_string_prop(child, "trigger", &ctx)?,
            selector: opt_string_prop(child, "select", &ctx)?,
            event: opt_string_prop(child, "event", &ctx)?,
            order: opt_int_prop(child, "order", &ctx)?,
        });
    }
    Ok(out)
}

fn extract_assets(node: &KdlNode) -> Result<Vec<Asset>> {
    check_dup_props(node, "assets")?;
    let mut out = Vec::new();
    for child in children_of(node) {
        if child.name().value() != "asset" {
            return Err(err(format!(
                "unknown child `{}` of `assets` (allowed: asset)",
                child.name().value()
            )));
        }
        check_dup_props(child, "assets.asset")?;
        let name = single_string_arg(child, "assets.asset")?;
        out.push(Asset {
            name,
            uri: req_string_prop(child, "uri", "assets.asset")?,
            media: opt_string_prop(child, "media", "assets.asset")?,
            role: opt_string_prop(child, "role", "assets.asset")?,
            size: opt_int_prop(child, "size", "assets.asset")?,
        });
    }
    Ok(out)
}

fn set_meta_single(doc: &mut KdlDocument, field: &str, value: &str) {
    let Some(root) = doc.nodes_mut().first_mut() else {
        return;
    };
    let children = root.ensure_children();
    let meta = children
        .nodes_mut()
        .iter_mut()
        .find(|n| n.name().value() == "meta");
    let Some(meta) = meta else { return };
    let meta_children = meta.ensure_children();
    if let Some(node) = meta_children
        .nodes_mut()
        .iter_mut()
        .find(|n| n.name().value() == field)
    {
        if let Some(entry) = node.entries_mut().iter_mut().find(|e| e.name().is_none()) {
            entry.set_value(KdlValue::String(value.to_owned()));
            return;
        }
        node.entries_mut()
            .push(KdlEntry::new(KdlValue::String(value.to_owned())));
        return;
    }
    let mut node = KdlNode::new(field);
    node.entries_mut()
        .push(KdlEntry::new(KdlValue::String(value.to_owned())));
    meta_children.nodes_mut().push(node);
}

// ---------------------------------------------------------------- builders

fn kdl_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn minimal_document(id: &NodeId, name: &str, type_name: &str) -> CoreDocument {
    let text = format!(
        "hsht {{\n    meta {{\n        id {}\n        type {}\n        name {}\n    }}\n}}\n",
        kdl_escape(&id.to_string()),
        kdl_escape(type_name),
        kdl_escape(name),
    );
    CoreDocument::parse_body(&text).expect("builder produces valid KDL")
}

pub fn render_document(
    id: &NodeId,
    type_name: &str,
    name: Option<&str>,
    layers: &[LayerMember],
    relationships: &[Relationship],
    assets: &[Asset],
) -> Result<CoreDocument> {
    let mut s = String::from("hsht {\n    meta {\n");
    s.push_str(&format!("        id {}\n", kdl_escape(&id.to_string())));
    s.push_str(&format!("        type {}\n", kdl_escape(type_name)));
    if let Some(name) = name {
        s.push_str(&format!("        name {}\n", kdl_escape(name)));
    }
    s.push_str("    }\n");
    if !layers.is_empty() {
        s.push_str("    layers {\n");
        for m in layers {
            s.push_str(&format!("        member {}", kdl_escape(&m.id.to_string())));
            if let Some(role) = &m.role {
                s.push_str(&format!(" role={}", kdl_escape(role)));
            }
            s.push('\n');
        }
        s.push_str("    }\n");
    }
    if !relationships.is_empty() {
        s.push_str("    relationships {\n");
        for r in relationships {
            s.push_str(&format!(
                "        {} id={} target={}",
                r.kind.as_str(),
                kdl_escape(&r.id.to_string()),
                kdl_escape(&r.raw_target)
            ));
            if let Some(v) = &r.trigger {
                s.push_str(&format!(" trigger={}", kdl_escape(v)));
            }
            if let Some(v) = &r.selector {
                s.push_str(&format!(" select={}", kdl_escape(v)));
            }
            if let Some(v) = &r.event {
                s.push_str(&format!(" event={}", kdl_escape(v)));
            }
            if let Some(v) = r.order {
                s.push_str(&format!(" order={v}"));
            }
            s.push('\n');
        }
        s.push_str("    }\n");
    }
    if !assets.is_empty() {
        s.push_str("    assets {\n");
        for a in assets {
            s.push_str(&format!(
                "        asset {} uri={}",
                kdl_escape(&a.name),
                kdl_escape(&a.uri)
            ));
            if let Some(v) = &a.media {
                s.push_str(&format!(" media={}", kdl_escape(v)));
            }
            if let Some(v) = &a.role {
                s.push_str(&format!(" role={}", kdl_escape(v)));
            }
            if let Some(v) = a.size {
                s.push_str(&format!(" size={v}"));
            }
            s.push('\n');
        }
        s.push_str("    }\n");
    }
    s.push_str("}\n");
    CoreDocument::parse_body(&s)
}

pub fn preview_from(v: &ValidatedDocument) -> Preview {
    let slug = v.name.as_deref().unwrap_or("");
    let mut p = Preview::default().with_slug(slug);
    p.asset_count = u16::try_from(v.assets.len()).unwrap_or(u16::MAX);
    p.relationship_count = u16::try_from(v.relationships.len()).unwrap_or(u16::MAX);
    p
}

/// Header layer routing fingerprint convention: derived from the FIRST
/// declared layer member, or 0 when the document declares no layers.
pub fn primary_layer_fingerprint(v: &ValidatedDocument) -> u64 {
    match v.layers.first() {
        Some(m) => hsht_core::LayerFingerprint::derive(&m.id).0,
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    const SPEC_EXAMPLE: &str = r#"hsht {
    meta {
        id "01900000-0000-7000-8000-000000000001"
        type "hsht.core.entity@1"
        name "Example Node"
    }
    layers {
        member "01900000-0000-7000-8000-000000000010" role="primary"
    }
    relationships {
        @sub id="01900000-0000-7000-8000-000000000021" target="urn:hsht:01900000-0000-7000-8000-000000000002" trigger="start" order=10
        @ref id="01900000-0000-7000-8000-000000000022" target="urn:hsht:01900000-0000-7000-8000-000000000002" select="port:result"
        @pipe id="01900000-0000-7000-8000-000000000023" target="urn:hsht:01900000-0000-7000-8000-000000000002" event="changed"
    }
    assets {
        asset "icon" uri="workspace://assets/icon.png" media="image/png" role="preview" size=12480
    }
    extensions {
        vendor.example {
            custom_field 123
        }
    }
}
"#;

    #[test]
    fn spec_example_validates_and_keeps_parallel_edges() {
        let doc = CoreDocument::parse_body(SPEC_EXAMPLE).unwrap();
        let v = doc.validate().unwrap();
        assert_eq!(v.id.to_string(), "01900000-0000-7000-8000-000000000001");
        assert_eq!(v.type_name, "hsht.core.entity@1");
        assert_eq!(v.name.as_deref(), Some("Example Node"));
        assert_eq!(v.layers.len(), 1);
        assert_eq!(
            v.relationships.len(),
            3,
            "parallel edges to same target preserved"
        );
        assert_eq!(v.relationships[0].kind, RelationshipKind::Sub);
        assert_eq!(v.relationships[0].order, Some(10));
        assert_eq!(v.relationships[1].selector.as_deref(), Some("port:result"));
        assert_eq!(v.assets.len(), 1);
        assert_eq!(v.assets[0].size, Some(12480));
    }

    #[test]
    fn duplicate_singleton_property_rejected() {
        let bad = SPEC_EXAMPLE.replace("trigger=\"start\"", "trigger=\"start\" trigger=\"again\"");
        let doc = CoreDocument::parse_body(&bad).unwrap();
        assert!(doc.validate().is_err());
    }

    #[test]
    fn missing_meta_id_rejected() {
        let bad = "hsht {\n meta {\n  type \"hsht.core.entity@1\"\n }\n}\n";
        let doc = CoreDocument::parse_body(bad).unwrap();
        assert!(doc.validate().is_err());
    }

    #[test]
    fn lossless_edit_preserves_extensions_and_comments() {
        let src = format!(
            "// keep this comment\n{}",
            SPEC_EXAMPLE.replace("custom_field 123", "custom_field    123")
        );
        let mut doc = CoreDocument::parse_body(&src).unwrap();
        doc.set_meta_name("Renamed");
        let out = doc.to_body_string();
        assert!(out.contains("// keep this comment"), "comment lost:\n{out}");
        assert!(out.contains("vendor.example"), "extension lost:\n{out}");
        assert!(
            out.contains("custom_field    123"),
            "extension formatting lost:\n{out}"
        );
        assert_eq!(doc.validate().unwrap().name.as_deref(), Some("Renamed"));
    }

    #[test]
    fn builder_roundtrip() {
        let id = NodeId::from_str("01900000-0000-7000-8000-0000000000aa").unwrap();
        let doc = minimal_document(&id, "Minimal", "hsht.core.entity@1");
        let v = doc.validate().unwrap();
        assert_eq!(v.id, id);
        assert_eq!(v.name.as_deref(), Some("Minimal"));
        assert!(v.relationships.is_empty());
    }

    #[test]
    fn render_document_roundtrip() {
        let id = NodeId::new_v7();
        let target = NodeId::new_v7();
        let rels = vec![Relationship::new(RelationshipKind::Ref, target)];
        let doc = render_document(&id, "hsht.core.entity@1", Some("R"), &[], &rels, &[]).unwrap();
        let v = doc.validate().unwrap();
        assert_eq!(v.relationships.len(), 1);
        assert_eq!(v.relationships[0].target, target);
        let p = preview_from(&v);
        assert_eq!(p.relationship_count, 1);
        assert_eq!(p.slug(), "R");
    }

    #[test]
    fn unprefixed_kind_spelling_accepted() {
        let src = SPEC_EXAMPLE.replace("@sub", "sub");
        let doc = CoreDocument::parse_body(&src).unwrap();
        assert_eq!(
            doc.validate().unwrap().relationships[0].kind,
            RelationshipKind::Sub
        );
    }
}
