# Resolver и федерация

Resolver отвечает на вопросы «где лежит сущность?» и «какие у неё связи по известным источникам?». Федерация собирает несколько независимых источников (маунтов) в одно логическое пространство идентичности — без слияния файлов.

## Адреса

`Address::parse` различает: Identity (`urn:hsht:<uuid>` или голый UUID), Content (`cas:blake3:<64 hex>`), Locator (`scheme://rest` — `file`, `https`, `package`…). `file://` — только место поиска; идентичностью он не становится никогда. Две первые категории — адреса стандарта; остальные интерпретирует конкретный resolver.

## NodeSourceSync и LocalSource

Контракт источника в 0.1.x — синхронный трейт (async-вариант плана отложен):

```rust
pub trait NodeSourceSync {
    fn source_id(&self) -> &str;
    fn lookup(&self, id: NodeId) -> LookupResult;
    fn read_document(&self, id: NodeId) -> Result<Option<HshtDocument>>;
    fn get_outgoing(&self, id: NodeId) -> Result<Vec<Relationship>>;
}
```

`LocalSource` — дерево `.hsht` файлов: `new(source_id, root)` сканирует рекурсивно (каталог `.hsht-cache/` пропускается), для каждого файла читает контейнер и валидирует Core; битые файлы не роняют скан — они накапливаются в `errors()` как `ScanError { path, message }`, валидные — в `entries()` (`SourceEntry`: path, id, content_fingerprint hex, type, name, relationship_count). `rescan()` перечитывает дерево с нуля. `validated_documents()` отдаёт все валидные документы для построения графа.

### Lookup: RESOLVED / UNRESOLVED / AMBIGUOUS

Статусов пять (`Resolved`, `Unresolved`, `Ambiguous`, `Stale`, `Unavailable`), но файловый источник в 0.1.x реально возвращает три первые — честно:

- **0 совпадений → UNRESOLVED.** Это не ошибка документа: сущность просто не найдена в этом источнике (пока).
- **Совпадения с одним различным content fingerprint → RESOLVED.** Несколько файлов с одинаковым UUID и одинаковым телом — **реплики**, все возвращаются handles.
- **Совпадения с ≥2 различными content fingerprint → AMBIGUOUS.** Никогда не «первый попавшийся»: вызывающий видит все handles и все различные дайджесты.

`read_document`/`get_outgoing` берут первое совпадение по каталогу: при AMBIGUOUS это поведение вызывающий обязан учитывать (сначала `lookup` и проверка статуса). `find_by_content(digest)` ищет по CAS-дайджесту тела — путь для `cas:blake3:` адресов.

## Федерация

`Mount { id, name, source }`; `Federation` держит маунты и **единый граф**, построенный из деклараций всех маунтов (`GraphBuilder` по всем `validated_documents()`). Это прагматичное упрощение плана (там — виртуальный граф с локальными индексами источников и переходами по `NodeHandle`): в 0.1.x логика та же — источники независимы, файлы не сливаются, — но CSR один на всю федерацию. Для больших федераций это станет бутылочным горлышком (см. [отложенное](../10-roadmap/deferred-and-versioning.md)); API (`resolve_global`, `traverse_global`) от формы хранения не зависит.

Ключевые операции:

- `resolve_global(id) -> GlobalResolution { status, handles }` — агрегация по маунтам: нет ни одного handle → UNRESOLVED; любой AMBIGUOUS внутри или >1 различных content fp глобально → AMBIGUOUS; иначе RESOLVED (реплики суммируются).
- `conflicts()` — все UUID с разным содержимым где-либо в федерации.
- `traverse_global(start, opts)` — обход по единому графу; переход между проектами происходит сам: рёбра на внешние узлы разрешились в те же NodeId.
- `incoming_global(id, kind) -> (edges, complete)`; `complete == reverse_complete()` (все маунты без scan-ошибок).
- `outgoing_global(id, kind)`.
- `add_mount` / `remove_mount` / `rescan()` — с перестройкой графа; `rescan` подбирает появившиеся/изменившиеся/исчезнувшие файлы во всех маунтах.

### Сценарии, которые обязаны работать (покрыты тестами `crates/hsht-federation/tests/scenarios.rs`)

1. Цель в другом маунте: A→B→C цепочка через три источника проходится целиком.
2. Цель отсутствует: resolve = UNRESOLVED, traversal честно incomplete, не ошибка.
3. Маунт отключили (`remove_mount`): его узлы становятся UNRESOLVED, граф перестроен.
4. Файл появился позже: `rescan()` подхватывает без пересоздания федерации.
5. Реплика в двух маунтах: RESOLVED с двумя handles, конфликтов нет; CAS-lookup находит оба.

## Что не должно попадать в `.hsht`

Пути маунтов, состояние файловой системы, записи SQLite, CSR-массивы, поколения кэша, события watcher'а — всё это принадлежит resolver/federation и индексу. В документе — только идентичность и декларации связей; среда решает, где они разрешаются.
