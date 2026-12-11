# Синтетические тесты

Юнит-тесты проверяют контракты по одному. Синтетические сьюты проверяют **поведение на объёме и на случайных последовательностях** — то, где движок может молча разойтись с наивной моделью или деградировать.

## Карта сьютов

| Сьют | Где | Что доказывает |
|---|---|---|
| Контейнерная синтетика | `crates/hsht-core/tests/synthetic_container.rs` | 1500 документов: атомарная запись, Stage-A префикс-скан (фингерпринт == derive(id) для каждого), полное чтение с CRC, детект порчи header и body по отдельности, усечённый файл → ошибка без паники |
| Граф vs наивная модель | `crates/hsht-graph/tests/synthetic.rs` | Детерминированный LCG-граф сверяется с наивной моделью по исходящим/входящим для всех узлов; множество посещённых traversal == наивный BFS; дистанции shortest_path == BFS-дистанциям |
| Графовый perf-пример | `crates/hsht-graph/examples/synthetic.rs` | Замеры generation / CSR-build / lookup×1000 / hub-запросов / traversal на размерах до 1M узлов; печать машинно-читаемых строк (`gen_ms=…` и т.д.) |
| Сценарии федерации | `crates/hsht-federation/tests/scenarios.rs` | Цепочка через 3 маунта; отсутствующая цель → UNRESOLVED + incomplete; `remove_mount` отключает подграф; `rescan` подхватывает новые файлы; реплика резолвится, CAS находит оба handles |
| Property delta-vs-rebuild | внутри `hsht-graph` (unit) | 2500 случайных upsert/remove операций (LCG, пул 40 узлов): outgoing/incoming/resolve сверяются с моделью и свежим rebuild после каждого батча и после `compact()` |
| Индекс: build/load/reconcile | внутри `hsht-index` (unit) | Build → load из кэша даёт тот же граф; мутация файла детектируется `status().stale`, `reconcile()` чинит |
| CLI end-to-end | `crates/hsht-cli/tests/e2e.rs` | Настоящий бинарь: validate/show/index/graph/resolve/init/export по документам с реальными отношениями (входящие непусты, traversal complete) |

## Как запускать

```bash
cargo test --workspace
cargo test -p hsht-graph --test synthetic
cargo run --release -p hsht-graph --example synthetic -- --nodes 100000 --edges-per-node 10
cargo test -p hsht-core --test synthetic_container -- --nocapture   # с таймингами
```

## Принципы синтетики HSHT

- **Детерминизм:** все генераторы — LCG с фиксированным seed; падение воспроизводимо одной командой, «плавающие» тесты запрещены.
- **Наивная модель как оракул:** граф сверяется не с самим собой, а с независимой простой моделью (списки adjacency в тесте) и с rebuild с нуля.
- **Тайминги — публикация, не ассерты:** perf-пример печатает цифры; жёсткие time-assert'ы в тестах не используются (они флапают на чужих машинах). Единственные временные проверки — что большие операции завершаются (suite не висит).
- **Объём растёт с релизами:** целевые профили плана — Small 10k/1M, Medium 100k/10M, Dense 100k/30M, Large 1M/100M (узлы/связи). Текущий perf-пример параметризован `--nodes/--edges-per-node/--seed`, покрытие профилей — в [результатах](performance-results.md).
