# Контейнер: header, preview, body

Нормативная детализация — [`spec/HSHT-CONTAINER.md`](../../spec/HSHT-CONTAINER.md); здесь — объяснение и следствия для реализаций. Файл `.hsht` = 64-байтовый header + 32-байтовый preview + тело KDL 2.0 в UTF-8. Фиксированный префикс — 96 байт: каталог может читать метаданные файла, не трогая тело (Stage A, см. [ленивую индексацию](../04-engine/lazy-indexing.md)).

Все числовые поля — little-endian. UUID внутри фингерпринтов — байты в network byte order (RFC 9562), не зависящие от платформенной сериализации GUID.

## Header (64 байта)

| Offset | Размер | Поле | Правило |
|---|---|---|---|
| 0x00 | 4 | Magic `HSHT` | ≠ → `InvalidMagic` |
| 0x04 | 1 | Major | `1`; иное → `UnsupportedVersion` |
| 0x05 | 1 | Minor | `0` в формате 1.0 |
| 0x06 | 2 | Header size | ровно 64, иначе `HeaderSizeMismatch` |
| 0x08 | 4 | Flags | `0` в 1.0; неизвестные биты зарезервированы |
| 0x0C | 8 | Layer routing fingerprint | u64 LE; см. [BLAKE3](../03-methodology/blake3-and-fingerprints.md) |
| 0x14 | 16 | Node routing fingerprint | 16 байт; см. [BLAKE3](../03-methodology/blake3-and-fingerprints.md) |
| 0x24 | 8 | Body length | u64 LE; > 256 МиБ → `BodyTooLarge` до аллокации |
| 0x2C | 2 | Preview length | ровно 32 |
| 0x2E | 2 | Preview schema | `1` |
| 0x30 | 4 | Body CRC32C | CRC тела |
| 0x34 | 4 | Header CRC32C | CRC всех 64 байт заголовка с этим полем = 0 |
| 0x38 | 8 | Reserved | MUST = 0, иначе `ReservedNonZero` |

Layer fingerprint в 0.1.x: производная от **первого объявленного** слоя документа (`primary_layer_fingerprint` в hsht-kdl) или 0, если слоёв нет. CLI-валидатор перепроверяет оба фингерпринта против тела — header, не бьющийся с документом, невалиден, даже если CRC целы (CRC ловит случайную порчу, фингерпринты — несоответствие).

## Preview (32 байта)

Accent RGBA (4) · glyph id u16 · animation id u8 · UI flags u8 · input/output counts u8 · asset count u16 · relationship count u16 · short slug 16 байт (UTF-8, NUL-padding, обрезка по 16 байтам) · reserved u16 = 0.

Preview **производен** из документа и никогда не является источником истины. Писатель, изменивший тело, обязан в той же записи перегенерировать затронутые поля (slug из `meta.name`, счётчики из фактических assets/relationships). Отдельного «редактирования preview» нет.

## Тело

UTF-8 документ KDL 2.0 по [Core-схеме](kdl-core-schema.md). Читатель обязан прочитать ровно `body_len` байт после префикса и проверить CRC; хвостовые байты после тела строгим ридером 0.1.x отвергаются (см. [совместимость](versioning-compatibility.md)). Предел тела в эталонном ридере — `MAX_BODY_SIZE` = 256 МиБ: проверка происходит **до** аллокации буфера под `body_len`, чтобы враждебный заголовок не мог заставить ридер выделить гигабайты.

## Проверки ридера и ошибки (`hsht_core::Error`)

Ридер не возвращает документ, не прошедший все проверки:

| Ситуация | Ошибка |
|---|---|
| Короткое чтение header/preview/body | `Truncated { what, expected, got }` |
| Magic ≠ `HSHT` | `InvalidMagic` |
| Major ≠ 1 | `UnsupportedVersion { major, minor }` |
| Header size ≠ 64 / preview length ≠ 32 | `HeaderSizeMismatch` / `PreviewSizeMismatch` |
| Reserved ≠ 0 (header или preview) | `ReservedNonZero` |
| body_len > 256 МиБ | `BodyTooLarge { len }` |
| Header CRC не сошёлся | `CrcMismatch { what: "header", .. }` |
| Body CRC / длина тела не сошлись | `CrcMismatch { what: "body", .. }` / `Truncated { what: "body", .. }` |
| Невалидный UUID в адресе | `InvalidUuid` |
| Невалидный адрес (URN/CAS) | `InvalidAddress` |
| Тело не UTF-8 / не KDL / не Core | `InvalidBody` (детали — от валидатора hsht-kdl) |
| Ошибка ввода-вывода | `Io` |

`read_prefix_from` применяет проверки префикса (строки 1–6 таблицы) и тело не читает — это Stage A каталога.

## Атомарная запись

Эталонный писатель (`HshtDocument::write_file_atomic`): временный файл рядом с целевым → запись → flush+fsync → **перечитывание и проверка временного файла** → замена назначения (на Windows remove-then-rename, где rename не перезаписывает). Неудачная запись оставляет предыдущую версию файла нетронутой. Событие «файл изменился» для индексатора публикует вызывающий слой, не контейнер.

Следствия для авторов реализаций: любая реализация, не перечитывающая результат перед публикацией и не делающая fsync, формально совместима по формату, но не по надёжности — это сознательное требование спеки, а не оптимизация.
