# Rust API: тур по публичным интерфейсам

Все сигнатуры ниже — фактические публичные API крейтов версии 0.1.0/0.2.0. Полный список — doc-комментарии в исходниках (`cargo doc --open`).

## Создать документ

```rust
use hsht_core::{HshtDocument, NodeFingerprint, Relationship, RelationshipKind};
use hsht_kdl::{preview_from, primary_layer_fingerprint, render_document};

let target = some_node_id;
let rels = vec![Relationship::new(RelationshipKind::Ref, target)];
let core = render_document(
    &id, "hsht.core.entity@1", Some("My Node"),
    &[],          // layers: Vec<LayerMember>
    &rels,        // relationships
    &[],          // assets: Vec<Asset>
)?;
let validated = core.validate()?;
let doc = HshtDocument::new(
    core.to_body_string().into_bytes(),
    preview_from(&validated),
    NodeFingerprint::derive(&id).0,
    primary_layer_fingerprint(&validated),
);
doc.write_file_atomic("node.hsht")?;   // temp + fsync + verify + rename
```

Минимальный документ без связей: `hsht_kdl::minimal_document(&id, name, type_name)`.

## Прочитать и провалидировать

```rust
let container = HshtDocument::read_file("node.hsht")?;          // CRC-проверки внутри
let core = hsht_kdl::CoreDocument::from_container(&container)?;
let v = core.validate()?;                                        // Core-схема
assert_eq!(container.header.node_fingerprint,
           NodeFingerprint::derive(&v.id).0);                    // сверка префикса с телом (как в CLI)

// Только префикс (Stage A):
let (header, preview) = HshtDocument::read_prefix_from(&mut file)?;
```

Lossless-правка одного поля (комментарии/extensions не теряются):

```rust
let mut core = hsht_kdl::CoreDocument::parse_body(&text)?;
core.set_meta_name("Renamed");
let new_body = core.to_body_string();
```

## Построить граф и ходить по нему

```rust
use hsht_graph::{Declarations, Graph, TraversalOptions, Direction};

let mut decls = Declarations::new();
for doc in documents {                       // Vec<ValidatedDocument>
    decls.nodes.push(doc.id);
    decls.outgoing.push((doc.id, doc.relationships));
}
let mut graph = Graph::from_declarations(&decls);

let out = graph.get_outgoing(id, None);      // все kinds
let inc = graph.get_incoming(id, Some(RelationshipKind::Ref));

let mut opts = TraversalOptions::new();
opts.direction = Direction::Both;
opts.max_depth = 3;
let res = graph.traverse(id, &opts);         // res.complete / res.truncated — читать обязательно

graph.upsert_outgoing(id, &new_rels)?;       // delta без перестройки
graph.compact();                             // пересобрать CSR из эффективного состояния
```

## Resolver и федерация

```rust
use hsht_federation::{Federation, Mount};
use hsht_resolver::{LocalSource, NodeSourceSync};

let src = LocalSource::new("main", root)?;
let lookup = src.lookup(id);                 // Resolved / Unresolved / Ambiguous

let mut fed = Federation::new();
fed.add_mount(Mount::new("main", "main", root_a)?);
fed.add_mount(Mount::new("shared", "Shared Assets", root_b)?);
let r = fed.resolve_global(id);              // статус + handles по всем маунтам
let (edges, complete) = fed.incoming_global(id, None);
fed.rescan()?;                               // подхватить изменения файлов
let conflicts = fed.conflicts();             // UUID с разным содержимым
```

## Персистентный индекс

```rust
use hsht_index::{default_cache_dir, Index};

let mut idx = Index::build(root, default_cache_dir(root))?;
let st = idx.status(root)?;                  // stale? added/changed/removed
idx.reconcile(root)?;                        // перестроить, если stale
let warm = Index::load(default_cache_dir(root))?;  // граф из кэша без скана дерева
```
