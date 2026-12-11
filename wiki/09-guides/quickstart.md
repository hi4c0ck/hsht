# Быстрый старт и сквозной пример

## Сборка

```bash
cargo build --workspace
cargo test --workspace
```

## Первый документ за минуту

```bash
hsht init my-node.hsht --name "My Node"
hsht validate my-node.hsht
hsht inspect my-node.hsht        # префикс без чтения тела
hsht --json show my-node.hsht
hsht export my-node.hsht         # сырое KDL-тело
```

Свой документ из KDL-текста: `hsht import body.kdl my-node.hsht` — импортирует с валидацией и генерацией префикса.

## Граф вокруг корня

```bash
mkdir proj && cd proj
hsht init a.hsht --name A --id 01900000-0000-7000-8000-000000000001
hsht init b.hsht --name B --id 01900000-0000-7000-8000-000000000002
hsht index build --root .
hsht graph outgoing urn:hsht:01900000-0000-7000-8000-000000000001 --root .
hsht graph traverse urn:hsht:01900000-0000-7000-8000-000000000001 --root . --depth 4
hsht resolve urn:hsht:01900000-0000-7000-8000-000000000002 --root .
hsht doctor --root .
```

Связи между документами задаются в телах (`@ref target="urn:hsht:..."`); минимальный `init` создаёт документ без отношений — для них используйте `import` с готовым телом или библиотечный `render_document` (см. [Rust API](../07-interfaces/rust-api.md)).

## Сквозной пример: два проекта (examples/cross-project)

В репозитории лежат сгенерированные пары «.kdl + .hsht»: `examples/cross-project/A/root.*` ссылается на `examples/cross-project/B/target.*`, а тот — на `detail.*`. Воспроизведение:

```bash
hsht index build --root examples/cross-project/A
hsht mount add proj-b ../B --root examples/cross-project/A   # путь относительно репозитория — подставьте свой
hsht graph traverse urn:hsht:01900000-0321-7000-8000-000000000321 --root examples/cross-project/A
```

Ключевой момент примера: документ A ссылается на узел проекта B по URN; traversal проходит границу маунтов, не трогая файлы B. Полный сценарий с тремя маунтами, отсутствующей целью, репликой и CAS — в тестах `crates/hsht-federation/tests/scenarios.rs`, они читаются как исполняемая документация.

## MCP одной строкой

```bash
hsht-mcp --root .        # STDIO; агент вызывает hsht_inspect / hsht_traverse / ...
```
