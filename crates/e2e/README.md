# nerveboard-e2e

Сетевые тесты запускают сервер на свободном порту `127.0.0.1` и обращаются к нему
через `nerveboard-client`. Нужна отдельная тестовая база PostgreSQL с правом создавать
схемы. Каждый тест применяет миграции сервера в своей схеме `nerveboard_e2e_<uuid>`.
Все соединения используют только эту схему в `search_path`. После завершения тест
удаляет её, в том числе при ошибке, таймауте или панике.

Сервер, production host/LiveNote (B6.2b) и все положительные сетевые сценарии заметок
используют один v1; B5.3 удалил заменённый legacy runtime. Это не GUI-приёмка.
`pages::` (четыре прежних сценария и три новых в `pages/v1.rs`) адаптирован на v1:
snapshot/open, конкурентный ввод/undo/restart, архив, reader/revoked access,
no-write/no-broadcast refusal, dedup original revision/conflict и гонка page lock
с отзывом session/space role/workspace role/membership. Проверка гонки ждёт
`pg_blocking_pids`, а не фиксированную задержку. Без БД запускаются URL-тесты и
чистая проверка v1-фикстуры конкуренции за размер. В B5.2b все PostgreSQL-сценарии
прошли на новом изолированном PG18.7, включая actual assertions; кластер остановлен.

`live::`, `recovery::`, `links::` переключены в B5.1. Full-text `write_note` удалён:
точечный `pages::insert_text` готовит только адресную вставку через `blocks::Editor`,
не адаптирует runtime-текст. Ссылки — embedded task UUID, не текстовые токены.
Отрицательная B4-фикстура — неизменные байты корректного Yjs V1 Y.Text `default`,
намеренно не соответствующего блочной схеме; legacy constructor не используется.
На этапе B5.2b офлайн **3 passed / 16 ignored**; runtime B5.2b на PG18.7: **16 passed / 0 failed**,
серверный ownership-тест — **1 passed**. Исторический B5.2 на PG14 дал 16 migration failures
до assertions (`ON DELETE SET NULL (assignee_id)` в `0006`); PG14 не поддержан этим прогоном.
Для PG18 скачаны trusted Homebrew bottles с checksum и извлечены только в `target`,
без global install/services; Docker daemon не запускался, Compose/deployment не проверен.
[Точные binaries/provenance/checksum, команды, времена, логи и остановка](../../docs/handoff.md#b52b-runtime-приёмка-на-изолированном-pg18).
Миграции/helpers/assertions не изменены ради обхода отказа. После B5.3 весь ignored-набор
повторно прошёл на новом PG18.7: **16 E2E + 1 server PG-test**, свой кластер остановлен.
[Результаты B5.3](../../docs/handoff.md#b53-legacy-cleanup) относятся к схеме до
[расширения типов B7.1a](../../docs/editor.md#типы-блоков-b71a).

`examples/oversized_undo.rs` — офлайн v1 artifact generator и самостоятельный
Rust-модельный свидетель B6.6a. [Команда, формат JSON и лимиты](../../docs/testing.md#большая-отмена-b66a) ·
[Нативный сценарий B6.6b](../../docs/testing.md#большая-отмена-b66b). Сам пример
не подключает сетевой тестовый сервер и не требует PostgreSQL.

[`examples/block_pushes.rs`](examples/block_pushes.rs) готовит пакеты v1 и итоговые снимки для восьми аккаунтов и проверки развёртывания. [Тесты примера и потребителей на Python](../../docs/testing.md#пакеты-v1-без-сети-b96) работают без сети и PostgreSQL. Для тестов самого примера укажите `--example block_pushes` явно.

Для локального запуска выполните эти команды в корне репозитория с настройками [Compose](../../compose.yaml).

```sh
docker compose --env-file .env.example -p nerveboard2 up -d --wait postgres
TEST_DATABASE_URL=postgres://nerveboard:nerveboard@127.0.0.1:55433/nerveboard_test cargo test --locked -p nerveboard-e2e -- --ignored
```

`cargo test -p nerveboard-e2e` и `cargo test --workspace` по умолчанию показывают
сетевые сценарии как `ignored`. Явный запуск без `TEST_DATABASE_URL` завершается
ошибкой. Тесты не используют `DATABASE_URL`.

До соединения проверяются PostgreSQL URL, явный loopback-host и имя базы с суффиксом
`_test`; query/fragment запрещены, чтобы не переопределить host/БД/`search_path`.
Эти проверки запускаются обычным `cargo test --locked -p nerveboard-e2e` без БД.
Изоляция копии, ограничения Docker и bundle/Keychain описаны в [README](../../README.md#первый-запуск-на-macos).

Сценарий с двумя persistent `LiveNote` использует тот же v1 API, что production
GPUI-caller, но сам не запускает GUI. Явные `Scope` и временные SQLite-профили каждого автора;
insert/split/move против peer input, персональные undo/redo обоих авторов,
переключение страницы и reopen без истории. Сравниваются полные блоки
(ID/порядок/текст/tasks/kind/bold), revision, pending/held/error и пустая очередь.
Второй [сценарий LiveNote](tests/network/live.rs) проверяет копирование и перенос двух блоков с заголовком, жирным текстом и настоящей ссылкой на задачу. После чужого ввода, двух отмен, двух повторов и открытия обоих профилей заново проверяются полные блоки, пустые очереди и единственность задачи.
Чтобы запустить эти сценарии с уже заданной переменной `TEST_DATABASE_URL`,
выполните `cargo test -p nerveboard-e2e live:: -- --ignored`.

В `offline_edit_survives_restart` клиент открывает заметку через локальный TCP-прокси.
После получения первого снимка тест разрывает соединение. Клиент правит текст без
сети (insert/split/move) и завершается без destructors только после чтения **всех
трёх** исходных пакетов и matching полного snapshot из отдельного SQLite connection,
до подтверждения сервером.
Пока клиент выключен, второй участник меняет ту же заметку. Новый процесс входит
под прежним пользователем и открывает ту же страницу по тому же адресу и порту.
Перед повторным входом перезапускается также сервер/router/pool на прежнем порту.
Тест сверяет FIFO ID/bytes каждого Applied с исходной очередью, полные блоки/порядок,
пустую очередь после ACK и единственную строку PostgreSQL для каждого исходного ID.

Явный временный `RECOVERY_PROFILE` передаётся двум дочерним процессам; default
data-dir не используется. Запись в SQLite асинхронная, поэтому тест проверяет
восстановление уже записанных правок, а не обещает сохранность сразу после команды.
Для открытия заметки после перезапуска требуется связь с сервером.

`recovery::ack::` использует WebSocket relay к **реальному** серверу, теряет ACK
после commit, разрывает соединение и записывает каждый повторный Push. Сверяет
исходные ID/bytes с durable SQLite до ACK, единственную SQL-строку/revision,
два LiveNote без дублей и сохранение истории undo/redo при reconnect.

`refusal_preserves_exact_tail_draft_and_other_scopes_after_reopen` проверяет
реальный `forbidden` на восстановленной очереди: rejected и весь хвост (также
независимый пакет) сохраняются без обхода/архивирования. `pending == held`,
`ready=false`, error и durable SQLite-draft с task UUID, точные ID/bytes/snapshot
после reopen. В Editor после reopen только допустимый префикс, не полный draft.
Очереди другого server/user/page в том же временном файле остаются неизменными;
ReadOnly LiveNote отдельно проверяется в `links::` без enqueue.

```sh
cargo test -p nerveboard-e2e recovery:: -- --ignored
```

Сценарий `open_editor_loses_write_then_read_access` проверяет смену прав в открытой
заметке. После понижения до `viewer` участник продолжает получать правки владельца.
Попытка вернуть себе право записи не меняет состав и роли участников, а отклонённая
правка сохраняет прежний текст и ревизию. После удаления из `Space` сервер закрывает
подписку до доставки следующей правки и запрещает повторное открытие заметки по HTTP
и WebSocket. Таймаут считается ошибкой теста.

```sh
cargo test -p nerveboard-e2e open_editor_loses_write_then_read_access -- --ignored
```

В `card_and_note_resolve_rescheduled_issue_after_restart` карточка на холсте и ссылка
в заметке указывают на одну задачу. После смены статуса и обеих дат сервер заново
запускается на том же порту с новым пулом соединений. Второй пользователь входит
снова и по обоим указателям получает новую версию задачи. В блоках заметки остаются
embedded UUID обеих задач с точными UTF-16 offset. Ссылка на задачу из закрытого `Space` не даёт ни превью,
ни доступа к задаче по HTTP.
