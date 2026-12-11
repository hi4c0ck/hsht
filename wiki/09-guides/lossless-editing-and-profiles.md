# Lossless-редактирование и написание профиля

## Lossless-редактирование: как править, не теряя документ

Главный запрет: не превращать документ в Rust-struct и сериализовать заново. Правильный путь — работать с сохранённым AST:

```rust
use hsht_core::{HshtDocument, NodeFingerprint};
use hsht_kdl::{CoreDocument, preview_from, primary_layer_fingerprint};

let container = HshtDocument::read_file("node.hsht")?;
let mut core = CoreDocument::from_container(&container)?;   // AST с форматированием
core.set_meta_name("Новое имя");                             // правится один узел meta.name
let v = core.validate()?;                                    // перевалидировать результат
let doc = HshtDocument::new(
    core.to_body_string().into_bytes(),                      // комментарии и extensions на месте
    preview_from(&v),                                        // slug/счётчики перегенерированы
    NodeFingerprint::derive(&v.id).0,
    primary_layer_fingerprint(&v),
);
doc.write_file_atomic("node.hsht")?;                         // fsync + перечитание + rename
```

Что сохраняется автоматически: комментарии и форматирование исходного AST, неизвестные `extensions`, неизвестные дети `meta`, параллельные отношения. Что перегенерируется при записи: preview (slug из name, счётчики), оба CRC, body_len и фингерпринты заголовка. `set_meta_type` работает аналогично имени; создать отсутствующий узел name/type метод умеет сам.

Тест `lossless_edit_preserves_extensions_and_comments` в hsht-kdl фиксирует поведение: после `set_meta_name` в выводе остаются и комментарий, и `vendor.example`, и исходные пробелы внутри него.

## Написание профиля (специализированного типа)

Профиль — это договор поверх Core для доменной сущности (генерация изображения, workflow, схема данных…). Чек-лист:

1. **Тип-строка:** `hsht.<domain>.@1`-стиль в `meta.type` (пример будущего: `hsht.generation.image@1`). Свой тип — не `hsht.core.entity@1`.
2. **Core не трогаем:** ни новых обязательных полей Core, ни новых kind отношений. Доменное — в `extensions { <vendor>.<domain> { ... } }` или в собственных узлах документа, которые Core-сохранение не заденет (неизвестные дети корня Core отвергает — доменный payload кладётся в `extensions`).
3. **Отношения — только @sub/@ref/@pipe** с собственными id; доменная семантика (что значит «запускает», «питает») описывается профилем, не Core.
4. **Адресация:** внутренние ссылки — `urn:hsht:`; ресурсы — CAS или locator-адреса ассетов; селекторы внутри документа — `port:`/`asset:`/`object:` из Core v1.
5. **Исполнение ≠ чтение:** неизвестные обязательные возможности профиля запрещают исполнение его документов, но не их чтение валидатором Core.
6. **Конформность:** добавить свои golden fixtures (valid/invalid) рядом с `fixtures/`, прогнать синтетику на объёме, описать профиль страницей вики в 09-guides и строкой в TOC.
7. **Версионирование профиля:** суффикс `@1` в типе; ломающее изменение доменной части — `@2` при неизменном Core-формате 1.0.

Первый запланированный профиль (после Core) — `hsht.generation.image@1`: входы/выходы-порты, промпт и параметры, capabilities движка, ограничения, ссылки на входные ресурсы, run-метаданные; operation fingerprint (BLAKE3, контекст `org.hsht.operation.v1`) — часть профиля исполнения, а не обязательное свойство каждого узла.
