# MCP: инструменты для агентов

Бинарник `hsht-mcp` (крейт `hsht-mcp`) — навигационный сервер HSHT по протоколу MCP поверх STDIO. Принцип: агент не рекурсивно читает файлы сам, а спрашивает движок — «разреши», «покажи связи», «обойди». Большие документы агент получает отдельным точечным вызовом фрагмента.

## Транспорт (0.1.x)

- Запуск: `hsht-mcp --root <dir>` или env `HSHT_ROOT` (по умолчанию `.`).
- STDOUT зарезервирован под сообщения протокола, логи — только stderr.
- Реализация 0.1.x — минимальный собственный JSON-RPC 2.0 loop поверх stdio (initialize / ping / tools/list / tools/call), а не официальный SDK `rmcp`: это зафиксированное упрощение, поверхность инструментов от транспорта не зависит, миграция на rmcp запланирована (см. [roadmap](../10-roadmap/deferred-and-versioning.md)).
- Граф/федерация строятся из корня при старте; маунты подхватываются из `.hsht-cache/mounts.json`, как у CLI. Транспорт собственной логики индексирования не имеет: только вызовы библиотечных API.

## Инструменты

| Инструмент | Аргументы | Возвращает (JSON-текст в content) |
|---|---|---|
| `hsht_resolve` | `urn` | `{urn, status, handles[]}` — резолв по федерации |
| `hsht_inspect` | `urn` | header+preview+slug, mount, type/name, счётчики связей и ассетов; при unresolved — только статус |
| `hsht_read_fragment` | `urn`, `selector?` | Валидированный Core-обзор документа; селектор `port:<name>` фильтрует отношения по `select`, `asset:<name>` — ассеты по имени, `object:<uuid>` — отношения по id/цели |
| `hsht_traverse` | `urn`, `relations?[]`, `depth?`, `limit?` | `{start, nodes[], edges[], complete, truncated}` — BFS в обе стороны |
| `hsht_find_references` | `urn`, `kind?` | `{urn, edges[], complete}` — входящие связи и полнота обратного обзора |
| `hsht_index_status` | — | `IndexStatus` корня; если кэша нет — строит его |
| `hsht_list_mounts` | — | Маунты: id, name, root, число узлов и ошибок скана |
| `hsht_validate` | `urn?` | По узлу: `{urn, valid, id?/error?}`; без urn: скан всего корня `{valid, nodes, errors[]}` |

Ошибки инструментов возвращаются как MCP-result с `isError: true` и текстом ошибки в content, а не как protocol error; protocol error зарезервирован за неизвестными методами (`-32601`).

## Честные ограничения 0.1.x

- Нет курсорной пагинации: большие ответы ограничиваются только `limit` у traversal; остальные инструменты возвращают обзор, а не тело документа целиком (для этого — `hsht_read_fragment` с селектором).
- Нет cancellation и параллельных запросов поверх одного процесса: loop последовательный.
- Протокол пока не обещает курсорную пагинацию (поле `next_cursor` отсутствует) — не обещано до отдельного релиза с тестами на большие ответы.

## Типовой диалог агента

```
hsht_inspect(node_A)          → node_A → 35 relationships
hsht_traverse(node_A, relations=[sub,ref], depth=3, limit=100)
                              → 82 nodes, 127 relationships, 4 external, complete=true
hsht_read_fragment(node_B, selector="port:result")   → только нужные отношения B
```
