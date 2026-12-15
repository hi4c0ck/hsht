# Pee embedding: архитектура, изоляция, композиция, готовность к агентам

Как устроен слой learned-routing (`hsht-pwe`) внутри проекта: где живёт, насколько изолирован, с чем компонуется и что готов дать агентам сегодня. Модель и динамика весов — [pee-embedding.md](pee-embedding.md); замеры — `benchmarks/results-*.md`.

## Структура крейта

Один крейт `crates/hsht-pwe`: `src/lib.rs` (вся библиотека) + четыре bench-примера в `examples/` (`pee_bench` — механика масштаба, `routing_compare` — стратегии/пер-категории/GZ/real-embed, `burst_bench` — флуды и регулятор, `dynamics_sim` — установившийся режим масс).

Секции `lib.rs` по потоку холодного пути: трейт `Embedder` + `HashEmbedder` (детерминированный лексический стаб) → subtree-digest'ы (рекурсивный BLAKE3-ключ поддерева, инкрементальный пересчёт) → массы весов (`EdgeWeight{m,p,bonus}`, `LearnParams` в снапшоте) → события (`RouteEventDraft`/`record_event`) → apply (forgiveness-пул, регулятор трафика, публикация поколений, compaction в архив) → route (beam по глубине, дискриминативная релевантность, exp-LUT, margin/uncertainty).

Зависимости — только вниз: `hsht-core` (NodeId, kinds), `hsht-graph` (CSR-граф), `hsht-index` (Catalog/Index, якорь cache_dir), serde/blake3. Опционально и только для бенча: `ort` под feature `real-embed` (в обычную сборку библиотеки не линкуется).

## Изоляция (три уровня)

| Уровень | Что изолировано | Проверка |
|---|---|---|
| Формат | 0 байт изменений: ни одного коммита в `crates/hsht-core`, `spec/`, `schemas/` за всю работу над слоем; format-compat пины зелёные | `git log 8dc99a1..HEAD -- crates/hsht-core spec schemas` пуст |
| Код | Крейт автономен. Единственные потребители — `hsht-cli`/`hsht-mcp` (по одному `workspace = true` + command arms). Удаление слоя = правка этих двух мест; ядро и формат не страдают | Cargo.toml обоих бинарников |
| Рантайм | Всё состояние — sidecar `<cache_dir>/pwe/`: `weights.json` (+ `weights.prev.json`), `events.jsonl`, `events.archive.jsonl`, `expectations.json`. Снёс директорию → статическая floor-модель (uniform priors). Документы `.hsht` не пишутся никогда | константы `PWE_DIR`/`*_FILE` |

## Композиция с остальной системой

- **Вниз (вход):** `refresh_digests(&Index, &dyn Embedder)` потребляет каталог+граф индекса; `route(&Graph, …)` ходит по CSR-снапшоту. PWE ничего не знает про источники документа — только про готовый индекс.
- **Шов моделей:** трейт `Embedder: Send + Sync` в библиотеке. Стаб — в библиотеке; настоящий ONNX MiniLM живёт только в bench-примере под feature. Прод-провайдер = будущая реализация трейта (в плагине или lib-feature); сегодня CLI/MCP конструируют `HashEmbedder::default()` — точка свопа одна на бинарник.
- **Вверх (потребители):** CLI (`hsht route`, `hsht pwe record|apply`), MCP (`hsht_route`), воркспейс-плагин (прямой API крейта — запланированный основной потребитель).
- **Не компонуется пока:** mounts/федерация (веса через границу маунта не определены: route работает внутри одного индекса); profile-крейт для `extensions`-семантики (expectation-правила сегодня — sidecar `expectations.json`, не документ; формат это разрешает, core их не интерпретирует).

## Рантайм и поколения

- Публикация — поколения снапшота с retention=2 (current + prev, fallback при битом current). `RouteResult` несёт `generation` и пин модели (`model_id`) — агент видит, когда маршрут протух после apply.
- Hot path (`route`) — read-only над снапшотом; запись только через события + apply (single-writer). Применённые события компактится в append-only архив; hot-лог ограничен событиями между apply.
- Digest CAS: ключ поддерева — рекурсивный BLAKE3 (собственный fingerprint + отсортированные ключи детей); refresh пересчитывает только изменившиеся цепочки; циклы `@sub` рвутся детерминированно.

## Готовность к агентам

**Даёт сегодня:**
- MCP `hsht_route(urn, query, depth?, beam?)` → путь, `path_score` (geometric mean), hop-скоры с margin, флаги `complete/saturating/uncertain/unmatched`, пин поколения и модели.
- MCP полный контур обучения: `hsht_record_event(from, to, eval, source, query?)` → seq; `hsht_pwe_apply()` → ApplyReport (applied/generation). Агент проходит route → outcome → record → apply → route новой генерации, не покидая MCP.
- CLI: `hsht route`, `hsht pwe record` (seq в ответе), `hsht pwe apply` (ApplyReport: applied/generation).
- События с tier'ами происхождения: user (1.0) > outcome (0.7) > agent (0.25) — самооценка агента намеренно слаба против self-confirmation (аудит B3); регулятор на apply дополнительно режет флуды.
- Неуверенность — штатный режим: `uncertain`-флаги по хопам и no-match стоп вместо выдуманной уверенности; агент получает кандидатов с уверенностями.

**Честные пробелы:**
- MCP record — однохоповые события (`from`→`to` за вызов; CLI — так же); мульти-хоп события одним вызовом — только прямой API крейта.
- Дефолтный эмбеддер бинарников — лексический стаб; семантика только в бенче (`--features real-embed`).
- Single-writer: мультипроцессные писатели лога не поддержаны.
- Retention поколений = 2 файла (нет multi-generation store для долгоживущих читателей).
- JSON-снапшот на 100k+ узлов (бинарный формат — deferred, тот же пункт, что SQLite у индекса); retention архива событий — политика деплоймента.
