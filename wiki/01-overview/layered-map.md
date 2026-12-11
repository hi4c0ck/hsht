# Карта слоёв (крейты)

Cargo workspace, версия крейтов — workspace-версия (0.1.0 на момент v0.1.0; см. [политику версий](../10-roadmap/deferred-and-versioning.md)). Зависимости идут только вниз по таблице (источник → потребитель): обратных импортов нет, все крейты делят типы из `hsht-core`.

| Крейт | Ответственность | Ключевые публичные точки | Зависит от |
|---|---|---|---|
| `hsht-core` | Идентичность (UUIDv7-типы `NodeId`/`LayerId`/`RelationshipId`), бинарный контейнер HSHT (header/preview/body), фингерпринты BLAKE3, CRC32C, atomic writer | `HshtDocument::{read_file, read_from, read_prefix_from, write_file_atomic}`, `Header::{encode, decode, verify_body}`, `Preview`, `NodeFingerprint::derive`, `content_fingerprint`, `parse_node_urn` | — (лист) |
| `hsht-kdl` | Парсинг/сериализация KDL 2.0 (kdl 6.7.1), lossless-точка редактирования, эталонный Core-валидатор, билдеры документов | `CoreDocument::{parse_body, validate, set_meta_name, set_meta_type, to_body_string}`, `ValidatedDocument`, `render_document`, `minimal_document`, `preview_from`, `primary_layer_fingerprint` | hsht-core |
| `hsht-graph` | Directed multigraph: NodeCatalog, forward/reverse CSR, Delta overlay, traversal, shortest path | `GraphBuilder`, `GraphSnapshot`, `Graph::{get_outgoing, get_incoming, traverse, shortest_path, compact}`, `Declarations`, `TraversalOptions` | hsht-core |
| `hsht-resolver` | Адресация (URN/CAS/locator), `NodeSourceSync`, локальный файловый источник со сканом каталога | `Address::parse`, `LocalSource::{new, rescan, lookup, find_by_content}` (trait `NodeSourceSync`), `ResolveStatus`, `NodeHandle` | hsht-core, hsht-kdl, hsht-graph |
| `hsht-federation` | Маунты независимых источников, глобальное разрешение, cross-mount traversal, детект конфликтов идентичности | `Mount::new`, `Federation::{add_mount, remove_mount, rescan, resolve_global, resolve_content, traverse_global, incoming_global, conflicts, reverse_complete}` | hsht-core, hsht-resolver, hsht-graph |
| `hsht-index` | Персистентный кэш: каталог + графовый снапшот под `.hsht-cache/`, реконсиляция (`status`/`reconcile`) | `Index::{build, load, status, reconcile}`, `default_cache_dir` | hsht-core, hsht-kdl, hsht-graph, hsht-resolver |
| `hsht-cli` | Бинарник `hsht`: команды для файлов и корней, `--json` везде | `main.rs` (clap) | все библиотечные |
| `hsht-mcp` | Бинарник `hsht-mcp`: MCP-инструменты для агентов по STDIO | `main.rs` (JSON-RPC loop) | все библиотечные |

## Как читать код

- Формат и инварианты: `hsht-core` целиком (~750 строк с тестами) — половина правды о типе.
- Что валидно, а что нет: `hsht-kdl::CoreDocument::validate` и его тесты + фикстуры в `fixtures/`.
- Графовые гарантии порядка (почему delta == rebuild): doc-комментарии в начале `hsht-graph/src/lib.rs`.
- Поведение на конфликтах и неполноте: тесты `hsht-federation/tests/scenarios.rs` читаются как спецификация сценариев.
