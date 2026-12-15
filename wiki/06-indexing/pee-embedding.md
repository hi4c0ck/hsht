# Pee embedding: learned routing (hsht-pwe)

Stage 1 реализации дизайна из [сравнения с GraphRAG Zero](../10-roadmap/graphrag-zero-comparison.md) §6–§7. Формат `.hsht` не меняется ни на байт: весь слой — sidecar поверх статической модели. Удаление sidecar-директории возвращает чистую статическую модель — это инвариант, а не опция.

## Раскладка

```
<root>/.hsht-cache/pwe/
    weights.json       # текущий снапшот (generation N): digests + weights + samples
    weights.prev.json  # предыдущая generation (retention + fallback при битом current)
    events.jsonl       # append-only лог событий cold path
    expectations.json  # опционально: правила-множители (правится руками)
```

## Модель

- **Digest узла** — эмбеддинг собственного текста (catalog `name` + `type`), ключ `(NodeId, content_fingerprint)`. Fingerprint берётся из каталога индекса, поэтому пересчёт digest'ов — только изменившихся тел (та же reconciliation, что у индекса). Digest — routing hint, не identity: идентичность остаётся UUIDv7 в документе, а fingerprint — только ключ кэша.
- **Weights** — таблица на узел по его `@sub`-детям, локально нормирована (Σ=1 по детям). Глобальной нормировки нет принципиально: маршрутизация локальна по хопам, каждый узел — независимый локальный learner.
- **Скоринг хопа**: `prior × (1 + disc) × multiplier`, где `disc = sim(q, digest_c) − mean_siblings(sim)` — дискриминативная релевантность (у корня абсолютные sim'ы всех детей похожи; сигналом является контраст между братьями). Поиск — beam по глубине (пути разной глубины напрямую не сравниваются), победитель — по geometric mean хоп-скоров. Если все дети ниже `no_match_eps` — ветка останавливается как `unmatched`, а не блуждает по prior'ам.
- **События (cold path)**: `(seq, ts, query, hops[], eval ∈ [-1,1], source)`. Тиры источника масштабируют learning rate: `user=1.0`, `outcome=0.7`, `agent=0.25` — agent-acceptance намеренно слаб (защита от self-confirmation loop, аудит §7.1.3). Применение: multiplicative update выбранного ребра + forgetting к uniform seed (λ=0.01) + локальная перенормировка; публикация — ротация в prev + atomic write, `generation++`. Hot path (`route`) читает зафиксированную generation и эхоит её в результате.
- **Expectations** — sidecar-конфиг: правило `{node, term, child, factor}` умножает prior ребра, когда term присутствует в запросе **токеном** (не подстрокой: "prod" не срабатывает внутри "product"). Stage 1 — минимальный вариант без документов: seed равномерный, множители только из sidecar-конфига.

## API

- `PweStore::open(cache_dir)`, `refresh_digests(index, embedder)`, `route(graph, start, query, embedder, opts) -> RouteResult`, `record_event(draft) -> seq`, `apply_pending() -> ApplyReport`.
- `Embedder` trait. `HashEmbedder` — детерминированный лексический stub (BLAKE3-хеш токенов в бакеты, dim 256 по умолчанию, model_id пинится в каждом digest'е). Механика реальна, семантическое качество — нет: настоящая модель подключается тем же трейтом.
- CLI: `hsht route <urn> "<query>" [--root .] [--depth N --beam N]`, `hsht pwe record --from <urn> --to <urn> --eval 1 --source user|outcome|agent`, `hsht pwe apply`.
- MCP: инструмент `hsht_route {urn, query, depth?, beam?}`.

## Честные ограничения stage 1

- **Stub-эмбеддер**: чисел про семантику нет, только про механику (см. [замеры `results-pwe-0.2.0.md`](../../../benchmarks/results-pwe-0.2.0.md)): hot path ок (7 мс на 100k узлов), cold path упирается в JSON-снапшот — 349 МБ на 100k узлов, предсказанная аудитом (§7.2 сравнения) стена; бинарный формат снапшота — тот же отложенный пункт, что SQLite у индекса. Плюс digest'ы и weights в одном файле при том, что weights — ценное состояние, а digest'ы пересобираемы: разделение — очевидный stage-2 фикс.
- Digest только собственного текста узла. Subtree-агрегаты — stage 2 (нужны канонические CAS-ключи поддерева, зеркало ordinal-детерминизма каталога).
- Event log single-writer: seq = число строк, запись платит O(n) чтений (длинная сессия — O(n²)). Полноценная event-sourcing модель — stage 2.
- Retention = ровно 2 файла (current + prev) и fallback при битом current. Полная многопоколенческая публикация с удержанием для читателей — общий roadmap-пункт индекса (аудит §7.1.1).
- Маршрутизация внутри одного индекса; через маунты веса не определены (решение отложено, аудит §7.2).
- Нет evaluation harness в стиле BenchmarkQED: метрик качества retrieved context пока нет, только механика маршрутизации.

## Сравнение с другими подходами (бенч)

`crates/hsht-pwe/examples/routing_compare.rs` сравнивает на синтетическом корпусе с ground truth по построению: flat vector top-k, статичный BFS, pee без обучения (C) и pee после cold-path обучения в двух режимах (D+ positive-only, D± on-policy с фидбэком). Замеры и честный разбор — [`benchmarks/results-routing-compare-0.2.0.md`](../../../benchmarks/results-routing-compare-0.2.0.md). Главный вывод: маршрутизация без обучения (C) бьёт flat по R/P и латентности, а обучение в текущей калибровке (α=0.10, λ=0.01) **вредит** — коллапсирует в majority-аттрактор даже с on-policy фидбэком; до перес калибровки и exploration-бонуса дефолт — uniform priors.
