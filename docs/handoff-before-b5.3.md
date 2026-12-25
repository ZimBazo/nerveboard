# Архив handoff перед B5.3

Исторический срез B6.2b, сохранён без изменения результатов. Текущий статус — в [handoff.md](handoff.md).

# Nervboard · передача контекста на 22 декабря 2026 года

**B6.2b выполнен на уровне production code и isolated host tests:** `notes::Editor` владеет Entity native BlockSurface, shell открывает persistent v1 с явными Scope/access/новым profile path. Legacy Textarea/full-text runtime ownership отсутствует. Existing links/create минимально портированы адресно на task embeds/OpenIssue, не отключены. Работа только в `nerveboard_2` поверх `327fe7e`, без коммитов/публикаций/делегирования; прежние изменения сохранены, исходный `nerveboard` не тронут. **Production GUI/два окна/OS IME не приняты.** Следующая небольшая задача — B5.3 global legacy cleanup, затем native identity isolation/адаптация внешних native scripts. Весь B5/B6/B9 и этап 1 не закрыты. Основной список — [implementation-plan](implementation-plan.md).

## С чего начать новую сессию

1. `git status --short`, сохранить чужие изменения. Следовать [AGENTS](../AGENTS.md), читать README/план/стандарты/testing и профильные документы. Общаться по-русски, одна задача одному новому субагенту последовательно; внутри не делегировать. Коммит/публикация — только по отдельному поручению.
2. Прочитать [editor](editor.md#нативная-поверхность-b61), [архитектуру](../ARCHITECTURE.md), ADR-0004/0005. Один persistent `LiveNote`, один sync Editor, никакого full-text runtime adapter, конвертера прежних данных или replay commands. Старые данные не удалять автоматически.
3. Изоляция B1 остаётся обязательной. **Не запускать обычное приложение, Launch Services, bundle/Keychain, системные диалоги, внешний API или прежний профиль.** Один data-dir не изолирует Keychain. B6.1/B6.2a/B6.2b использовали TestAppContext, loopback mock и синтетические данные/временные SQLite; БД/Docker/сервер приложения не запускались. HTTP mocks B6.2b — собственные synthetic peers, не вызовы настоящего API.

## B6.2b: production host/caller switch

- **Что production switched:** [`notes.rs`](../apps/desktop/src/notes.rs) содержит `Entity<BlockSurface>`, host metadata/status/links, без Textarea/LiveNote/full-text ownership. [`shell::open_page`](../apps/desktop/src/shell.rs) вызывает только `LiveNote::open_blocks_persistent` с явными `BlockAccess`, `Scope {server,user_id,page_id}` и [`Profile::note_outbox_path`](../apps/desktop/src/profile.rs). Путь — `data_dir/notes-v1/<SHA-256(server + newline + user UUID)>/outbox.sqlite3`, не `target` как product default. `.env.example` по-прежнему выбирает `target/dev/nerveboard2-client-a` root; legacy `outbox.sqlite3` не читается/не мигрируется/не удаляется. Staged dead-code allow убран. Глобальные legacy APIs/tests оставлены **только до B5.3 cleanup**, не runtime production notes.
- **Host state/metadata:** подписка `SurfaceChanged`, `PageChanged` и `PageAction` для shell сохранены; metadata обновляется от WS, локальный metadata response не откатывается неизменившимся старым WS-state. Показаны ready/connected/pending/held/error reason/draft_durable. Undo/redo/move toolbar отражает историю, границы, read-only/archive/IME/refusal. Focus возвращается после toolbar/reset/picker; surface и controls подписаны. Host scroll/caret/focus reveal использует shaped selection geometry, Up/Down сохраняет preferred x через короткую строку.
- **Два draft:** preedit/refused UI attempt — только memory projection и отдельные copy/reset controls (reset доступен даже при archive/stop); `LiveNote::Draft::Text` и его durable flag — отдельно. Departure guard читает актуальный child-state и учитывает pending/held/composition/refusal, а также create request в полёте, не просто host cached pending. Reset не удаляет принятые правки. Settings data читает новый `block_profile_status`/SQLite draft по текущим server/user, не legacy file drafts.
- **Links status — минимальный рабочий port, не временная заглушка:** `TaskTarget` хранит прежние displayed token/anchor, `BlockCommand::InsertTask` направлен в готовую sync-вставку UUID. Picker и create добавляют embed **после** исходного выделения одной командой/history/packet. Native marker и доступные кнопки с актуальными key/title/archive из reader-query эмитят один `OpenIssue(UUID)`. Скрытого legacy input/второго LiveNote/текстовых токенов в CRDT нет; desktop dependency `nerveboard-links` больше не нужна, глобальный crate не удалён.
- Create повторяет request ID и неизменные поля при потере ответа; после ответа сохраняет канонический UUID. Смена displayed state/удаление блока **не** повторяет insertion у соседей и не восстанавливает source; task можно открыть/скопировать UUID, явно выбрать новое место. После ACK pending creation снимается. Полные concurrency/idempotency/restart сценарии B8 не закрыты.

### Проверки B6.2b

Финальный прогон рабочего дерева macOS ARM64, offline/locked; не clean revision/release:

```sh
cargo fmt --all --check
cargo test --offline --locked -p nerveboard-desktop --features native-tests
cargo test --offline --locked -p nerveboard-live -p nerveboard-sync -p nerveboard-outbox
cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests -- -D warnings
cargo check --offline --locked -p nerveboard-desktop
git diff --check
```

Desktop **47 passed**: 33 surface/host (14 TestAppContext / 19 projection/mock), **7 новых host tests + 1 profile test**; все прежние 39 tests/assertions сохранены. Старые task-card UI tests перенесены с legacy token geometry на доступную task button, не удалены; реальные picker/inline marker отдельно проверены новыми v1-моками. Live **47 passed**, outbox **14** (новый scoped SQLite overview/readable-draft/held FIFO test), sync **161 passed / 5 ignored**, doc-tests 0. Расширены live stale/read-only/archive assertions на InsertTask. Strict workspace Clippy/native-tests и normal desktop compile зелёные.

Покрыты production host persistent v1 ownership/path/snapshot, реальные toolbar undo/redo/move, UUID/one-packet link, actual picker/native marker→тот же OpenIssue, create loss-response→тот же request ID/поля→один embed/undo без удаления исходного текста, deleted source→no recreation/no neighbor retry→явное новое место, metadata/events/archive/read-only, обе draft copy-кнопки и guard, focus reset, длинный документ/reveal/caret/selection/hit testing/preferred column. Native test platform/clipboard, synthetic loopback WS/HTTP mocks и временный SQLite, без обычного приложения, Launch Services, реальных OS диалогов, Keychain, внешних API, БД или сервера приложения. Общая существующая проверка folder picker использует имитацию ответа GPUI, не системный диалог.

Ранние результаты сохранены, assertions не ослаблялись:

- `desktop-initial.log`/`desktop-3.log`: compile mistakes port/test harness (private field, tuple ID integer type, OpenIssue не Copy, поля ApiError, borrow focus). Исправлены типы/вызовы, runtime semantics не обходились.
- `desktop-4.log`: **41/44**, metadata/draft assertions читали host до deferred `SurfaceChanged`; fixture split попадал в середину surrogate pair. Тест разбит на GPUI updates, split берёт scalar boundary. Большой непрерывный UI draft (256 КиБ `x`) вместе с повторными render дал **~230 s** всего набора: не runtime/release benchmark, причина не профилирована. Host refusal test теперь воспроизводит настоящий unseen-stale; прежний non-render overlimit test сохранён. Отдельный [layout debt](technical-debt.md#модель-блочного-редактора) обязателен до B9.
- `desktop-6.log`: **44/46**, HTTP mock использовал multi-thread Tokio completion, запрещённый deterministic GPUI scheduler. Mock response runtime переведён на управляемый тестом current-thread (production runtime не менялся), actual Client HTTP/creation path сохранён. `desktop-7.log`/`desktop-8.log` и финальные тесты зелёные.
- `clippy.log`: один needless borrow в изменённом shell; исправлен, `clippy-2.log` и финальный strict прогон зелёные.

Логи/побайтовая baseline сверка — `target/verification/b6.2b/`; финальная сводка — `final-verification.json`. Финальные логи: `desktop-final.log`, `live-sync-outbox-final.log`, `clippy-final.log`, `desktop-production-check-final.log`, `fmt-final.log`; все команды завершены, не оставлены в фоне. Перед сдачей просмотрены изменённые файлы/Git diff. SHA-256 baseline **352 файлов**: изменены **30 ожидаемых**, остальные **322** неизменны, новых/удалённых файлов вне ignored target нет. Проверены **352 локальные Markdown-ссылки/якоря** в 12 изменённых документах, ошибок нет; подробности — `review-verification.json`. Итоговые команды/exit codes и контрольные суммы логов — в финальной сводке.

### Оставшиеся границы B6.2b

Реальные production два окна/OS IME/candidate window/VoiceOver, offline/restart/recovery/roles/отзыв доступа в GUI **не запускались** и остаются blocked до native identity isolation. Внешние Python native scripts пока рассчитаны на прежний Textarea/value/token geometry и требуют адаптации до повторного запуска; их старые результаты не приёмка B6.2b. Серверный PG18 runtime B5.2b не повторялся, кластер не поднимался. Rich menus/kinds/formatting, grapheme/word/bidi и block clipboard не добавлены. Inline task пока marker плюс доступные label buttons, не rich chip; create-operation restart/concurrent dedup B8 остаётся отдельной проверкой. Разрешения held-отказа ещё нет: очередь не удаляется, данные можно скопировать, молчаливый уход блокируется.

## B6.2a: структурный native surface

Ниже исторический срез до host/caller switch B6.2b; утверждения «не подключён» относятся к результату B6.2a, не текущему runtime path.

- [Точный API и ограничения](editor.md#структурный-срез-b62a): Enter (collapsed/направленное cross-block выделение) — одна `split_selection`, один undo/packet; boundary Backspace paragraph — `join_previous` с caret на стык. Move следует за head/block; undo/redo клавиши и toolbar methods используют единственную историю sync, сохраняют чужой ввод. LiveNote добавлены `SplitSelection`, `JoinPrevious`, `Delete`, `TypeAfterDeletion`, re-export `BlockKind`.
- Shift+Enter/native multiline text/paste — **literal internal newline**, одна команда/undo, не warning навсегда и не multiline block split. После удаления всех блоков обычный/IME ввод создаёт paragraph; Enter создаёт paragraph с literal newline. Undo этого ввода оставляет пустой paragraph (постоянный source address).
- Базовые visual-line Up/Down/Home/End/Shift, пустая caret geometry. IME использует отдельный key context без editor bindings; raw candidate keys пропускаются, direct structural methods не пишут во время preedit. Stale/refusal сохраняет копируемый memory draft без retry. Read-only/archive/stopped не пишут. **Нет host scroll/caret reveal/preferred column, полной accessibility/bidi, настоящей OS IME/двух production окон** — B6.2b. Rich kind behavior/tasks/links/block clipboard — B7/B8.
- Production `notes::Editor`, caller, links и cleanup **не тронуты**; staged dead-code allow остаётся до B6.2b. Новый Editor/full-text adapter/очередь/recovery/зависимости не добавлены.

### Проверки B6.2a

Рабочее дерево, macOS ARM64, offline/locked, финальные команды exit 0:

```sh
cargo test --offline --locked -p nerveboard-desktop --features native-tests
cargo test --offline --locked -p nerveboard-live -p nerveboard-sync -p nerveboard-outbox
cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests -- -D warnings
cargo fmt --all --check
cargo check --offline --locked -p nerveboard-desktop
git diff --check
```

Desktop **39 passed**: 26 surface (7 TestAppContext / 19 mock/projection), 9 добавлено к B6.1; live **47**, outbox **13**, sync **161 passed / 5 ignored** (4 новых history), doc-tests 0. Покрыты one-packet/undo Enter с Unicode/reverse/cross-block, emoji join/caret, concurrent foreign input/history, move/selection, all-block deletion→input/IME, Shift+Enter/paste, stale/read-only/archive/IME zero pushes, keybindings и navigation/empty geometry. Native test platform/clipboard и временный SQLite из live/outbox, без настоящего GUI/Keychain/БД/API. Не clean revision/release.

Ранние прогоны сохранены: 15/17 — прежние ожидания запрещённых join/newline paste; 21/23 — неверное ожидание исчезновения постоянного source после undo и фикстура archive, подменявшая только UI state; 24/25 — `simulate_keystrokes` синтезировал native insertText/unmark вместо raw candidate keydown. Исправлены ожидания **нового контракта**, архивная фикстура переведена на настоящий mock Snapshot, candidate test — raw keydown с `propagate` assertion. Clippy сначала нашёл single-element loop в изменённом тесте; убран. Assertions сохранности текста/one-packet/history не ослаблены.

Логи: `target/verification/b6.2a/{baseline.json,desktop.log,live-sync-outbox.log,clippy.log,fmt.log,desktop-production-check.log,final-verification.json}`; ранние `initial-desktop.log`, `surface-{2,4,5}.log`, `desktop-3.log`, `history-1.log`, `live-sync-outbox-1.log`, `clippy-1.log` также сохранены. Просмотрены diff/изменённые файлы; SHA-256 baseline **352 файлов**: изменены только **17 ожидаемых**, остальные **335** неизменны, новых/удалённых файлов вне ignored target нет. Проверены **310 локальных Markdown-ссылок/якорей**, whitespace и diff-check, ошибок нет; сводка — `final-verification.json`.

## B6.1: нативная поверхность ввода

Исторический результат B6.1; структурные ограничения этого среза сняты B6.2a, production integration добавлена B6.2b выше. Утверждения «не переключён» ниже относятся только к историческому срезу.

- API: [`notes::surface::BlockSurface::new(live, writable, window, cx)`](../apps/desktop/src/notes/surface.rs), `Focusable`, `state()`, `has_unsubmitted_input()`, `copy_text()`. Передаётся **уже открытый** `open_blocks_persistent` с явными scope/SQLite path; новый storage/recovery не создаётся. В B6.1 тесты используют непостоянный `open_blocks` с настоящим loopback transport, не пользовательский профиль.
- [`model`](../apps/desktop/src/notes/surface/model.rs) хранит только отображённые `(block ID,text)`, UI selection и исходный anchored intent композиции. Блоки/относительное выделение/история — у LiveNote. Добавлен `BlockState.selection_points` для разрешённых концов **той же displayed-ревизии**, с сохранением направления; второй Editor не нужен.
- Один focus/input handler на заметку; колонка абзацев с wrapping, caret/selection и geometry UTF-16, mouse drag/Shift, copy/select/paste, scalar Left/Right и внутриабзацный Backspace/Delete. [`paint`](../apps/desktop/src/notes/surface/paint.rs) использует реальные GPUI `WrappedLine`/shaping API из cargo cache. Surrogate-half не округляется в другой диапазон. Правки — только targeted `Insert`/`Replace`, структура из текста не пересоздаётся.
- Preedit подчёркнут и **не enqueue**; commit/unmark — одна исходная anchored команда; Escape/пустой preedit — явная отмена без пакета. Любая смена displayed-ревизии во время IME, включая status/ACK, консервативно блокирует commit. Unseen stale при первом вводе/commit также сохраняет UI draft. Нет автоматического rebase/retry на новой позиции после удаления блока.
- Stale/overlimit/неподключённый структурный ввод показывают предупреждение, текст остаётся в памяти, доступны кнопки копирования и явного возврата к актуальной заметке. Это **не durable draft** до принятия LiveNote: `has_unsubmitted_input()` необходимо учесть перед закрытием/сменой заметки. Read-only позволяет copy/select, прямые input callbacks не обходят gate.
- Production `notes::Editor` и вызывающий код **не переключены**. Временный локальный `allow(dead_code, reason=...)` только на staged-модуле убрать при интеграции B6.2. Runtime dependencies не добавлены; desktop получил только dev-dependencies `nerveboard-sync`/`tokio-tungstenite` из имеющегося lock/cache, lock изменён лишь списком desktop dependencies.

### Проверки B6.1

Финальный прогон **грязного рабочего дерева**, macOS ARM64, offline/locked, все exit 0:

```sh
cargo test --offline --locked -p nerveboard-desktop --features native-tests
cargo test --offline --locked -p nerveboard-live -p nerveboard-sync
cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests -- -D warnings
cargo fmt --all --check
cargo check --offline --locked -p nerveboard-desktop
git diff --check
```

Desktop **30 passed**, из них **17 новых surface-тестов** (4 — GPUI TestAppContext, 13 — projection/настоящий LiveNote с mock socket). Live **47 passed**; sync **157 passed / 5 ignored**, doc-tests 0. Fmt/strict workspace Clippy/обычный desktop compile прошли. Сохранены все прежние tests/assertions. Покрыты кириллица/emoji, surrogate halves, forward/reverse и cross-block selection, целевые замены с прежними block IDs, zero pushes при IME и один commit, cancel/unmark, unseen stale, remote input/delete до/после UI poll, overlimit, read-only/stopped copy, узкое wrapping/geometry/hit testing/drag, реальные warning/copy controls и Backspace без разрыва emoji/скрытого join.

Ранние прогоны: compile errors в новом test harness (импорт `test` через glob, неправильное предположение о `TestAppContext::open_window`), затем 11/12 и 12/13 — readonly copy assertion до deferred action и hit testing после origin последнего glyph. Исправлены harness ожидания и реальное сопоставление caret geometry, assertions не ослаблены. Финальный полный набор зелёный. Настоящая macOS IME/OS candidate window и два production окна **не проверены**.

Артефакты: `target/verification/b6.1/{baseline.json,results.json,desktop-native.log,live-sync.log,clippy.log,fmt.log,desktop-production-check.log,final-verification.json}`. Это не clean revision/release. Ранее принятый PG18 runtime не перезапускался; outbox отдельно не менялся/не перетестирован (его подключённые storage/recovery-проверки входят в live).

Просмотрены Git diff и все новые surface-файлы. Сверка SHA-256 baseline **347 файлов**: изменены только 12 ожидаемых существующих файлов, добавлены только 4 surface-файла и архив handoff; остальные пользовательские файлы неизменны. Прежний handoff побайтово сохранён в архиве за исключением явного архивного вступления. Проверены **341 локальная Markdown-ссылка/якорь**, whitespace новых/изменённых файлов и `git diff --check`, ошибок нет.

## Исторический план перед B6.2b

1. Заменить `notes.rs` Textarea на Entity surface и переключить открытие в caller на `open_blocks_persistent` с **явными новым профилем/scope/path**. Подключить готовые toolbar/history methods; UI читает metadata/status/pending/held/durable server draft из `surface.state()`. Учитывать preedit/warning через `has_unsubmitted_input()` перед уходом; экспортировать **два разных** drafts: UI preedit/refused attempt и LiveNote `Draft::Text`/`draft_durable`. UI draft не сохранён в SQLite.
2. Host scroll/caret/focus reveal, preferred column Up/Down, toolbar/metadata events, focus/accessibility. Удалить staged allow. Первоначально task port откладывался на B8; уточнённое поручение B6.2b потребовало сохранить existing links/create минимальным адресным port без adapter — это выполнено выше. Полнота B8 и rich меню B7 не включались.
3. Только после последнего legacy caller cleanup B5.3 (`edit(String)`/sync/gpdoc). Совместимые server/UI два окна, реальная OS IME/candidate window, offline/restart/recovery/roles — отдельная разрешённая изолированная runtime-приёмка; при отсутствии среды оставить blocked. TestAppContext/mock её не закрывают.

## Предыдущая приёмка и evidence

Полная прежняя история **без удаления полезных evidence** перенесена в [handoff-before-b6.md](handoff-before-b6.md). Ниже сохранены прежние входные якоря.

### B1: изоляция dev/test-контура

[Границы и проверки B1](handoff-before-b6.md#b1-изоляция-devtest-контура): свой Compose project/том/порты; daemon недоступен; bundle ID/Keychain не изолированы.

### B2: контракт блочных команд LiveNote

[B2](handoff-before-b6.md#b2-контракт-блочных-команд-livenote): displayed tokens, anchored commands, один владелец Editor и replica ID.

### B3.1: чистое восстановление FIFO v1

[B3.1](handoff-before-b6.md#b31-чистое-восстановление-fifo-v1): исходные ID/bytes/FIFO, held-tail, читаемый экспорт без replay commands.

### B3.2: дисковый контракт v1

[B3.2](handoff-before-b6.md#b32-дисковый-контракт-v1): атомарные SQLite snapshot+packet, CAS/FIFO writer, недеструктивный draft.

### B3.3: persistent block open и transport

[B3.3](handoff-before-b6.md#b33-persistent-block-open-и-transport): explicit profile/scope, ID после recovery, commit-before-Push/reject-before-pause, restart без истории, reconnect с ней.

### B4: серверный v1-срез

[B4](handoff-before-b6.md#b4-серверный-v1-срез): общий merge/limits до SQL, page lock/dedup и актуальные session/roles до commit; общая пустая заметка без записи.

### B5.1: сетевые E2E и фикстуры v1

[B5.1](handoff-before-b6.md#b51-сетевые-e2e-и-фикстуры-v1): все положительные note E2E используют v1, production desktop оставлен до B6.

### B5.2: runtime-попытка на изолированном PG14

[Историческая попытка PG14](handoff-before-b6.md#b52-runtime-попытка-на-изолированном-pg14): **0/16+0/1**, migration 0006 до assertions. Миграцию не менять ради PG14. Каталог остановлен и сохранён, не переиспользовать.

### B5.2b: runtime-приёмка на изолированном PG18

**16/16 ignored E2E + 1/1 server PG-test passed на новом PG18.7**, без исправлений production/SQL/tests. Не Docker/Compose/deployment и не UI. Кластер `target/e2e-pg18-978b40b203c5` остановлен: PID 86016/pidfile отсутствуют, порт 61402 закрыт, test schemas очищены. [Точные binaries, trusted bottle provenance/checksum, команды, ранние environment failures и shutdown](handoff-before-b6.md#b52b-runtime-приёмка-на-изолированном-pg18). Артефакты `target/verification/b5.2-pg18-63ee22c57377/`; повтор runner всегда создаёт новый cluster/db/port, не запускать сохранённый каталог. Никакие PG/Docker/общие службы в B6.1 не запускались.
