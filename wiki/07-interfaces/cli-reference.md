# CLI: справочник команд

Бинарник `hsht` (крейт `hsht-cli`). Глобальный флаг `--json` доступен у всех команд. Команды над одиночными файлами работают без индекса и федерации; корневые операции (`--root`, по умолчанию `.`) строят федерацию из корня и сохранённых маунтов.

Exit codes: `0` — успех; `1` — ошибка выполнения или (для `validate`) хотя бы один невалидный файл.

## Файловые команды

| Команда | Что делает |
|---|---|
| `hsht init <path> [--name N] [--type T] [--id UUID]` | Создаёт минимальный документ (meta id/type/name), атомарно пишет `.hsht`. Без `--id` генерирует UUIDv7; `--type` по умолчанию `hsht.core.entity@1` |
| `hsht import <body.kdl> <out.hsht>` | Импортирует сырое KDL-тело (парсинг + валидация + preview/фингерпринты) в контейнер |
| `hsht validate <path...>` | Валидирует файлы; директория — все `.hsht` под ней рекурсивно. Дополнительно к Core-валидации сверяет header node/layer fingerprint с телом. Exit 1 при любом невалидном |
| `hsht inspect <path>` | Только префикс: header + preview (Stage A), тело не читается |
| `hsht show <path>` | Валидированный Core-обзор: id, urn, type, name, layers, relationships, assets |
| `hsht export <path>` | Печатает сырое KDL-тело как есть |

## Корневые команды

| Команда | Что делает |
|---|---|
| `hsht resolve <urn> --root <dir>` | Разрешение идентичности по федерации корня (+ сохранённые маунты): статус RESOLVED/UNRESOLVED/AMBIGUOUS + handles |
| `hsht index build --root <dir>` | Сканирует дерево, пишет `.hsht-cache/{catalog,graph}.json`, печатает число узлов/ошибок |
| `hsht index status --root <dir>` | Загружает кэш и сравнивает с текущим деревом: indexed/current/stale, added/changed/removed |
| `hsht graph traverse <urn> --root <dir> [--depth N] [--limit N] [--relations sub,ref,pipe]` | BFS-обход (direction Both): узлы, рёбра, `complete`, `truncated`. Дефолты: depth 4, limit 500 |
| `hsht graph incoming <urn> --root <dir> [--kind sub\|ref\|pipe]` | Входящие рёбра + флаг `complete` (reverse completeness) |
| `hsht graph outgoing <urn> --root <dir> [--kind ...]` | Исходящие рёбра |
| `hsht mount add <id> <path> --root <dir>` | Сохраняет маунт в `<root>/.hsht-cache/mounts.json` (живёт между вызовами) |
| `hsht mount list --root <dir>` | Список сохранённых маунтов |
| `hsht doctor --root <dir>` | Диагностика: число узлов, scan-ошибки, конфликты идентичности, reverse completeness, stale ли индекс |

## Примеры

```bash
hsht init node.hsht --name "My Node"
hsht import body.kdl node.hsht
hsht validate node.hsht            # или: hsht validate .
hsht inspect node.hsht             # быстрый взгляд без тела
hsht --json show node.hsht
hsht mount add shared D:/Shared/Assets --root .
hsht index build --root .
hsht graph traverse urn:hsht:01900000-0000-7000-8000-000000000001 --root . --depth 3 --limit 200
hsht graph incoming urn:hsht:01900000-0000-7000-8000-000000000001 --root . --json
hsht doctor --root .
```

Запуск MCP-сервера: `hsht-mcp --root <dir>` (отдельный бинарь, см. [MCP](mcp-tools.md)).
