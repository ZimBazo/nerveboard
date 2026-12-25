# Nervboard · передача контекста на 22 декабря 2026 года

> Архив handoff **до B6.1**, сохранён целиком вместе с ранними отказами, provenance и результатами. Текущий контекст и следующий шаг — в [handoff.md](handoff.md). Указания «следующая задача» ниже исторические.

Задачи №0, **B1, B2, B3.1–B3.3, B4, B5.1 и runtime B5.2/B5.2b завершены** в своих границах: [новый изолированный PostgreSQL 18.7](#b52b-runtime-приёмка-на-изолированном-pg18) прошёл **16/16 ignored E2E и 1/1 серверный PG-тест**. Docker daemon остаётся недоступен; это локальная PG18-приёмка, не Compose/deployment. Собственный PG18 остановлен, каталог сохранён; прежний остановленный PG14 не переиспользован. Сервер/E2E уже v1, production caller/UI ещё legacy и **несовместимы с сервером**. GPUI не запускался, коммита/публикации нет. Работа только в `nerveboard_2`, исходный проект не трогать. HEAD — `327fe7e` от 18 декабря; многочисленные пользовательские изменения поверх него сохранены. Основной список — [implementation-plan](implementation-plan.md): следующий шаг **B6.1 — подготовка нативного ввода/рендера**; B5.3 cleanup — совместно B6, весь B5/B9 не закрыт.

Рабочее дерево продвинулось дальше прежнего handoff: в [blocks::Editor](../crates/sync/src/blocks/edit.rs) уже есть персональные `undo`/`redo`, `can_undo`/`can_redo`, `selection`/`set_selection` и [пробная команда](../crates/sync/src/blocks/history.rs). Workspace использует `vendor/y-octo` 0.4.3 с `history_trial` через `[patch.crates-io]`; `cargo tree` подтвердил одну такую зависимость, включая gpdoc в dev-зависимостях. Не внедрять это повторно. [Тесты истории](../crates/sync/tests/block_history.rs) проходят. Приложение ещё **не переведено** на v1.

`vendor/`, `crates/sync/src/blocks/`, новые тесты и ADR-0005 пока untracked. Результаты ниже нельзя приписывать `git archive HEAD`: архив не содержит этих файлов и остальных изменений рабочего дерева. Dockerfile уже копирует vendor, `.dockerignore` его разрешает; сборка образа не проверена.

## С чего начать новую сессию

1. Выполни `git status --short -uall` и `git log -1 --oneline`. Сохрани существующие изменения пользователя. Если работа продвинулась, ориентируйся на текущий код и роадмап.
2. Следуй [AGENTS.md](../AGENTS.md). Общайся по-русски, отвечай кратко. Пользователь ценит простой читаемый код и минимум абстракций. Перед правками сверься со [стандартами](coding-standards.md), [картой архитектуры](../ARCHITECTURE.md) и [правилами проверок](testing.md).
3. Прочитай [проект редактора](editor.md), [план](implementation-plan.md), [ADR-0004](adr/0004-block-editor.md) и [ADR-0005](adr/0005-block-format-and-history.md). Переход — единый формат без миграции и обратной совместимости. Обновлять клиент и сервер вместе, описать чистый старт, локальные данные автоматически не удалять. По поручению пользователя — одна новая задача отдельному субагенту, последовательно, без запуска дополнительных субагентов внутри задачи. Не использовать внешние/платные API и реальные данные.

## Границы текущего приложения

- `sync::blocks` — проверенный v1 и команды с историей, но корневой `sync::Note` ещё старый. Не путать [публичные тесты v1](../crates/sync/tests/block_notes.rs) с подключённым UI.
- Обычные открытия [LiveNote](../crates/live/src/lib.rs) хранят старый `Note`; UI использует `LiveState.text`, `edit(String)` и `undo()`. Подготовленный [v1-контракт](editor.md#подготовленный-контракт-livenote-b2) доступен через непостоянный `open_blocks` и [persistent `open_blocks_persistent`](editor.md#persistent-block-open-и-transport-b33) с явными `Scope`/путём SQLite. Один `Document::Blocks`, displayed-ревизия/относительные позиции, блоки/selection/can_undo/can_redo. ID выбирается после recovery, restart начинает пустую историю, reconnect сохраняет её. Проверено только с mock WebSocket, не подключено к приложению.
- [storage](../crates/live/src/storage.rs) сохраняет через общий FIFO-писатель до отправки. В подготовленном v1-пути подключены готовые [recover_blocks](../crates/live/src/recovery.rs) и [BlockStorage](editor.md#дисковый-контракт-v1-b32): атомарный пакет+полный snapshot каждой принятой команды, CAS, согласованный restore и недеструктивный SQLite-draft. В v1 один пакет в полёте; commit отказа до паузы, FIFO-read после сигнала владельца. Held закрывает ввод/отправку хвоста, входит в pending и не объявляется синхронизацией. [outbox](../crates/outbox/src/lib.rs) хранит исходные ID/bytes по scope, ACK удаляет только реально отправленный пакет. Нет автоматического retry записанного отказа, legacy pending/archive/adoption или воспроизведения команд. Production recovery остаётся прежним до B5.3/B6; B5.1 переключил только сетевые тесты.
- [Сервер](../apps/server/src/realtime/changes.rs) вызывает общий `blocks::merge_snapshot`; блокирует страницу, сверяет повтор ID/байты, повторно проверяет актуальные обе роли и сессию до commit **также для duplicate ACK**, рассылает только после commit. `SnapshotTooLarge → page_full`, остальные validation-ошибки → `invalid_update`. HTTP/WS-open нормализуют только пустое хранилище в общий абзац без записи/ревизии; metadata-only snapshot всё ещё с `[]`. PostgreSQL-runtime принят в B5.2b ниже, UI несовместим.
- [GPUI](../apps/desktop/src/notes.rs) — единый `TextareaState`, full-text diff, старые ссылки и восстановление текста. Блочный ввод, IME, рендер, redo и сценарий двух окон ещё предстоят.

## Как устроен прототип

- [Replica и основные сценарии](../crates/sync/tests/blocks.rs) моделируют работу нескольких авторов на y-octo. Здесь создание, ввод, перенос, разделение, объединение, удаление, обмен обновлениями и восстановление из снимка. Персональная история и выделение в снимок не входят.
- [Layout и Order](../crates/sync/src/blocks/layout.rs) восстанавливают видимые блоки из исходных абзацев. Разделение оставляет устойчивую метку в исходном тексте без копирования хвоста. Отмена снимает активную границу, сохраняя метку для чужих операций. Перенос и удаление адресуют диапазоны фрагментов. Объединение связывает границы соседних блоков.
- Переносы применяются в порядке CRDT-массива. Временный индекс по ID и ссылки на соседей ускоряют перестановки. При обычной локальной вставке `Layout::insert_text` обновляет текст и смещения UTF-16 только затронутого источника. При удалённом вводе `Replica::apply` перечитывает изменённые источники и сохраняет порядок при совпадении границ. Структурные правки, локальная замена непустого выделения, локальная отмена и повтор сбрасывают кэш. Следующее чтение заново вызывает `Layout::build`.
- [Курсор и выделение](../crates/sync/src/blocks/selection.rs) используют относительные позиции. [Удаление и замена выделения](../crates/sync/src/blocks/edit.rs) работают внутри блока и между блоками за одну команду. [Проверки повтора](../crates/sync/tests/blocks/redo.rs) охватывают цепочки персональной отмены и повтора при чужих правках.
- [Аудит](editor-audit.md) описывает прежнюю модель. Четыре найденные ошибки исправлены и покрыты [регрессионными тестами](../crates/sync/tests/blocks/regressions.rs). Они проверяют видимость блока после отмены переноса, область чужого удаления при отмене разделения, порядок текста при конкурирующих разделениях и целостность составного блока при переносе.

## Проверки рабочего дерева до B1/B2

**22 декабря, macOS 27.0.1 ARM64, Rust/Cargo 1.100.1**, текущее грязное дерево, не чистая ревизия. Команды из корня `nerveboard_2`, без загрузки зависимостей и без PostgreSQL:

```sh
cargo fmt --all --check
cargo test --offline --locked -p nerveboard-sync
cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests -- -D warnings
cargo test --offline --locked -p nerveboard-live -p nerveboard-outbox
cargo tree --offline --locked -i y-octo
```

Все команды завершились с кодом 0. Sync: **156 passed, 5 ignored** (2 unit + 8 history + 46 API + 88 prototype + 12 legacy). Live: **9 passed**, локальный mock WebSocket, временные профили дочерних процессов; outbox: **6 passed**, временная SQLite. Doc-tests: 0. Clippy — весь workspace и тестовые цели с `native-tests`, не запуск GUI.

`git diff --check` прошёл; проверены 197 локальных ссылок в шести затронутых документах, отсутствующих файлов/заголовков нет. Побайтовая сверка 263 файлов вне изменённой документации с базовой ведомостью этой задачи не обнаружила изменений или потерь; исходные правки пользователя сохранены.

Release stress, отдельный undo-preview, `scripts/check.sh`, ignored PostgreSQL E2E, GPUI, упаковка и deployment **не запускались**. [Замеры и случайные истории 18 декабря](editor-stress.md) — прежние результаты прототипа, не повторная приёмка этой копии и не показатели приложения.

## Диагностика до B1

`docker compose version` → v5.1.4, код 0. `docker info --format '{{.ServerVersion}}'` → код 1: daemon недоступен. `psql`/`pg_isready` есть в PATH. TCP-проверка loopback `55432`, `55433`, `8787`, `8788` не обнаружила слушателей; к БД не подключались. Docker/БД/приложение не запускали.

До B1 `DATABASE_URL`, `TEST_DATABASE_URL`, `COMPOSE_PROJECT_NAME`, `CARGO_TARGET_DIR`, `NERVEBOARD_DATA_DIR`, `NERVEBOARD_SERVER_URL` и переменные NervBot не были заданы. `.git`, `target`, `vendor/y-octo` не symlink, находятся внутри копии. Ранее порты/образ совпадали с исходным проектом, native helper игнорировал окружение. Эти конфигурационные риски исправлены в B1 ниже; bundle ID/Keychain остаются общими.

## B1: изоляция dev/test-контура

**22 декабря 2026 года, то же грязное рабочее дерево**, один субагент, без делегирования. Начальный `git status --short` проверен; существующие изменения пользователя не коммитились и не откатывались. Изменены только `.env.example`, `compose.yaml`, `scripts/native-smoke.py`, `scripts/accept-macos.sh`, новый `scripts/tests/test_native_database.py`, `crates/e2e/tests/network/main.rs`, `crates/e2e/README.md`, `README.md`, `docs/testing.md`, `docs/self-host.md`, `docs/implementation-plan.md` и этот handoff. Формат заметок, UI и исходный репозиторий не менялись.

- В основном Compose копии, **без override**, заданы `name: nerveboard2`, том `nerveboard2_postgres_data`, образ `nerveboard2-server:local`; единственные публикации — `127.0.0.1:55433 → 5432` и `127.0.0.1:8788 → 8787`. Внутренний порт сервера не менялся. Build context — именно `nerveboard_2`.
- `.env.example` согласован с Compose, содержит отдельный `target/dev/nerveboard2-client-a`. README запускает конкретный клиент с окружением внутри subshell, второй клиент — с `client-b`. Без этого окружения продуктовые defaults **не изолированы**. Старые данные/очереди не читались, не переносились и не удалялись.
- Общий native helper берёт `TEST_DATABASE_URL` из env, только при отсутствии — из `.env.example`. Пустое/небезопасное значение не заменяется fallback; явный loopback, PostgreSQL scheme, имя `_test`, без query/fragment, проверяются до SQL. `psql` не наследует `PG*`, включая перенаправляющий `PGHOSTADDR`. Поиск всех 13 внешних вызывающих `isolated_server` подтвердил общий путь; их отдельные UI-сценарии не запускались. `accept-macos.sh` использует тот же выбор вместо перезаписи env. E2E раньше проверял только непустое имя БД — теперь также отклоняет внешний/нетестовый URL до соединения.

### Проверки B1 без БД и GUI

```sh
docker compose --profile server config --format json
docker compose --env-file .env.example -p nerveboard2 --profile server config --format json
python3 -B -m unittest discover -s scripts/tests -v
bash -n scripts/accept-macos.sh
cargo test --offline --locked -p nerveboard-e2e
cargo fmt --all --check
cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests -- -D warnings
git diff --check
```

Оба Compose config прошли, JSON дополнительно проверен assertions по проекту/тому/образу/build context и **точному** набору loopback-публикаций: прежних host-портов нет. TCP-проверка `55433`/`8788` не нашла слушателей, это не резервирование портов; SQL не отправлялся. Python unit: **6 passed**, включая env > fallback, пустой/нетестовый/внешний URL, query overrides, отсутствие SQL/процесса при отказе и исключение `PG*` из окружения psql. `ast.parse` всех **17** Python-файлов в `scripts/`, двух встроенных Python-программ acceptance и Bash syntax прошли. Rust E2E: **2 URL-теста passed, 11 сетевых ignored**. Первый Rust-прогон: 1 passed/1 failed из-за представления IPv6 в SQLx как `[::1]`; исправлено, повтор успешен. Первый fmt после исправления IPv6 указал на форматирование одной строки; поправлено, финальный fmt прошёл. Strict workspace Clippy с `native-tests` прошёл. Проверены 105 локальных Markdown-ссылок/якорей в шести затронутых документах; `git diff --check` и отдельная проверка whitespace новых untracked-файлов задачи прошли.

Docker daemon не запускали и повторно не диагностировали: последний известный статус — недоступен. Контейнеры, PostgreSQL, приложение, ignored E2E, GPUI, `scripts/check.sh`, полный `accept-macos.sh`, packaging/deployment и внешние API **не запускались**. Compose config не является runtime-приёмкой и не создаёт том/сеть/контейнеры. Bundle ID `dev.nervboard.local`, имя `.app` и Keychain service `Nervboard.NervBot.v1` намеренно не менялись; до Launch Services/Keychain-прогонов нужна отдельная тестовая идентичность. В частности, пока не запускать `native-mods.py`, `native-settings-roles.py`, `native-nervbot.py`, bundle-helper и полный acceptance. Никаких реальных ключей и `--openrouter`.

## B2: контракт блочных команд LiveNote

**22 декабря 2026 года, то же грязное рабочее дерево**, один субагент, без делегирования. Начальный `git status --short` проверен; по переданному контексту diff B1 уже просмотрен оркестратором. Существующие изменения не откатывались и не коммитились. Поставляемые UI/сервер, `live/storage`, recovery и формат SQLite не переключены.

- В `crates/live/src/lib.rs` добавлен явный подготовленный `open_blocks` без persistence. Временный enum `Document` выбирает старый `Note` **либо** один `blocks::Editor`; второго долговечного редактора и full-text адаптера нет. Эту развилку удалить при совместном B5, не превращать в поддержку двух форматов.
- Новый `crates/live/src/commands.rs` содержит узкий контракт `Select/Insert/Replace/Split/MoveBefore/Undo/Redo`, непрозрачный `DisplayedRevision`, `BlockState` и резерв ID реплики. Семантика/ограничения API ведутся в [editor](editor.md#подготовленный-контракт-livenote-b2), не в сетевом контракте core: wire-сообщения не менялись. На входе последовательно обработать queued events, затем проверить токен; stale-команда ничего не изменяет сама. Проверяются и ревизии anchors. `ReadOnly`/архив блокируют запись, старые методы не обходят контракт.
- Переиспользован `transport`: reconnect/повтор ID+байтов/ACK не реализованы заново. Добавлен только запрет старого rebase/recover для подготовленного v1-входа: отказ сервера останавливает его с блоками/историей/pending в памяти. Это **не дисковый черновик** и не гарантия после drop. При нормальном reconnect редактор и история сохраняются.
- В существующем `sync::blocks::Editor` добавлен `merge` полного проверенного снимка с отдельным лимитом, без сброса истории и без разрешения чужому снимку продвигать наш client ID; `apply` по-прежнему принимает пакет. `check_selection` стал публичной немутирующей проверкой. Формат и реализация истории не менялись.
- Новые `crates/live/tests/live/blocks.rs` и unit-тесты commands, подключённые из существующего `crates/live/tests/live.rs`, покрывают один последовательный LiveNote, Unicode UTF-16, разделение/перенос/undo/redo при чужом вводе, повторную доставку, отсутствие peer-history/enqueue, stale envelope/anchors, read-only/архив, потерю ACK и остановку при отказе. Unit-тест сравнивает **точные байты снимка**, состояние/selection/историю и число enqueue при stale/локальном отказе; отдельно проверены ноль/занятый ID, две активные сессии и сохранение ID при reconnect. В существующий untracked `crates/sync/tests/block_history.rs` добавлена проверка полного снимка больше лимита пакета и отказа при конфликте локального ID; прежние тесты сохранены.

### Проверки B2 без БД и GUI

```sh
cargo fmt --all
cargo fmt --all --check
cargo test --offline --locked -p nerveboard-live -p nerveboard-outbox
cargo test --offline --locked -p nerveboard-sync
cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests -- -D warnings
git diff --check
```

Финальные результаты: live **17 passed** (3 unit + 14 mock/integration, из них 5 новых v1 mock); outbox **6 passed**; sync **157 passed, 5 ignored** (2 unit + 9 history + 46 API + 88 prototype + 12 прежнего формата); doc-tests — 0. Fmt и strict workspace Clippy с native-tests прошли. Первый strict Clippy остановился на `large_enum_variant` и `collapsible_if`; исправлены boxing прежнего варианта и условие, без `allow`/ослабления правил. Первый полный тестовый прогон до последнего unit-теста также проходил (live тогда 16 passed). Просмотрены diff отслеживаемых файлов и новые/ранее untracked-файлы B2; `git diff --check`, whitespace всех 12 файлов задачи и проверка 159 локальных ссылок/якорей в четырёх документах прошли. Проверки относятся к рабочему дереву, не к чистой ревизии и не к выпуску.

Исходный репозиторий, Docker/БД/Keychain/GPUI, внешние/платные API, ignored E2E, stress/release, packaging и deployment не трогались/не запускались. Прежние ограничения B1 остаются. Уникальность ID между процессами вероятностная (случайная часть UUIDv7), внутри процесса дополнительно обеспечивается живым резервом. История после открытия нового снимка пуста; при будущем восстановлении выбирать свободный ID после слияния всей очереди. Дисковое восстановление v1 этой задачей не проверено.

## B3.1: чистое восстановление FIFO v1

**22 декабря 2026 года, то же грязное рабочее дерево**, один субагент, без делегирования. Начальный `git status --short` проверен; существующие изменения сохранены, коммита/публикации нет. Добавлены только `crates/live/src/recovery.rs`, `crates/live/tests/recovery.rs`, экспорт модуля в `crates/live/src/lib.rs`; документация — `docs/editor.md`, `ARCHITECTURE.md`, `docs/implementation-plan.md`, этот handoff. `storage.rs`, transport, outbox, sync, UI и сервер в B3.1 не менялись.

- Публичный чистый `recover_blocks` принимает серверный снимок и непосредственно `&[StoredChange]`, возвращает проверенный слитый снимок и два заимствованных среза `replay`/`held`. Первый recorded rejection или ошибка общего merge удерживает целый FIFO-хвост. Исходные ID/байты/флаги не копируются в новые сетевые пакеты и не изменяются; операция в снимке — не ACK. Новых ID, команд, постоянного запасного редактора или журнала нет.
- Серверный `rejected` остаётся безусловным барьером даже при локально валидном новом снимке. Локальная ошибка относится только к данному merge и может проверяться заново над новым снимком. Ядро не снимает серверный флаг и не делает retry/ACK/retiring/archive; правила и контракт экспорта имеют одно основное место — [editor](editor.md#восстановление-fifo-v1-b31).
- Полный локальный снимок остановленной сессии — отдельный необязательный вход для читаемого черновика. Его точные байты и task UUID сохраняются; он не сливается с потенциально переполненным сервером. Без него результат явно маркирует только декодируемый префикс очереди, а не обещает текст из произвольных невалидных байтов. Ошибка локального снимка остаётся отдельным `Err` в draft, не теряя recovery/хвост и caller-owned входы. Читаемый экспорт не используется для редактирования.
- 11 новых тестов покрывают insert/split/move/task FIFO, все позиции отказа, исходные пакеты уже в snapshot/потерю ACK, независимый пакет за барьером, incomplete с зависимостью позже в FIFO, неверные codec/schema/пустые байты, точный лимит пакета и +1, реальную конкуренцию за лимит снимка, полный/частичный/невалидный локальный черновик, UTF-16/буквальный U+FFFC, неизменность входов и открытие нового Editor со свободным ID/пустой историей. Тесты не подключают production persistence.

### Проверки B3.1 без БД и GUI

```sh
cargo test --offline --locked -p nerveboard-live --test recovery
cargo fmt --all
cargo fmt --all --check
cargo test --offline --locked -p nerveboard-live -p nerveboard-sync -p nerveboard-outbox
cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests -- -D warnings
git diff --check
```

Сначала новые тесты предсказуемо не компилировались: отсутствовал модуль `recovery` (код 101). После реализации первый targeted-прогон — **10 passed**; добавлен тест точного лимита/границ отказа, финальный общий прогон — live **28 passed** (3 unit + 14 прежних mock/integration + 11 recovery), outbox **6 passed**, sync **157 passed, 5 ignored**; doc-tests — 0. После итогового упрощения чтения task embeds общий прогон повторён с теми же результатами. Fmt и strict workspace Clippy с native-tests прошли без ослабления правил. Просмотрены Git diff затронутых отслеживаемых файлов и полное содержимое новых recovery-файлов/плана; `git diff --check`, whitespace семи файлов задачи и 169 локальных Markdown-ссылок/якорей четырёх документов прошли. Проверки относятся к рабочему дереву, не к чистой ревизии или выпуску.

Исходный проект, Docker/БД/GUI/Keychain, внешние API, ignored E2E, stress/release, packaging/deployment не трогались/не запускались. На момент завершения B3.1 блокеров чистого ядра не было; дисковое сохранение локального снимка и удержание хвоста через закрытие/перезапуск ещё не были реализованы/проверены (отдельный результат B3.2 ниже). Прежние блокеры runtime из B1 сохраняются. `open_blocks` всё ещё непостоянный и при отказе сохраняет данные только в живой сессии.

## B3.2: дисковый контракт v1

**22 декабря 2026 года, то же грязное рабочее дерево**, один субагент, без делегирования. Начат с `git status --short`, прочитаны инструкции и профильные документы; существующие изменения сохранены. Коммита/публикации нет. Файлы задачи: `crates/outbox/src/lib.rs`, новый `crates/outbox/tests/local.rs`, `crates/live/src/storage.rs`, новый `crates/live/tests/storage.rs`, только реэкспорт `BlockStorage` в существующем `crates/live/src/lib.rs`, dev-dependencies в `crates/live/Cargo.toml` и соответствующие два элемента live в `Cargo.lock`; документация — `docs/editor.md`, `ARCHITECTURE.md`, `docs/implementation-plan.md`, этот handoff. Предыдущие изменения lock/sync/live/recovery сохранены; CRDT-формат, команды/история, production transport, UI и сервер не менялись.

- Outbox хранит один opaque snapshot и читаемый draft на точный `(server,user,page)`. `enqueue_with_snapshot` коммитит исходный пакет и полный local snapshot одной SQLite-транзакцией, `restore_local` читает их согласованно. Outbox не знает схему блоков. Полноту/валидность snapshot гарантирует владелец Editor; CAS-версия защищает от устаревшей записи другого writer, но не доказывает содержимое произвольных opaque-байтов. Полный контракт — [editor/B3.2](editor.md#дисковый-контракт-v1-b32).
- `save_draft` пишет в SQLite недеструктивно; rejected/tail остаются в `restore` с прежними ID/bytes/порядком. Устаревший export отвергается, новая snapshot-версия сбрасывает старый читаемый export. ACK удаляет только названный не-rejected пакет, snapshot/draft и остальная FIFO сохраняются. `archive` и enqueue без snapshot для snapshot-scope запрещены, чтобы случайный legacy-вызов не потерял held или полноту снимка. Существующую очередь без matching snapshot нельзя молча конвертировать. Таблица добавляется без изменения/удаления прежних данных и без импортёра.
- Публичный подготовленный `BlockStorage` использует **тот же общий FIFO-writer**, явный путь временного профиля и sticky failure. Соединение открывается/используется в фоне, каждый запрос удерживает handle; drop/reopen не обгоняет запись. После `restore` writer продвигает CAS-версию между queued командами; Push попадает в канал только после atomic commit. После ошибки последующие зависимые jobs не отправляются. При успешном FIFO-барьере snapshot включает все принятые до паузы команды; незаписанное при сбое диска не объявляется сохранённым.
- Новый недеструктивный draft не создаёт `.txt`/sidecar на каждую команду и пока не отображается в legacy `profile_status/latest_draft` или UI. Только SQLite/WAL, без секретов, пользовательского профиля, Keychain и внешних API. Второго постоянного Editor, full-text адаптера и журнала replay commands нет. Библиотечные тесты передают disk FIFO/snapshot прямо в `recover_blocks`; `open_blocks` по-прежнему **без persistence**, production v1 не подключён.

### Проверки B3.2 без PostgreSQL и GUI

```sh
cargo test --offline --locked -p nerveboard-live -p nerveboard-outbox -p nerveboard-sync
cargo fmt --all --check
cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests -- -D warnings
git diff --check
```

Финальный общий прогон: live **33 passed** (3 unit + 14 mock/integration + 11 recovery + 5 новых storage), outbox **13 passed** (1 новый unit с реальным `SQLITE_FULL`, 6 новых local, 6 прежних), sync **157 passed / 5 ignored**; doc-tests — 0. Strict workspace Clippy с `native-tests`, fmt и diff-check прошли. Новые 12 тестов работают только с временными синтетическими профилями: отказ при записи обеих половин пары и draft, snapshot mutation rollback, stale версия/export, отсутствие отправки и half-state при ошибке, FIFO со всеми queued командами после immediate drop/reopen, process exit без destructors с существующим WAL, rejected/tail после draft/reopen, targeted ACK, изоляция по каждой оси scope, восстановление через `recover_blocks` и открытие Editor без истории/selection.

Первый targeted-запуск с `--locked` остановился до компиляции: понадобились dev-зависимости `tempfile`/`rusqlite`, уже имеющиеся в lock/cache. Lock обновлён **офлайн**, без скачивания пакетов; все финальные проверки снова с `--offline --locked`. В первом targeted-прогоне live/storage: 5 passed, outbox/local: 5 passed / 1 failed — тест неожиданного process exit сам преждевременно дропал временный Outbox и удалял WAL; исправлено удержание handle до `process::exit`. Повторный полный прогон выше прошёл, тест теперь проверяет uncheckpointed WAL. Ошибки SQL-триггеров — управляемая инъекция; `max_page_count` отдельно даёт настоящий `SQLITE_FULL`, не заполняя диск. Падение питания/ошибки конкретного накопителя не моделировались.

Просмотрены diff затронутых отслеживаемых файлов и полное содержимое двух новых тестовых файлов. Проверены 180 локальных Markdown-ссылок/якорей четырёх документов и whitespace новых тестов. Проверки относятся к рабочему дереву, не к чистой ревизии/выпуску. Исходный репозиторий, Docker/PostgreSQL/GUI/Keychain/внешние API, ignored E2E, stress/release, packaging/deployment не трогались/не запускались. Runtime-блокеры B1 сохраняются; дисковый API не заменяет будущую интеграционную проверку persistent v1-open/transport.

## B3.3: persistent block open и transport

**22 декабря 2026 года, то же грязное рабочее дерево**, один субагент, без делегирования. Начат с `git status --short` и обязательных документов; все существующие изменения сохранены, коммита/публикации нет. Файлы задачи: `crates/live/src/{lib,commands,storage,transport,recovery}.rs`, подключение нового модуля в существующем `crates/live/tests/live/blocks.rs`, новый `crates/live/tests/live/blocks/persistent.rs`, счётчик pending в `crates/outbox/src/lib.rs`; документация — `docs/editor.md`, `docs/testing.md`, `ARCHITECTURE.md`, `docs/implementation-plan.md`, этот handoff. `recovery.rs` изменён только для внутренней видимости готового readable-export, не алгоритма. Manifest/lock, формат sync, vendor, production caller, сервер и GPUI не менялись.

- `LiveNote::open_blocks_persistent(client,runtime,access,Scope,PathBuf)` принимает явный SQLite-файл профиля и использует готовые B3.1/B3.2 напрямую. Нет нового recovery, воспроизведения команд, full-text адаптера, запасного долговечного Editor или новой дисковой схемы/конвертации. При первом серверном snapshot — scoped restore и допустимый FIFO-префикс, только потом свободный ненулевой ID единственного Editor. Restart без history/selection, reconnect сохраняет ID/undo. Snapshot-only не заменяет свежий сервер.
- Каждая принятая команда с пакетом передаёт owned полный snapshot всех её предшественников в атомарный enqueue; Push выходит только после commit. V1 окно отправки **1** (legacy — прежние 16): иначе уже отправленный хвост мог бы обойти отказ. ACK — только ID отправленного на этом socket пакета; held/unsent/повтор/наличие в snapshot не подтверждают очередь.
- На явный Error отправленного v1-пакета reject ставится в writer до первого await и коммитится до объявления паузы. Затем владелец блокирует ввод и отдаёт читаемый текст; **после его сигнала** FIFO-read ждёт все принятые jobs. `save_draft` недеструктивно пишет текст в SQLite по последней версии snapshot, включая task UUID. Отказ/исходные bytes/ID/весь tail сохраняются после drop/reopen; независимый хвост также не обходит барьер. Серверный отказ автоматически не снимается и не retry-ится даже для временного кода write-response; сетевой обрыв без ответа повторяет прежний пакет. Разрешение причины остаётся отдельной задачей.
- `LiveState.held` входит в `pending`; `ready=false`/ошибка сохраняют честный остановленный статус даже при ACK допустимого префикса. `draft_durable` становится true только после commit читаемого экспорта. Ошибка диска sticky и прекращает зависимые jobs/transport; незаписанный текст остаётся в памяти с false, не обещается после crash. Счётчик профиля также включает held/rejected snapshot-scope, не меняя прежний файловый список drafts. ReadOnly/архив не посылают восстановленную очередь; legacy queue без snapshot не усыновляется. Полный контракт — [editor/B3.3](editor.md#persistent-block-open-и-transport-b33).

### Проверки B3.3 без PostgreSQL/GUI

```sh
cargo fmt --all
cargo fmt --all --check
cargo test --offline --locked -p nerveboard-live -p nerveboard-outbox -p nerveboard-sync
cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests -- -D warnings
git diff --check
```

Финальный общий прогон: live **47 passed** (4 unit + 27 live mock/integration + 11 recovery + 5 storage), outbox **13 passed**, sync **157 passed / 5 ignored**; doc-tests — 0. В B3.3 добавлены **13 loopback persistent-тестов + 1 unit**; прежние B2/recovery/storage/outbox/sync проверки не удалены и не ослаблены. Проверены immediate drop/reopen, исходные ID/bytes/FIFO и отсутствие дублей после потери ACK, snapshot/restored state и пустая история, reconnect/undo, отказ после успешного префикса с burst из 20 ещё не отправленных команд и полный restart, отказ до обработки паузы владельцем, допустимый префикс и независимый held-хвост, task UUID в live/disk draft, ACK для queued-but-unsent/held/повторного ID, read-only/архив, изоляция scope по всем трём осям, malformed JSON и лимит серверного snapshot, локальный merge-барьер и недекодируемый draft.

Unix-тест настоящей ошибки записи запускает только свой тест в дочернем процессе через Python с `RLIMIT_FSIZE=128 КиБ`/ignored `SIGXFSZ`: модель принимает две команды, SQLite возвращает **`disk I/O error`**, transport не передаёт ничего, память хранит весь текст с `draft_durable=false`. После выхода дочернего процесса проверено отсутствие и пакета, и snapshot в восстановленном SQLite. Диск не заполнялся, ограничения родителя не менялись. Отдельно инъецирован отказ записи читаемого draft: исходная FIFO/snapshot неизменны, текст доступен в памяти и не назван durable. Прежний outbox-тест реального `SQLITE_FULL` также прошёл. Сбой питания/физический отказ накопителя не моделировались.

Первые targeted-прогоны (сначала 6, затем 11 persistent-тестов) прошли. Первый strict Clippy остановился на `useless_vec` в новом тесте scope; заменено массивом. После усиления commit-before-send assertion ещё один strict-прогон нашёл `cloned_ref_to_slice_refs`; использован `slice::from_ref`. Без allow/ослабления правил. Финальные общие тесты и strict workspace Clippy с `native-tests`, fmt и diff-check прошли. Просмотрены diff затронутых отслеживаемых файлов и полное содержимое новых/ранее untracked-файлов задачи; проверены **198 локальных Markdown-ссылок/якорей пяти документов** и whitespace **13 файлов** задачи. Результаты относятся к рабочему дереву, не чистой ревизии/выпуску.

Исходный проект, Docker/PostgreSQL/GUI/Keychain, реальные данные, внешние/платные API, ignored E2E, stress/release, packaging/deployment не трогались/не запускались. Локальные mock WebSocket и временные профили не являются приёмкой production server/UI. Runtime-блокеры B1 и запрет bundle/Keychain-прогонов остаются.

## B4: серверный v1-срез

**22 декабря 2026 года, то же грязное рабочее дерево**, один субагент, без делегирования. Начат с `git status --short`, прочитаны AGENTS/README/handoff/план/стандарты/testing/security, ARCHITECTURE/core и ADR-0001/0003/0004/0005. Предыдущие изменения сохранены, коммита/публикации нет. **Code-ready; runtime acceptance не закрыта.**

Файлы кода: `apps/server/src/realtime/changes.rs`, `apps/server/src/realtime.rs`, `apps/server/src/resources.rs`, новый `apps/server/src/realtime/changes/tests.rs`; только dev-зависимость `y-octo` в `apps/server/Cargo.toml` и соответствующий один элемент server в `Cargo.lock`; `crates/e2e/tests/network/pages.rs`, новый `crates/e2e/tests/network/pages/v1.rs`. Документация: README, ARCHITECTURE, core README, E2E README, editor/testing/roadmap/implementation-plan/handoff и статусы ADR-0004/0005. Прежние lock/live/sync/vendor и все прочие пользовательские изменения сохранены. Production LiveNote/GPUI, CRDT-формат и миграции БД не менялись.

- В существующем `spawn_blocking` сервер вызывает `blocks::merge_snapshot` через реально используемый pure `merge_update`: общий код проверяет структуру/полноту/оба размера **до возврата**. Удалён старый post-merge length check; `SnapshotTooLarge` отображается в `page_full`, остальные ошибки — в `invalid_update`. Размер входящего пакета по-прежнему проверяется до SQL. Нет нового хранилища/версии/конвертации/legacy compat.
- HTTP и initial WS-open используют один `resources::snapshot_update`: только пустые stored bytes превращаются в непустой v1-снимок общего абзаца `p`, без SQL-записи/роста revision. Пустой push недопустим. Metadata-only события переименования/архива сохраняют `[]` по прежнему контракту. Непустые старые данные не конвертируются; для согласованного запуска нужны отдельные чистые данные и новые профили, прежние не удаляются.
- Сохранены page `FOR NO KEY UPDATE`, dedup ID/точных исходных bytes, original revision, атомарный snapshot/change/revision и post-commit broadcast. Обнаружена и закрыта гонка dedup ACK: ожидание page lock ранее обходило повторную проверку write role/session. Теперь общий для нового push и duplicate ACK метод держит обе актуальные роли и session `FOR SHARE` до commit. Reader не получает ACK записи, archive разрешает только ACK ранее принятого пакета при текущем write grant. Поведение обычного role-race отказа сохранено: ошибка без записи, не принудительное отключение reader.
- Четыре новых server unit используют тот же merge boundary, не отдельную модель теста: общий пустой абзац/конкурентный первый ввод; codec/truncated/trailing/schema/legacy/incomplete с partial change и неизменностью принятого снимка; retry после зависимости; точные бинарные update/snapshot limits и +1, включая настоящий `SnapshotTooLarge` при merge. Dev-зависимость использует уже существующий workspace-patched y-octo, ничего не скачивалось.
- Четыре существующих `pages::` сетевых сценария адаптированы на `blocks::Editor`, не full-text adapter: concurrent input/undo/restart/original ACK, archive, reader/session и смена write/read access. Новые три сценария — refusal без snapshot/revision/change row/broadcast; original-revision dedup и ID-other-bytes conflict после структурного split; конкуренция за место с `page_full`; 8 вариантов page-lock race (session/space role/workspace role/membership × новый push/duplicate ACK). Гонка ждёт фактического lock wait через `pg_blocking_pids`. Это **скомпилированные, но не выполненные** проверки. Near-full fixture отдельно реально проверена nonignored без БД: каждый локальный пакет помещается, union отклоняется, следующий допустимый marker помещается. `PageSocket` сам не отправляет oversized packet, поэтому +1 для сервера проверен в server unit, а E2E честно проверяет локальный отказ, не выдаёт его за серверный ответ.

### Проверки B4 без PostgreSQL/GUI

```sh
cargo test --offline -p nerveboard-server
cargo fmt --all
cargo test --offline --locked -p nerveboard-server -p nerveboard-sync -p nerveboard-live -p nerveboard-outbox -p nerveboard-e2e
cargo fmt --all --check
cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests -- -D warnings
git diff --check
```

Первый targeted server-прогон прошёл и офлайн добавил уже имеющуюся `y-octo` в server lock-list (без загрузки); все последующие прогоны с `--offline --locked`. Финальные результаты: **server 12 passed / 1 ignored** (9 lib + 1 main + 2 HTTP guards; space-transfer ignored), **live 47 passed** (4 + 27 + 11 + 5), **outbox 13 passed**, **sync 157 passed / 5 ignored**, **E2E 3 passed / 14 ignored** (два URL-предохранителя + новый pure v1 fixture). Doc-tests — 0. Общий прогон повторён после финальных изменений с теми же результатами. Fmt, strict workspace Clippy с native-tests и diff-check прошли без `allow`/ослабления правил. Это рабочее дерево, не чистая ревизия и не выпуск; компиляция native-tests не запускает GUI.

Readonly-диагностика: `docker info --format '{{.ServerVersion}}'` → **exit 1, daemon недоступен**. `initdb`, `pg_ctl`, `postgres` есть в PATH `/opt/homebrew/bin`, разрешаются в `/opt/homebrew/Cellar/postgresql@14/14.19/bin`; каждое `--version` → **PostgreSQL 14.19 (Homebrew)**. В проверенных `opt/postgresql@18`, `@17`, `@16`, `libpq` серверных бинарников нет. Это только наличие файлов/версия, не совместимость миграций или разрешение старта. Никаких `initdb`/start/SQL/подключений к существующей БД не выполнялось.

Просмотрены Git diff затронутых отслеживаемых файлов и полное содержимое новых тестов/плана/ADR-0005. Проверены **304 локальные Markdown-ссылки/якоря 11 документов** и whitespace обоих новых Rust-файлов; отсутствующих путей/якорей нет. Итоговый `git status --short` сохраняет прежнее грязное дерево; новые файлы задачи только в двух узких тестовых подкаталогах. Исходные пользовательские правки не откатывались.

**Blocked/ignored:** PostgreSQL-серверные/сетевые проверки B4, включая новые race/no-broadcast тесты, не запускались. После отдельной окруженческой задачи и разрешения своей синтетической БД — `cargo test --offline --locked -p nerveboard-e2e pages:: -- --ignored` с безопасным `TEST_DATABASE_URL` и уникальной схемой helper. Полный ignored-набор пока несовместим: `live::`, `recovery::`, `links::` и их `pages::write_note` намеренно legacy до B5. Docker/PostgreSQL/GUI/Keychain, внешние API, реальные данные, stress/release, packaging/deployment и полный acceptance не запускались. Базы/очереди/профили не читались/не удалялись; исходный проект не тронут.

## B5.1: сетевые E2E и фикстуры v1

**22 декабря 2026 года, грязное рабочее дерево**, один субагент без делегирования, коммита/публикации. Начальный `git status --short` и обязательные документы прочитаны, исходные изменения сохранены. **Завершена code/test migration, runtime `blocked`**, не приёмка приложения. Серверный B4 merge/dedup/role-race и его тесты не переписывались; production LiveNote/GPUI и прежние sync/gpdoc unit-тесты не удалялись/не переключались.

Файлы кода: `crates/e2e/tests/network/{live,recovery,links,pages}.rs`, новый `crates/e2e/tests/network/recovery/ack.rs`; manifest `crates/e2e/Cargo.toml`, только dependency-list E2E в `Cargo.lock`. `main.rs` изучен, его готовый изолированный сервер/restart/schema helper переиспользован без изменений. Документы: `README.md`, `ARCHITECTURE.md`, `crates/{core,e2e}/README.md`, `docs/{testing,editor,roadmap,implementation-plan,handoff}.md`.

- `pages::write_note` удалён, вместо него узкий `insert_text(client,page,block,offset,text)` через v1 Editor/свободный ID и точный ACK; это не full-text adapter. Все положительные сетевые note fixtures теперь v1. Единственный legacy snapshot в E2E остался намеренной отрицательной B4-проверкой. `nerveboard-links` больше не нужен тестам: `links::` вставляет embedded UUID через `Editor::insert_task` и сверяет полные блоки/UTF-16 offsets/tasks, тот же UUID на board/после restart, archive/roles/hidden Space. Дополнительно ReadOnly persistent LiveNote отклоняет ввод без изменения состояния/enqueue.
- `live::` открывает **два `open_blocks_persistent`** с явными Scope и временными профилями авторов; insert/split/move без await до peer input, undo/redo обоих авторов и сохранение чужого текста. Проверяет полные Block (ID/order/text/tasks/kind/bold), историю, pending/held/error/revision, отдельную страницу в том же профиле, reopen с пустой историей/selection и пустые scoped FIFO после ACK. Не использует `LiveState.text` как адаптер, явно требует его пустоты.
- Process recovery делает три команды insert/split/move офлайн. До `process::exit(0)` отдельный SQLite connection обязан увидеть **все три пакета и полный matching snapshot**, не просто text/pending. Родитель сохраняет исходную LocalState, даёт Bob изменить старую страницу, перезапускает real router/pool на том же зарезервированном порту и новый клиентский процесс с тем же явным `RECOVERY_PROFILE`/Scope. Applied каждого FIFO-пакета сравнивается с исходными change_id/bytes; после ACK — полные блоки/порядок, revision 5, пустая FIFO и прежний local snapshot, одна SQL-строка с точными bytes на исходный ID. Пользовательский/default data-dir не используется.
- Новый `recovery::ack::` — delivery-only WebSocket relay к настоящему серверу, не mock ACK/merge. Удерживает первый ACK после реального commit, фиксирует каждый фактический Push, сверяет durable SQLite pair до ACK, разрывает соединение и проверяет точный повтор ID/bytes, два сошедшихся LiveNote, единственную SQL-строку/revision и сохранённые undo/redo при reconnect.
- Новый held-сценарий получает настоящий `forbidden` на восстановленной очереди и проверяет недеструктивный durable SQLite-draft с task UUID. Rejected и **весь** tail, включая независимый пакет, остаются с исходными ID/bytes/порядком; `pending == held == 3`, ready/connected false и error, никакого archive/auto-clear/retry/descendant обхода. После drop/reopen Editor показывает только разрешённый префикс (серверный пустой блок), полный локальный текст — в draft, история пуста; disk state неизменна. В том же файле очереди другого server/user/page остаются точными, обе server pages без новых revision/change rows.

### Проверки B5.1 без PostgreSQL/GUI

```sh
cargo fmt --all
cargo fmt --all --check
cargo test --offline --locked -p nerveboard-e2e -p nerveboard-server -p nerveboard-live -p nerveboard-sync -p nerveboard-outbox
cargo test --offline --locked -p nerveboard-e2e --no-run -- --ignored
cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests -- -D warnings
git diff --check
```

Результаты: **E2E 3 passed / 16 ignored**, **server 12 passed / 1 ignored**, **live 47 passed**, **outbox 13 passed**, **sync 157 passed / 5 ignored**, doc-tests 0. Относительно B4 добавлены два ignored-сценария; существующие live/recovery/links переписаны на v1 без удаления их существенных проверок. Все ignored E2E отдельно скомпилированы, **ни один не запускался**. Strict workspace Clippy с `native-tests` прошёл; это компиляция desktop/tests, не запуск GUI. Первый strict-прогон нашёл два `cloned_ref_to_slice_refs`; исправлены через `slice::from_ref`, без allow. Один промежуточный fmt-check обнаружил многострочный assertion после правки; финальное форматирование исправлено.

Для JSON relay добавлена только dev-зависимость E2E `serde_json.workspace`, уже имевшаяся в lock/cache; удалена ненужная dev-зависимость `nerveboard-links`. Первые targeted `cargo test --offline -p nerveboard-e2e [--no-run]` обновили **только список зависимостей E2E** в lock без загрузок/новых версий. Предыдущие lock-правки live/server/sync/vendor сохранены; финальные команды с `--offline --locked`.

Перед завершением просмотрены diff и новый ACK-relay; проверены whitespace и **297 локальных Markdown-ссылок/якорей девяти документов**, отсутствующих путей/якорей нет. Побайтовая сверка исходной ведомости **346 файлов** показала изменения только в перечисленных **15 существующих файлах** и один новый `recovery/ack.rs`; остальные исходные файлы неизменны. Это рабочее дерево, не чистая ревизия/выпуск. Исходный nerveboard, Docker/БД/GUI/Keychain, внешние API/реальные данные, ignored runtime, stress/release, packaging/deployment и полный acceptance не трогались/не запускались. Ни новый сервер, ни synthetic PG14 в этой задаче не поднимались.

## B5.2: runtime-попытка на изолированном PG14

**22 декабря 2026 года, macOS 27.0.1 ARM64, Rust 1.100.1, грязное дерево поверх `327fe7e`.** Один субагент, без делегирования, коммита/публикации. Начат с `git status --short` и обязательных документов; сохранена SHA-256 ведомость 347 исходных файлов в `target/verification/b5.2-20261222-c1c6316c/baseline.json`. Production Rust, SQL-миграции, зависимости, E2E fixtures/helpers/assertions и UI **не менялись**. Изменения задачи — актуальные статусы в README/ARCHITECTURE, core/E2E README, editor/testing/roadmap/technical-debt/implementation-plan и этом handoff; новый воспроизводящий runner находится только в ignored `target`.

### Окружение и изоляция

- Readonly `docker info --format '{{.ServerVersion}}'` → **exit 1**, daemon недоступен. Docker не запускался; контейнеры/тома/сети не создавались и не изменялись. **Compose PostgreSQL18 по-прежнему blocked**, его принадлежность/свободные порты предстоит проверить перед будущим стартом, существующий неясный том использовать нельзя.
- Найденные `/opt/homebrew/bin/{initdb,pg_ctl,postgres,psql,createdb}` разрешаются в **`/opt/homebrew/Cellar/postgresql@14/14.19/bin/`**, каждая проверенная версия — **14.19 (Homebrew)**. Для старта использован этот точный каталог, не сервис Homebrew и не существующий кластер.
- Создан **новый** `target/e2e-pg14-480be9ee0c1d/` (`mkdir exist_ok=False`, mode 0700): `data`, `socket`, `postgres.log`, bootstrap password/пустой pgpass — внутри. Синтетические bootstrap `b52_bootstrap` и login `b52_runner`, отдельная БД **`b52_480be9ee0c1d_test`**, пароль одноразовый. Тесты используют nonsuperuser-владельца этой новой БД. Реальные БД/профили/Keychain не читались; `PG*`, `DATABASE_URL`, `TEST_DATABASE_URL`, `RECOVERY_*` из родительского env исключены. `psql -X -w`, свой пустой pgpass/service-dir, credentials не записаны в argv/логи.
- `initdb -D …/data -U b52_bootstrap --pwfile …/bootstrap-password --auth-local=scram-sha-256 --auth-host=scram-sha-256 --encoding=UTF8 --locale=C`; старт **`pg_ctl -D …/data -l …/postgres.log -o '-h 127.0.0.1 -p 60514 -k …/socket -c unix_socket_permissions=0700 -c logging_collector=off' -w -t 30 start`**. Порт выбран через bind loopback `:0`, повторно проверен свободным непосредственно перед стартом. `SHOW` подтвердил только **`127.0.0.1:60514`**, нужные data/socket, новую `_test` БД; readiness — штатный `pg_ctl -w`, без фонового polling инструмента.
- Перед запуском прочитаны `network/main.rs`, все network-модули/relay/process helper и `server/tests/space_transfer.rs`: E2E проверяет URL до подключения, уникальная `nerveboard_e2e_<uuid>`/строгий search_path/cleanup при error/panic/timeout. Server-тест проверяет `_test` и использует свою `transfer_<uuid>`/cleanup при error/panic; более слабый URL guard не использован для обхода — runner передаёт только свой явный URL. `TEST_DATABASE_URL=postgres://b52_runner:<synthetic>@127.0.0.1:60514/b52_480be9ee0c1d_test`, без query/fragment/defaults. Production `DATABASE_URL` не задан.

### Реальные команды и результат

Из корня копии выполнен foreground runner с `try/finally`:

```sh
python3 -B target/verification/b5.2-20261222-c1c6316c/run-pg14.py
# Внутри: только новый кластер, затем две команды с явным TEST_DATABASE_URL:
cargo test --offline --locked -p nerveboard-e2e -- --ignored --test-threads=1
cargo test --offline --locked -p nerveboard-server --test space_transfer -- --ignored --test-threads=1
```

| Команда | Runtime-результат | Время |
| --- | --- | --- |
| Весь ignored E2E | **0 passed / 16 failed / 0 ignored / 3 filtered**, exit **101** | test binary **1.67 s**, subprocess с компиляцией **19.471 s** |
| Server `transfer_space_ownership` | **0 passed / 1 failed / 0 ignored**, exit **101** | test binary **0.14 s**, subprocess с компиляцией **6.161 s** |

**Единая причина всех 17 отказов:** `while executing migration 6: syntax error at or near "("` (PostgreSQL location `line 1180`, SQL character 211). Это [миграция `0006_issue_assignees.sql`, строка 5](../apps/server/migrations/0006_issue_assignees.sql): **`ON DELETE SET NULL (assignee_id)`**, несовместимая с PG14.19. Серверный журнал содержит точный SQL и ошибку; это не опечатка test fixture, не таймаут и не assertion редактора. Миграции не патчились/не пропускались, локальный SQL-shim/подмена migrator не добавлялись. Нет оснований объявлять production defect на целевом PG18 по отказу PG14; поддержка PG14 этой попыткой **не подтверждена**.

Сетевые assertions **не достигнуты ни в одном сценарии**: v1 limits/no-write/no-broadcast/dedup/conflict/восемь role-session races; persistent split/move/peer/undo/redo; process/server restart; lost-ACK relay; held-tail/durable draft/task UUID/scope; links/board/archive/roles; server ownership race. Запуск test binary и реальная ошибка миграции не выдаются за успешную runtime-приёмку B4/B5.1. Сервер и native GUI не запускались отдельно, платные/внешние API не использовались.

### Остановка, артефакты и проверки

`finally` выполнил **`pg_ctl -D <этот новый data> -m fast -w -t 30 stop`**, exit 0. Собственный postmaster PID **81369** завершён; журнал заканчивается `database system is shut down`. `pg_ctl -D … status` → **exit 3, `no server running`**, `postmaster.pid` отсутствует, TCP `127.0.0.1:60514` не принимает соединения. После тестов в новой БД остались только `information_schema`/`public`, в `public` **0 таблиц**, ни `nerveboard_e2e_*`, ни `transfer_*` схем нет. Общие PostgreSQL службы не стартовали/не останавливались. **Каталог кластера сохранён**, существующие каталоги/данные/контейнеры/тома не удалялись.

Все логи: **`target/verification/b5.2-20261222-c1c6316c/`**:

- `480be9ee0c1d-e2e-ignored.log`, `480be9ee0c1d-server-ignored.log` — все test names, ошибки/counts/времена;
- `480be9ee0c1d-runner.log`, `480be9ee0c1d-summary.json`, `480be9ee0c1d-{isolation-before,isolation-after,stop,stopped-status}.log` — точные команды, принадлежность и остановка;
- `docker-info.log`, `480be9ee0c1d-*-version.log`, `fmt-check.log`, `nonignored.log`, `runner-syntax.log` — диагностика и дополнительные проверки;
- PostgreSQL-журнал — **`target/e2e-pg14-480be9ee0c1d/postgres.log`**. Повтор runner всегда создаёт **другой** кластер/порт/БД, не поднимает этот сохранённый каталог; на PG14 снова ожидается тот же отказ, повтор сейчас не требуется.

Первый runner вернул 0 после успешного shutdown, но сохранил **обе cargo returncode 101**; этот код wrapper не считается успехом тестов. После анализа исправлена только агрегация exit status в новом target-runner (теперь ненулевой test code возвращается после `finally`), AST-проверка прошла; БД повторно не запускалась. Harness/production-код репозитория не исправлялся. После runtime выполнены `cargo fmt --all --check` и `cargo test --offline --locked -p nerveboard-e2e -p nerveboard-server`: **fmt OK**, E2E **3 passed / 16 ignored**, server **12 passed / 1 ignored**. Это отдельные nonignored-проверки, не замена двух красных runtime-команд. Rust не менялся, strict Clippy B5.2 повторно не запускался; предыдущий результат B5.1 выше сохраняет свою область проверки.

Перед завершением просмотрены Git diff и итоговый план. `git diff --check`, whitespace 10 затронутых документов и **320 локальных Markdown-ссылок/якорей** прошли. Сверка 347 исходных файлов с baseline обнаружила изменения **только этих 10 документов**, без пропавших/новых nonignored-файлов или изменений production/tests/vendor/lock. Итоговые `final-verification.json`, `diff-check.log`, `final-status.txt` лежат в том же каталоге логов. Дополнительно проверены отсутствие PID 81369, `postmaster.pid` и слушателя 60514; свой каталог сохранён. Исходный проект не затрагивался.

## B5.2b: runtime-приёмка на изолированном PG18

**22 декабря 2026 года, macOS 27.0.1 ARM64, Rust/Cargo 1.100.1, грязное дерево поверх `327fe7e`.** Один субагент без делегирования, коммита/публикации. Начат с `git status --short` и обязательных документов; SHA-256 baseline **347 файлов** — `target/verification/b5.2-pg18-63ee22c57377/baseline.json`. Production Rust, SQL-миграции, зависимости Cargo, helpers/fixtures/assertions/timeouts не менялись. Изменена только документация; runner/wrapper и dev toolchain находятся в ignored `target`. PG14 не переиспользовался/не удалялся, Docker Desktop/daemon и общие службы не запускались.

### Доверенная локальная toolchain

Read-only поиск не нашёл PG18. `HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_ANALYTICS=1 brew info --json=v2 postgresql@18 …` и **`brew fetch --force-bottle postgresql@18`**, затем **`brew fetch --force-bottle icu4c@79 openssl@4`** дали Homebrew/core bottles `arm64_golden_gate` из **`https://ghcr.io/v2/homebrew/core/`**. Штатная проверка `brew fetch` дополнена независимым SHA-256 сравнением с `brew info`; архивы проверены на выход путей/ссылок из target до extraction. Полные URL с digest, cache paths и версии — `downloads.json`, исходные метаданные — `brew-info.json` в каталоге логов.

| Bottle | SHA-256 |
| --- | --- |
| PostgreSQL **18.7** (`postgresql/18/blobs/sha256:…`) | `50d1ee512ef7b30ff5faa6f4fd4d76bca286f34bfbab23b0b8a929651e2fff4f` |
| ICU **79.1** (`icu4c/79/blobs/sha256:…`) | `8499235357ff52424e3fcc647a6ce57050af9f10904554df90319e6a088f665d` |
| OpenSSL **4.1.1** (`openssl/4/blobs/sha256:…`) | `a7fa87b8faa4ae940da7f0f02121d5f6fbfe9927902ee34b74b89b370ac06d33` |

Точный **BIN**: `target/toolchains/b5.2-pg18-63ee22c57377/Cellar/postgresql@18/18.7/bin/` относительно корня этой копии. `postgres`, `initdb`, `pg_ctl`, `psql`, `createdb --version` подтвердили **18.7 (Homebrew)**. ICU/OpenSSL извлечены в соседние `icu4c@79/79.1` и `openssl@4/4.1.1`. Прочие зависимости только read-only из установленных Homebrew: gettext 1.0, krb5 1.22.1, readline 8.3.3, lz4 1.11.1, zstd 1.6.0 и их транзитивные библиотеки; точные пути/хеши использованных файлов — `toolchain-verification.json`.

Два первых **environment-only** запуска не дошли до старта БД/тестов: `b04968c31931` — дочерний `/bin/sh` в initdb не сохранил process-local DYLD, `libintl` symbol error; `ac25e8e4d7dc` — ещё не согласованное расположение compiled-in share/timezone. Для окончательного размещения сохранён штатный suffix **`Cellar/postgresql@18/18.7`**, только внутри toolchain созданы `share/postgresql@18` и `lib/postgresql@18` symlinks к извлечённым каталогам. Неизменённый Mach-O `postgres` сохранён как **`postgres-bottle`**, соседний короткий shell-wrapper `postgres` задаёт только process-local `DYLD_LIBRARY_PATH` и exec этого файла, чтобы initdb/pg_ctl могли запускать его дочерним процессом. Не менялись Mach-O, подписи, quarantine/Gatekeeper, SIP, глобальные PATH/symlinks/services; `brew install`, sudo и post-install не выполнялись. Bottle сообщает build target macOS 27.2; на этой 27.0.1 фактические initdb/runtime/tests прошли, это не обещание поддержки иных машин. Побайтово сверены **3625 PG + 264 ICU + 1083 OpenSSL файлов** с проверенными архивами, включая `postgres-bottle`; runner AST и wrapper `sh -n` прошли. Неуспешные каталоги/логи сохранены; initdb сам убрал только созданный им незавершённый data второго запуска.

### Изоляция, команды, actual assertions

Окончательный runner **`python3 -B target/verification/b5.2-pg18-63ee22c57377/run-pg18.py`** создаёт каждый раз **новый** каталог `mkdir(exist_ok=False,0700)` и никогда не поднимает прежний. Успешный кластер — **`target/e2e-pg18-978b40b203c5/`**, `data`, `socket`, `postgres.log`, pwfile/пустой pgpass внутри. Одноразовые синтетические bootstrap **`b52b_bootstrap_test`**, nonsuperuser **`b52b_runner_test`**, БД **`b52b_978b40b203c5_test`**; чужие PG/env/database/profile значения исключены, пароль только stdin/env/локальный mode-0600 pwfile, не argv/логи. Никаких реальных данных, UI/Keychain или продуктовых внешних API.

`initdb -D <OWN>/data -U b52b_bootstrap_test -L <toolchain>/share/postgresql --pwfile <OWN>/bootstrap-password --auth-local=scram-sha-256 --auth-host=scram-sha-256 --encoding=UTF8 --locale=C`; **`pg_ctl -D <OWN>/data -l <OWN>/postgres.log -o '-h 127.0.0.1 -p 61402 -k <OWN>/socket -c unix_socket_permissions=0700 -c logging_collector=off' -w -t 30 start`**. Свободный loopback-порт выбран bind `:0`, перепроверен перед стартом. `SHOW` подтвердили **18.7**, точные data/socket и **только `127.0.0.1:61402`**.

До запуска повторно проверены helpers `network/main.rs` и `server/tests/space_transfer.rs`: уникальные `nerveboard_e2e_<uuid>` / `transfer_<uuid>`, только свой search_path, cleanup при ошибке/panic (E2E также timeout), E2E URL guard до connect. Server helper слабее ограничивает URL; runner передаёт только свой полный явный loopback `_test` URL nonsuperuser-владельца. Никакого изменения схемы/assertions/таймаутов для зелёного результата.

| Реальная команда с явным `TEST_DATABASE_URL` собственного кластера | Итог | Длительность binary / subprocess |
| --- | --- | --- |
| `cargo test --offline --locked -p nerveboard-e2e -- --ignored` | **16 passed / 0 failed / 0 ignored / 3 filtered**, exit **0** | **8.20 s / 25.082 s** |
| `cargo test --offline --locked -p nerveboard-server --test space_transfer transfer_space_ownership -- --ignored` | **1 passed / 0 failed / 0 ignored**, exit **0** | **1.15 s / 7.400 s** |

Это реальный параллельный ignored E2E-набор без `--test-threads=1`, не compile-only: достигнуты assertions B4 v1 validation/no-write/no-broadcast/page_full/dedup/conflict и восьми lock/session/roles/membership races; B5.1 persistent split/move/peer/undo/redo, ACK-loss exact retry без SQL-дублей, process/server restart, held-tail/durable draft/task UUID/scope, links/board/archive/roles и серверная ownership-race. **Production defect не воспроизведён; fix task не нужна.** Прежний PG14-отказ сохранён выше как история неподдержанного major, миграции не менялись.

### Остановка и логи

`try/finally` выполнил **`pg_ctl -D <OWN>/data -m fast -w -t 30 stop`**, exit **0**. Postmaster **PID 86016** отсутствует; `pg_ctl status` → **exit 3 / no server running**, `postmaster.pid` отсутствует, TCP **61402 закрыт**, журнал заканчивается `database system is shut down`. Read-only повторная проверка подтвердила это и отсутствие pidfile прежнего PG14. После тестов остались только `information_schema`/`public`, в public **0 таблиц**, никаких test schemas/чужих sessions; собственные каталоги сохранены.

Артефакты: **`target/verification/b5.2-pg18-63ee22c57377/`** — `978b40b203c5-{e2e-ignored,server-ignored,runner,isolation-before,isolation-after,stop,stopped-status}.log`, `978b40b203c5-summary.json`, `run-pg18.py`, `brew-info.json`, `downloads.json`, `toolchain-verification.json`, `pg-config-final.log`, version/otool/env и логи двух ранних окруженческих отказов. PostgreSQL-журнал — **`target/e2e-pg18-978b40b203c5/postgres.log`**. Повтор runner создаст **новый** cluster/db/port; не запускать сохранённый каталог вручную вместо него.

Дополнительно после остановки: `cargo fmt --all --check` exit 0; `cargo test --offline --locked -p nerveboard-e2e -p nerveboard-server` — **E2E 3 passed / 16 ignored**, **server 12 passed / 1 ignored**, doc-tests 0, exit 0 (`fmt-check.log`, `nonignored.log`). Rust не менялся, strict Clippy не повторялся; прежний B5.1 остаётся своим результатом. Это приёмка рабочего дерева, не чистой ревизии, приложения или deployment.

Перед завершением просмотрены Git diff и итоговый план; `git diff --check`, whitespace десяти затронутых документов и **325 локальных Markdown-ссылок/якорей** прошли. Сверка baseline **347 файлов** обнаружила изменения **только 10 документов**, без новых/пропавших nonignored-файлов и без изменений Rust/SQL/tests/vendor/lock. Итоговые `final-verification.json`, `diff-check.log`, `final-status.txt` — в том же каталоге логов. Исходные пользовательские изменения сохранены, исходный проект не затрагивался.

## Следующий шаг

**B5.2/B5.2b done: целевой PG18 runtime принят. Следующая precise task — B6.1:** подготовить маленький вертикальный срез нативного ввода/рендера, определить одну GPUI-область фокуса, отображение блоков/selection, UTF-16/IME и передачу команд готовому persistent API; добавить целевые тесты ввода/рендера. Не реализовывать весь редактор/cleanup одним шагом и не запускать UI без отдельного разрешения изоляции. Production switch B5.3 согласовать с B6; B5 в целом, B9 и весь редактор не закрывать. Docker/Compose deployment остаётся непроверенным: локальный PG18 не запускает daemon и не принимает контейнерную поставку.

Production caller switch/legacy cleanup — **B5.3 совместно с B6**: обычный GPUI пока несовместим с v1-сервером, не удалять LiveNote/sync legacy до компилируемого блочного caller. Не строить full-text runtime adapter, второй recovery/очередь или replay commands. Разрешение записанного refusal остаётся будущей задачей. B5.3/B6/GUI здесь не начинались. Bundle/Keychain-прогоны запрещены до отдельной изоляции идентичности; один data-dir её не даёт. Никаких Launch Services, реальных профилей/секретов или внешних API.
