# HSHT — вики

**HSHT** — открытый кастомный тип документа `.hsht`: бинарный контейнер с быстрым префиксом (header + preview, 96 байт) и текстовым телом на KDL 2.0, идентичность на UUIDv7, навигация по направленному мультиграфу связей между документами. Тип существует сам по себе: его читают и используют без всякого плагина; плагины, CLI и MCP — потребители движка, а не его хозяева.

## Как читать

- **Новичок:** [Что такое HSHT](01-overview/what-is-hsht.md) → [Быстрый старт](09-guides/quickstart.md) → [Глоссарий](glossary.md).
- **Разработчик движка:** [Формат контейнера](02-format/container.md) → [Методология](03-methodology/blake3-and-fingerprints.md) → [Граф и CSR](04-engine/graph-model-and-csr.md) → [Конформность и тесты](08-conformance/fixtures-and-validation.md).
- **Автор плагина / интегратор:** [Resolver и федерация](05-resolution/resolver-and-federation.md) → [CLI](07-interfaces/cli-reference.md) → [MCP-инструменты](07-interfaces/mcp-tools.md) → [Rust API](07-interfaces/rust-api.md) → [Как писать профиль](09-guides/lossless-editing-and-profiles.md).

## Содержание

### 01 — Обзор
- [Что такое HSHT](01-overview/what-is-hsht.md)
- [Принципы](01-overview/principles.md)
- [Карта слоёв (крейты)](01-overview/layered-map.md)

### 02 — Формат файла
- [Контейнер: header, preview, body, ошибки и лимиты](02-format/container.md)
- [KDL Core-схема, отношения, адресация, расширения](02-format/kdl-core-schema.md)
- [Версии и совместимость](02-format/versioning-compatibility.md)

### 03 — Методология и криптография
- [BLAKE3 и фингерпринты: маршрутизация ≠ идентичность](03-methodology/blake3-and-fingerprints.md)
- [CRC32C и UUIDv7](03-methodology/crc32c-and-uuidv7.md)
- [Модель целостности: что ловит CRC, что ловит BLAKE3, что не ловит ни то ни другое](03-methodology/integrity-model.md)

### 04 — Графовый движок
- [Модель графа и CSR-снапшот](04-engine/graph-model-and-csr.md)
- [Delta, компакция, traversal, гарантии порядка](04-engine/delta-traversal-ordering.md)
- [Ленивая индексация (стадии A–D)](04-engine/lazy-indexing.md)

### 05 — Разрешение и федерация
- [Resolver и федерация: маунты, конфликты, CAS](05-resolution/resolver-and-federation.md)

### 06 — Индексация
- [Персистентный кэш и реконсиляция](06-indexing/persistent-cache-and-reconciliation.md)
- [Pee embedding: learned routing (hsht-pwe)](06-indexing/pee-embedding.md)
- [Pee embedding: архитектура, изоляция, композиция](06-indexing/pee-architecture.md)

### 07 — Интерфейсы
- [CLI: справочник команд](07-interfaces/cli-reference.md)
- [MCP: инструменты для агентов](07-interfaces/mcp-tools.md)
- [Rust API: тур по публичным интерфейсам](07-interfaces/rust-api.md)

### 08 — Конформность, тесты, производительность
- [Фикстуры и чек-лист валидации](08-conformance/fixtures-and-validation.md)
- [Синтетические тесты](08-conformance/synthetic-tests.md)
- [Измеренная производительность](08-conformance/performance-results.md)

### 09 — Практические руководства
- [Быстрый старт и сквозной пример](09-guides/quickstart.md)
- [Lossless-редактирование и написание профиля](09-guides/lossless-editing-and-profiles.md)

### 10 — Развитие
- [Отложенное и политика версий](10-roadmap/deferred-and-versioning.md)
- [GraphRAG Zero vs. HSHT — positioning review (EN)](10-roadmap/graphrag-zero-comparison.md)

### Справочное
- [Глоссарий](glossary.md)
- [Как устроена эта вики](meta/how-wiki-is-organized.md)

## Вики vs спецификация

В репозитории два 문서ных слоя:

- [`spec/`](../spec/) — **нормативная замороженная спецификация** (HSHT-CORE, HSHT-CONTAINER, HSHT-RELATIONSHIPS, HSHT-ADDRESSING, HSHT-RESOLVER, HSHT-FEDERATION, HSHT-COMPATIBILITY) + [`schemas/core/`](../schemas/core/HSHT-CORE-SCHEMA.md). Это контракт формата: поля, смещения, правила валидации. Меняется только с версией формата.
- **`wiki/` (этот раздел)** — живые объяснения: зачем так устроено, как этим пользоваться, что измерено, что отложено. Вики может расти и переписываться без бампа формата.

**Правило приоритетов при расхождении:** спецификация и код — истина; вики обязана следовать им. Если обнаружил расхождение «вики против кода» — это баг вики, чини вики (и заодно проверь, не баг ли это спецификации).

## Добавить страницу

См. [Как устроена эта вики](meta/how-wiki-is-organized.md): нумерация разделов, именование файлов, чек-лист новой страницы.
