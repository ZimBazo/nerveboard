# Как проверять изменения

Выберите самый короткий сценарий, который обнаружит ошибку. Если изменение пересекает несколько компонентов, проверьте также результат на их границе.

| Что изменилось | Что проверить |
| --- | --- |
| Правило модели | Тест затронутого крейта с обычным и граничным случаем |
| API, права, миграции | [Серверный прогон](../scripts/check.sh) с `TEST_DATABASE_URL`, включая отказ в доступе и запуск на чистой базе. При поддерживаемом обновлении проверить также перенос данных |
| Синхронизация | [Сетевой сценарий](../crates/e2e/README.md) с параллельной правкой, потерей ответа и повтором после переподключения. Сверить обе копии и очередь |
| Ввод, фокус, диалог | [Сценарий GPUI](../README.md#проверки-для-разработчиков). Отдельно отметить, если системный диалог имитировался |
| Поставка | [Сборка macOS](../scripts/package-macos.sh), [локальная приёмка](acceptance-local.md) и [проверка на двух Mac](acceptance-macos.md) по мере готовности комплекта |
| Только документация | Сверить утверждения с исходниками, проверить ссылки и изменения в Git |

Для Rust запускайте `cargo fmt --all --check` и `cargo test --locked -p <пакет>`. Сетевые и нативные проверки выполняйте на отдельной базе `nerveboard_test` с изолированными схемами и профилями.

В копии `nerveboard_2` используйте только [изолированный контур и команды README](../README.md#первый-запуск-на-macos), синтетические данные и отдельные профили. Указывайте `TEST_DATABASE_URL` явно. Для B7.2f, B7.3f, B8.1, B8.2 и B9.3 это обязательное условие запуска. [Общий модуль](../scripts/native-smoke.py) обращается к `.env.example` только при отсутствии переменной, если сценарий это допускает. Пустое или небезопасное значение вызывает ошибку. Native и E2E отвергают внешний host, нетестовое имя БД и query/fragment до соединения. Только явный loopback-host и имя с суффиксом `_test` не доказывают, что экземпляр БД принадлежит тесту: проверьте проект, том и итоговый Compose config. Не используйте рабочий `DATABASE_URL`, реальные ключи или автоматическую очистку прежних данных. Даже с [test identity](#native-identity-b63a) **не запускайте новые GUI/Keychain-сценарии без отдельного разрешения**. Перед build вновь проверить ≥3 GiB, иначе остановиться без очистки. Caches/runs/profiles/PG/evidence не удалять. Для [локальной приёмки B9.11](#локальная-приёмка-macos-b911) этапы выбираются явно. [Оконные проверки B9.5 и остановка процессов](handoff.md#оконные-сценарии-b95).

Для проверки Python без БД выполните `python3 -B -m unittest discover -s scripts/tests -v`. Полный набор запускает [генератор пакетов v1](#пакеты-v1-без-сети-b96) через Cargo без сети. Команда `docker compose --env-file .env.example -p nerveboard2 --profile server config --quiet` проверяет конфигурацию без запуска контейнеров.

Подготовленный persistent v1 LiveNote проверяется без PostgreSQL/GUI: `cargo test --offline --locked -p nerveboard-live -p nerveboard-outbox -p nerveboard-sync`. [B3.3 mock-тесты](../crates/live/tests/live/blocks/persistent.rs) используют loopback-порты и явные временные SQLite-профили, не системный профиль или Keychain. Unix-тест настоящей ошибки SQLite-записи требует `python3`: в отдельном дочернем процессе задаёт `RLIMIT_FSIZE=128 КиБ` и игнорирует `SIGXFSZ`, чтобы получить `disk I/O error`, а не заполнить диск/убить тест. Ограничение не меняет родительский процесс; после его завершения проверяется отсутствие обеих половин пары. Это не моделирование отказа питания или накопителя. Прежние B2/recovery/storage/outbox-тесты остаются в общем прогоне; границы приёмки — [editor](editor.md#persistent-block-open-и-transport-b33).

## Единая приёмка редактора B9

### Автономный прогон B9.1

Зафиксируйте `git rev-parse HEAD`, `git status --short`, версии инструментов и свободное место. Проверяйте ревизию и входные файлы до и после каждого этапа. Если с тех пор менялись только документы, укажите оба хеша Git. Сверьте `git diff --name-only <база> HEAD`, рабочее дерево и индекс, затем перечень и SHA-256 всех файлов из `git ls-files --cached --others --exclude-standard -z` без `*.md` с исходным списком. Если код, тесты, зависимости или конфигурация изменились, зафиксируйте новую базу и перепроверьте её.

Из корня копии без подключения к PostgreSQL и без окон выполните команды ниже. Для тестов с локальными заглушками нужны свободные порты loopback. Сохраните журналы, коды выхода и имена пропущенных тестов. [Итоги на исходной ревизии](handoff.md#автономные-проверки-b91).

```bash
(
  set -e
  export CARGO_INCREMENTAL=0 CARGO_NET_OFFLINE=true
  cargo fmt --all --check
  cargo clippy --offline --locked --workspace --all-targets -- -D warnings
  cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests -- -D warnings
  cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests,nerveboard-desktop/isolated-test-identity -- -D warnings
  cargo test --offline --locked --workspace
  cargo test --offline --locked -p nerveboard-e2e --example block_pushes
  cargo test --offline --locked -p nerveboard-desktop --features native-tests
  cargo test --offline --locked -p nerveboard-desktop --features native-tests,isolated-test-identity
  python3 -B -W always::ResourceWarning -m unittest discover -s scripts/tests -v
  python3 -B -c 'import ast, pathlib; [ast.parse(p.read_text(), filename=str(p)) for p in pathlib.Path("scripts").rglob("*.py")]'
  for script in scripts/*.sh; do bash -n "$script"; done
  docker compose --env-file .env.example -p nerveboard2 --profile server config --quiet
)
```

Проверьте отсутствие `ResourceWarning` в журнале Python. Для шести пропущенных тестов `nerveboard-sync` предусмотрен [отдельный прогон B9.4](#отдельные-проверки-sync-b94).

### Серверный прогон B9.2

После отдельного согласования выделите новый локальный PostgreSQL 18 с синтетической ролью, правом создавать схемы и отдельной БД с суффиксом `_test`. В окружении дочерних процессов исключите посторонние `PG*`, `DATABASE_URL` и `RECOVERY_*`. Задайте явный `TEST_DATABASE_URL` без параметров и фрагмента. До подключения сверьте адрес loopback, порт, имя роли и БД со своим новым экземпляром. [Тест передачи владения](../apps/server/tests/space_transfer.rs) сам проверяет только суффикс БД. [Сетевой набор](../crates/e2e/tests/network/main.rs) проверяет также адрес и отдельный `search_path`. Адрес с паролем в отчёт не включайте.

```bash
CARGO_INCREMENTAL=0 cargo test --offline --locked -p nerveboard-server --test space_transfer -- --ignored
CARGO_INCREMENTAL=0 cargo test --offline --locked -p nerveboard-e2e -- --ignored
```

В [локальной приёмке](#локальная-приёмка-macos-b911) этап `--network` проверяет, что в выводе Cargo есть успешный `transfer_space_ownership` через Router и не менее 17 разных [сетевых тестов](../crates/e2e/README.md) с сервером на локальном порту. Минимальное число тестов по группам — 7 для страниц, 3 для восстановления, 2 для совместного редактирования, 3 для задач и 2 для ссылок. Пустой набор с кодом выхода 0 считается ошибкой.

Настройки собственного кластера, включая `SHOW data_directory`, сверяйте от имени его администратора. Подключение и права тестовой роли проверяйте отдельно. После каждого набора убедитесь, что временные схемы сняты и `public` пуст. В B9.8 перед остановкой добавьте [сценарий восьми аккаунтов](#восемь-аккаунтов-через-websocket-b98). В конце прогона, даже при ошибке, остановите только свой экземпляр, проверьте процессы, PID-файл и порт. Сохраните каталог и журналы прогона.

### Окна и границы покрытия B9

Оконные проверки требуют собственной тестовой БД, `psql`, сервера и [отладочного пакета с тестовой идентичностью](#native-identity-b63a) с той же ревизии кода. Сверьте подпись, драйвер и хеши. Для каждого запуска используйте новые синтетические профили. В таблице приведены 23 сценария для `python3 -B scripts/native-<имя>.py`. Подготовка и ссылки на сценарии — в [README](../README.md#проверки-для-разработчиков).

| Группа | Сценарии |
| --- | --- |
| [Студия](../scripts/native-studio.py) в окнах 1240×800 и 960×640 | `studio` |
| Вход, ввод, два клиента | `first-run`, `smoke`, `typing`, `duo` |
| Типы, оформление и перенос | `block-kinds`, `bold`, `block-groups` |
| Связь, потеря подтверждения, отказ и решение | `recovery`, `recovery-move`, `recovery-before-ack`, `recovery-refusal`, `recovery-resolution` |
| Задачи, ссылки, архив | `issue-link`, `issue-create`, `issue-concurrent`, `issue-restart`, `issue-assignee`, `archive`, `task-cycle` |
| Настройки, права и локальные данные | `settings-roles`, `server-switch`, `mods` |

В `studio` клиент создаёт две задачи на один день следующей недели. Сценарий сверяет по HTTP сроки, исполнителей и отсутствие лишних записей. Затем он отменяет правку второй задачи через Esc, переименовывает её, завершает первую и отправляет вторую в архив. Проверяем ID и версии задач, счётчики, неделю, фильтр и возврат фокуса на нужную строку или выбранный день.

Отдельно проверяем свежее название при открытии задачи после правки коллеги, переход в канбан, отказ при смене роли во время редактирования и просмотр читателем. Во втором пространстве владелец понижает роль участника до читателя во время создания задачи. Проверяем отказ, сохранность введённого названия и отсутствие кнопки создания после закрытия. Потерю ответа, конфликт версий и ошибку загрузки моделируют [тесты карточки](../apps/desktop/src/tasks/tests.rs) в памяти.

[B9.3](#перенос-блока-при-обрыве-связи-b93) объединяет перенос, встречную правку и обрыв связи. [Отдельные части сценария](roadmap.md#1-блочный-редактор-заметок) уже проверяются в других наборах.

- В [offline_edit_survives_restart](../crates/e2e/tests/network/recovery.rs) первый клиент без сети вставляет текст, делит и переносит блок. Коллега изменяет исходный текст, пока первый процесс выключен. После перезапуска проверяются блоки и порядок на клиенте и сервере, ID и байты трёх правок, снятие очереди. [Два LiveNote](../crates/e2e/tests/network/live.rs) отдельно проверяют одновременный перенос и чужой ввод при работающей связи.
- [recovery](../scripts/native-recovery.py) сверяет ввод двух участников в одном блоке при обрыве, отмену и повтор после подключения, перезапуск после подтверждений.
- [block-groups](../scripts/native-block-groups.py) сверяет перенос группы клавиатурой и мышью при работающей связи, последующий ввод коллеги, отмену, повтор и перезапуск.

#### Согласованный прогон B9.10

В [прогон B9.10](handoff.md#оконный-прогон-b910) вошли только сценарии `duo`, `recovery`, `recovery-move`, `issue-link`, `issue-restart`, `settings-roles` и отдельный режим большой отмены `--oversized-undo`. Согласование относилось к этому прогону. Остальные сценарии таблицы и полный `accept-macos.sh` в него не входят.

Перед запуском повторно сверьте ревизию и входные файлы, подпись и хеши пакета. Проверьте ответ клиента о тестовой идентичности и работу драйвера отдельно от [проверки файлов сборки](handoff.md#подготовка-b910).

Для одного прогона используйте новый изолированный PostgreSQL 18, новую тестовую БД, отдельные схемы сценариев и новые синтетические профили. Работайте только с локальными серверами и прокси. Исключите Docker, Keychain, системный буфер обмена и внешние сервисы. Выполняйте команды по одной.

```bash
python3 -B scripts/native-duo.py
python3 -B scripts/native-recovery.py
python3 -B scripts/native-recovery-move.py
python3 -B scripts/native-issue-link.py
python3 -B scripts/native-issue-restart.py
python3 -B scripts/native-settings-roles.py
python3 -B scripts/native-recovery.py --oversized-undo --fixture target/verification/b9.10/prep-01/oversized-undo-v1.json
```

Сохраните журналы сценариев в `target/verification/b9.10/gui/<запуск>/`, а профили и снимки каждого сценария — в новом каталоге `target/native-runs/<UUID>/`. После каждого сценария убедитесь, что клиенты, локальные серверы и прокси завершились, порты свободны, схемы сняты, а `public` пуста. В конце прогона, даже при ошибке, сохраните результаты и остановите только созданный для него PostgreSQL 18. Проверьте статус остановки, процессы, PID-файл и слушатели. Повтор допустим только после исправления в новом изолированном окружении с новым кластером, схемами и профилями. Записывайте PASS или FAIL по фактическим результатам каждого сценария.

### Перенос блока при обрыве связи B9.3

Логику [сценария](../scripts/native-recovery-move.py) без БД и окон проверяйте командой `python3 -B -m unittest discover -s scripts/tests -p test_native_recovery_move.py -v`. Запуск в двух скрытых окнах требует отдельного согласования и [подготовки окружения](../README.md#проверки-для-разработчиков).

1. Владелец подключён через локальный прокси, коллега напрямую. В обоих окнах видны абзацы «План» и «Срок». ID каждого абзаца совпадает у обоих клиентов.
2. Прокси разрывает WebSocket владельца. После подтверждения обрыва при пустой очереди владелец нажимает ⌥↑ на втором абзаце. Порядок меняется на «Срок», «План», в очереди ровно один перенос.
3. Коллега дописывает `!` к «Срок» в исходном порядке. На сервере это ревизия 10. Владелец до восстановления связи по-прежнему видит «Срок» без `!` и одну ожидающую правку.
4. После подключения оба клиента видят «Срок!», «План» с исходными ID и пустыми очередями. Сервер добавляет только перенос владельца в ревизии 11. Первые десять записей журнала не изменились.
5. После выхода обоих клиентов сценарий проверяет ревизию серверного снимка и неизменность журнала. В SQLite обоих профилей не должно быть очереди, удержанных правок или черновика. В каталоге прогона остаются `recovery-move-proof.json` и снимки обоих окон до и после подключения.

[Результаты B9.3 и границы проверки SQLite](handoff.md#проверка-b93-в-двух-окнах). Перезапуск клиентов, потеря подтверждения и отказ сервера проверяются в [других сценариях](#окна-и-границы-покрытия-b9).

### Отдельные проверки sync B9.4

Выполните по очереди без БД и окон. Перед каждой командой проверьте свободное место и [ревизию с входными файлами](#автономный-прогон-b91). Для каждого запуска сохраните команду, журнал, код выхода и длительность. Убедитесь, что прошёл ровно один тест с указанным именем. Повторно сверьте ревизию и входные файлы.

```bash
(
  set -e
  export CARGO_INCREMENTAL=0 CARGO_NET_OFFLINE=true
  for name in selection::edit::limits::refusal_after_long_history stress::formatting_history \
              stress::formatting_many_blocks stress::long_history stress::randomized_histories; do
    cargo test --offline --locked --release -p nerveboard-sync --test blocks -- \
      --ignored --exact "$name" --nocapture --test-threads=1
  done
  cargo test --offline --locked -p nerveboard-sync --test block_group_cost -- \
    --ignored --exact paste_move_and_personal_history_on_formatted_note --nocapture --test-threads=1
)
```

Первые пять проверок используют [тестовую модель Replica](../crates/sync/tests/blocks.rs) в release. [Группа блоков](../crates/sync/tests/block_group_cost.rs) проверяет публичный `Editor` в профиле test, по одному замеру на команду. Задержка интерфейса, сеть и запись на диск в эти замеры не входят.

### Оставшиеся оконные сценарии B9.5

На том же коде и с проверенными сборками B9.3 пройдите [таблицу сценариев](#окна-и-границы-покрытия-b9) по порядку, кроме уже проверенного `recovery-move`. Используйте новый [изолированный PostgreSQL 18](#серверный-прогон-b92) и отдельные схемы. Сохраняйте вывод управляющего процесса в закрытый файл и дожидайтесь кода выхода. Прерванный сценарий без итоговой проверки не засчитывайте.

Для каждого сценария сверьте журнал, снимки окон и коды выхода. Перезапускайте клиент с тем же профилем только внутри сценария и после завершения предыдущего процесса. В [recovery-before-ack](#перезапуск-до-ack-b64g) первый клиент принудительно завершается до подтверждения. Перед следующим сценарием убедитесь, что процессы завершены, порты сервера и прокси свободны, схемы сняты. Перед остановкой кластера проверьте изоляцию, после неё повторно сверьте процессы, порты и [входные файлы](#автономный-прогон-b91).

### Пакеты v1 без сети B9.6

В корне репозитория проверьте свободное место перед сборкой. Нужны Rust с Cargo и уже загруженные зависимости из `Cargo.lock`. Сервер, БД, Docker, окна и пакет Python `websockets` для этих тестов не требуются.

```bash
(
  set -e
  export CARGO_INCREMENTAL=0 CARGO_NET_OFFLINE=true
  cargo test --offline --locked -p nerveboard-e2e --example block_pushes
  python3 -B -m unittest discover -s scripts/tests -p test_block_pushes.py -v
)
```

[Пример Rust](../crates/e2e/examples/block_pushes.rs) создаёт через `sync::blocks::Editor` сообщения `ClientMessage::Push`. [Общий модуль Python](../scripts/block_pushes.py) вызывает пример через `cargo run --offline --locked` и читает один JSON `block-pushes-v1`. В поле `initial` лежит непустой снимок новой заметки с [общим абзацем `p`](../crates/sync/src/blocks/mod.rs) для ревизии 0. Ожидаемый итоговый снимок каждой страницы получен вызовами `merge_snapshot` с пустого хранилища.

- `team` для [восьми аккаунтов](../scripts/native-pilot-team.py) создаёт 80 независимых вставок. Тест Rust открывает итоговый снимок, проверяет единственность каждой метки и совпадение байтов при обратном порядке с повторами. Сценарий отправляет правки параллельно по восемь за раунд. Порядок в раунде определяет сервер. Все восемь клиентов должны получить одинаковую последовательность из 80 сообщений `applied` со сквозными ревизиями 1–80 и исходными ID и байтами правок.
- `deployment <UUID>` для [проверки развёртывания](../scripts/check-deployment.py) готовит две страницы. На первой за текстом `Pilot ` идёт встроенная ссылка на UUID созданной задачи. Сценарий сверяет этот UUID с карточкой на доске и снимок ревизии 2 с эталоном. На второй странице в восстановленной копии автор и читатель должны увидеть одну и ту же правку `Restored` ревизии 1.

Тесты Python используют настоящий генератор и имитируют обмен с сервером. [Автономные результаты](handoff.md#автономные-проверки-b96) не подтверждают доставку по сети или восстановление из копии.

### Восемь аккаунтов через WebSocket B9.8

После [серверного прогона](#серверный-прогон-b92) используйте тот же новый PostgreSQL 18. Нужны Python 3 с `websockets` 15, `psql` в `PATH` и зависимости [генератора пакетов](#пакеты-v1-без-сети-b96).

При прямом запуске скрипт передаёт адрес в аргументе `psql -d`. Укажите явный `TEST_DATABASE_URL` без пароля. Для аутентификации по паролю используйте `.pgpass` тестового пользователя с правами `0600` и записью только для своего адреса, порта, БД и роли. Общий модуль убирает переменные `PG*`, включая `PGPASSFILE`. Из корня копии при наличии 3 ГиБ свободного места выполните команды по порядку.

```bash
(
  set -e
  env -u TEST_DATABASE_URL cargo build --offline --locked --target-dir target -p nerveboard-server
  export TEST_DATABASE_URL="${TEST_DATABASE_URL:?Укажите адрес своей тестовой БД}"
  python3 -B scripts/native-pilot-team.py
)
```

[Сценарий](../scripts/native-pilot-team.py) запускает генератор в режиме `team`. [Общий модуль](../scripts/native-smoke.py) создаёт временную схему, запускает `target/debug/nerveboard-server` на свободном порту `127.0.0.1` и проверяет миграции. Окна и пакет приложения не нужны.

Ожидается строка `8 accounts, 80 edits, 640 ordered deliveries` и код выхода 0. Скрипт проверяет восемь начальных снимков, общий порядок, ID и байты правок за десять раундов и итоговый HTTP-снимок ревизии 80. Прямую сверку с журналом БД выполняют отдельно до снятия схемы. После выхода проверьте завершение сервера и снятие схемы, затем остановите свой кластер и проверьте его порт.

### Локальная приёмка macOS B9.11

Параметры и примеры — в [README](../README.md#приёмка-на-одном-mac). Проверьте [сценарий](../scripts/accept_macos.py) автономно с помощью `bash -n scripts/accept-macos.sh` и `python3 -B -m unittest discover -s scripts/tests -p test_accept_macos.py -v`. Сопоставьте вывод `--dry-run` с выбранными этапами. Без выбора проверок, с неизвестным или повторным именем сценария и при неполной паре `--oversized-undo` и `--fixture` ожидается отказ до запуска команд.

Для согласованного прогона проверьте следующие границы.

- `--offline` выполняет [автономные проверки B9.1](#автономный-прогон-b91), включая строгий Clippy, обе конфигурации тестов desktop и полный набор Python. Предупреждение `ResourceWarning` приводит к ошибке. Для прогона без БД можно задать `CARGO_TARGET_DIR` внутри `target/` этой копии без перенаправления через ссылки. Конфигурация Compose проверяется по отдельному флагу. [Шесть проверок sync](#отдельные-проверки-sync-b94) выполняются отдельно.
- `--package` использует архив Git `HEAD`. В каталоге прогона проверьте ZIP, подпись распакованного обычного приложения и архитектуру arm64. Остальные этапы используют рабочее дерево. Для вывода о конкретной ревизии сверьте исходное состояние в `changes.txt` и входы в `inputs.json`.
- Для этапов с БД подготовьте свой [изолированный PostgreSQL 18](#серверный-прогон-b92). `--database` через `psql` проверяет версию сервера, право создавать схемы, отсутствие пользовательских схем, объектов в `public` и других подключений к этой базе. На стороне PostgreSQL `inet_server_addr()` должен возвращать `127.0.0.1` или `::1`. При пробросе порта Docker сервер может видеть адрес сети контейнера, и проверка остановится даже при подключении к `127.0.0.1` на Mac. Проверка повторяется после каждого этапа, который обращается к БД. Принадлежность кластера и остановку своего экземпляра после прогона проверьте отдельно.
- Перед оконными сценариями прежний [тестовый пакет](#native-identity-b63a) переносится в `previous/` внутри каталога прогона. Проверьте сборку нового пакета с `--test-identity`, подпись, ответ о тестовой идентичности и драйвере. Скрипт сверяет SHA-256 бинарников сервера и клиента до запуска сценария и перед подтверждением его успеха. Для [большой отмены](#большая-отмена-b66b) нужен файл из примера Rust. Для неё и [восьми аккаунтов](#восемь-аккаунтов-через-websocket-b98) нужен `websockets` 15.
- При первой ошибке проверьте код выхода и журнал этапа. Последующие команды не выполняются. Изменение ревизии или входных файлов вне Markdown во время прогона требует заново сверить базу. Для сценариев с процессами дополнительно проверьте [завершение и освобождение портов](#оставшиеся-оконные-сценарии-b95).

### Что требует отдельной подготовки

Выбранные этапы [локальной приёмки](#локальная-приёмка-macos-b911) не закрывают полную B9. Успех тестов с заглушками подтверждает работу сценария только в проверенных условиях.

- [native-bundle](../scripts/native-bundle.py) содержит вспомогательные функции Launch Services. [NervBot](#nervbot-b67b) заблокирован до старта. Для проверки Keychain нужна штатно подписанная тестовая сборка с нужными правами.
- Для [проверки развёртывания](self-host.md#локальная-проверка-развёртывания) выберите пару совместимых образов v1. Проверки поставки Linux ARM64 с Docker, HTTPS и восстановлением из копии, системных функций macOS и [двух Mac](acceptance-macos.md) остаются отдельными.

## Жирное начертание в LiveNote B7.2c

`CARGO_INCREMENTAL=0 cargo test --offline --locked -p nerveboard-live --test live blocks::persistent::bold::` — [сценарии одного и нескольких блоков](../crates/live/tests/live/blocks/bold.rs) с временной SQLite и локальным WebSocket. Для каждой правки сверяются пакет и снимок с `merge_snapshot`, при потере ACK — ID, байты и порядок повторной отправки. После ввода коллеги проверяются обе копии, ссылка и направление выделения при отмене и повторе. Отказы и выделение одних разделителей проверяются с неподтверждённым пакетом и обеими непустыми ветками истории. Архив, остановленная сессия и удержанная очередь входят в общий прогон `nerveboard-live`.

## Серверный v1-срез B4

Серверный B4 без PostgreSQL: `cargo test --offline --locked -p nerveboard-server` запускает [проверки реального merge boundary](../apps/server/src/realtime/changes/tests.rs): общий начальный абзац HTTP/WS-open, непустой пакет, codec/schema/incomplete, точные бинарные лимиты и +1, неизменность исходных снимков при отказе. `cargo test --offline --locked -p nerveboard-e2e` дополнительно проверяет v1-фикстуру конкуренции за размер без БД и URL-предохранители; сетевые сценарии остаются `ignored`.

На своей синтетической БД B4 проверять командой `cargo test --offline --locked -p nerveboard-e2e pages:: -- --ignored` с безопасным `TEST_DATABASE_URL`: четыре существующих page-сценария адаптированы на v1, [три новых](../crates/e2e/tests/network/pages/v1.rs) проверяют отказы без записи/рассылки, dedup/conflict и гонку page lock с отзывом сессии/роли/членства для нового push и duplicate ACK. Гонка ждёт реального блокирования PostgreSQL через `pg_blocking_pids`, а не угадывает задержку. В B5.2b они прошли в составе всего ignored-набора на новом PG18.7 с actual assertions; runtime acceptance серверного B4 закрыта, не UI/deployment.

## Сетевой/testing-срез B5.1

Все положительные note E2E и фикстуры теперь v1, включая `live::`, `recovery::`, `links::` и адресный `pages::insert_text`. [Описание сценариев](../crates/e2e/README.md) — основное место их деталей. В B5.1 команда `cargo test --offline --locked -p nerveboard-e2e` скомпилировала весь сетевой набор без БД, 3 теста прошли, 16 пропущены. В B7.3 добавился [сетевой сценарий с группой блоков](handoff.md#проверки-b73-и-границы-результатов). Явная compile-only проверка ignored: `cargo test --offline --locked -p nerveboard-e2e --no-run -- --ignored`. Отрицательная B4-фикстура — неизменные корректные Yjs V1 bytes с неправильной схемой, без legacy constructor. Старые sync/gpdoc unit-тесты заменены/покрыты v1 в B5.3 ниже; независимый research gpdoc не менялся.

Проверки B5.1 написаны для двух `open_blocks_persistent` с явными `Scope`/временными SQLite: insert/split/move + peer input/undo/redo, ACK-loss relay с исходными ID/bytes и SQL без дублей, process exit **после** durable FIFO+snapshot и restart, held/rejected/tail/durable draft/scope, embedded task UUID/board/archive/roles. B5.2b и повтор B5.3 прошли эти assertions. Production UI переключён B6.2b; реальная GUI приёмка ещё впереди.

### Runtime-попытка B5.2

Первая попытка на PG14.19: **0/16** E2E и **0/1** server passed, оба exit 101 на migration 6 (`ON DELETE SET NULL (assignee_id)`), до сетевых сценариев; [исторические логи](handoff.md#b52-runtime-попытка-на-изолированном-pg14). PG14 не переиспользован, миграции не менялись.

**B5.2b, новый изолированный PG18.7:** `cargo test --offline --locked -p nerveboard-e2e -- --ignored` — **16 passed**, exit 0, 8.20 s; `cargo test --offline --locked -p nerveboard-server --test space_transfer transfer_space_ownership -- --ignored` — **1 passed**, exit 0, 1.15 s. Прогон со штатным параллелизмом, без ослабления assertions/timeouts/изменения helpers. Trusted bottles проверены checksum и извлечены в target, только свой новый loopback cluster/socket/log и synthetic `_test` role/db; try/finally остановил именно его. Status exit 3, PID/pidfile отсутствуют, порт закрыт, schemas очищены/public пуст. Изоляция, точные binaries/provenance/checksum/логи/ранние environment failures/stop — в [handoff](handoff.md#b52b-runtime-приёмка-на-изолированном-pg18). Docker daemon не запускался; Compose/deployment, production GUI и bundle/Keychain не проверены. B6.1 отдельно проверил staged native surface ниже; следующий шаг B6.2, не закрытие B5/B9.

## Нативная поверхность B6.1

В B6.1 `cargo test --offline --locked -p nerveboard-desktop --features native-tests notes::surface` запускал [17 surface-тестов](../apps/desktop/src/notes/surface/tests.rs): 13 projection/настоящий LiveNote с loopback mock WebSocket и 4 GPUI `TestAppContext` (одна область фокуса, wrapping в узком окне, UTF-16 geometry/caret/mouse drag/copy, native IME callbacks, warning/copy controls, внутриабзацное удаление). Используются test platform/clipboard и синтетические данные, без реального профиля, Keychain, PostgreSQL, запуска приложения или системных диалогов. Полный desktop native-tests тогда: 30 passed. Это не приёмка OS IME/candidate window/production двух окон. [Исторический результат](handoff.md#проверки-b61); persistent storage отдельно покрыт live/B3.3, surface не строит собственный recovery.

### Структурный surface B6.2a

На срезе B6.2a команда запускала **26 surface-тестов** (7 TestAppContext, 19 projection/LiveNote mock), полный desktop — **39 passed**. Добавлены Unicode/reverse/cross-block Enter с одним packet/undo, emoji join/caret, foreign input/history, move/selection, deletion→input/IME, Shift+Enter/literal paste, stale/read-only/archive/IME zero pushes, visual-line navigation/пустая caret geometry. Проверяются реальные keybindings и пропуск raw candidate keydown; synthesized insertText/unmark **не моделирует** OS candidate window. Sync history-тесты проверяют combined Enter и сохранность двух stacks при stale. [Исторический результат](handoff.md#b62a-структурный-native-surface).

### Production host B6.2b

`cargo test --offline --locked -p nerveboard-desktop --features native-tests`: **47 passed**, из них **33 surface/host** (14 TestAppContext / 19 projection/mock), все прежние assertions сохранены. Новые host-тесты используют настоящий persistent LiveNote с loopback WebSocket/временным `notes-v1` SQLite, отдельный loopback HTTP mock для picker/create, не приложение API/сервер/БД. Проверены реальные toolbar undo/redo/move, metadata/PageChanged/PageAction, local metadata против старого WS, read-only/archive, departure guard при pending/held/preedit/refusal, раздельное copy/UI-vs-durable draft, focus reset, длинный документ/reveal/geometry/preferred x, embedded UUID/OpenIssue, потерянный create response→тот же request ID/поля→одна ссылка/undo, deleted source→явное новое место без восстановления блока. Старые task-card presentation tests переадресованы с legacy token-click на доступную кнопку, а настоящий picker/marker проверен отдельно.

Для асинхронных HTTP-результатов TestAppContext используйте **current-thread Tokio runtime**, управляемый тестом: multi-thread completion будит deterministic GPUI scheduler с чужого потока и даёт ложный failure. Surface/LiveNote polling остаётся настоящим. `outbox::block_profile_status` отдельно проверяет SQLite export/profile isolation/held count без изменения FIFO. Live **47**, outbox **14**, sync **161 / 5 ignored**. [Логи/ранние ошибки/ограничения](handoff.md#b62b-production-hostcaller-switch).

В B6.2b реальные два окна/OS IME/VoiceOver, offline/restart/recovery/roles GUI и внешние native scripts **не запускались**. Последующие нативные проверки B6.4b/d/e описаны ниже. Большой непрерывный UI draft требует отдельного [profiling](technical-debt.md#модель-блочного-редактора).

### Группы блоков без окон macOS B7.3

- `cargo test --offline --locked -p nerveboard-sync --test block_moves --test block_paste` проверяет [перенос](../crates/sync/tests/block_moves.rs) и [вставку](../crates/sync/tests/block_paste.rs), включая конкуренцию, лимиты и персональную историю. [Замер на большой заметке](../crates/sync/tests/block_group_cost.rs) запускайте отдельно с `--test block_group_cost -- --ignored --nocapture`. Он измеряет команды модели без интерфейса.
- `cargo test --offline --locked -p nerveboard-live --test live blocks::persistent::structure::` проверяет [сохранение и повтор пакета после потери ACK](../crates/live/tests/live/blocks/structure.rs). Для двух клиентов и сервера используйте [сетевые тесты](../crates/e2e/README.md).
- `cargo test --offline --locked -p nerveboard-desktop --features native-tests notes::surface` включает [выделение, клавиши и команды группы](../apps/desktop/src/notes/surface/tests/groups.rs), [перетаскивание](../apps/desktop/src/notes/surface/tests/handles.rs) и [проверку метаданных](../apps/desktop/src/notes/surface/clipboard.rs). Буфер обмена тестовый.
- `python3 -B -W always::ResourceWarning -m unittest discover -s scripts/tests` включает [разбор состояния](../scripts/tests/test_native_core_scripts.py) и [сценарий на синтетических ответах окон](../scripts/tests/test_native_block_groups.py).

### Группы блоков в двух окнах B7.3f

В [наблюдении поверхности](#основные-native-scripts-b63b1) поле `group` обязательно для всех сценариев, читающих состояние заметки. Без выбора блоков ожидается `[]`. Иначе нужны ID соседних блоков в порядке документа, даже при выделении снизу вверх. При таком выборе требуются `ready=true`, `unsubmitted=false` и свёрнутое текстовое выделение без обратного направления.

После отдельного согласования подготовьте [окружение B7.1g](#два-окна-и-типы-блоков-b71g) со свежими сервером и тестовым пакетом. С явным `TEST_DATABASE_URL` новой БД выполните [`python3 -B scripts/native-block-groups.py`](../scripts/native-block-groups.py). Системный буфер обмена сценарий не использует.

1. Владелец выделяет жирный заголовок «План🙂» и абзац со ссылкой на задачу, дублирует их через ⌘D и выбирает копии в обратном направлении. Проверьте новые ID копий, прежний UUID задачи, фокус и выделение при переносе через ⌥↑ и за ручку в начало.
2. У коллеги курсор в начале исходного заголовка должен сместиться с 0 на 13 в UTF-16. Клавиша ← переносит его на 12, к концу скопированного абзаца. Введённый там «!» должен сохраниться после двух отмен и двух повторов у владельца. До перезапуска ожидаются 17 пар состояний и 21 запись в журнале одной страницы. Только правка 17 принадлежит коллеге.
3. После выхода обоих клиентов сверяйте SQLite по [правилам B7.1g](#два-окна-и-типы-блоков-b71g). После повторного входа на тех же профилях нужны прежние ID, порядок и оформление, пустые история и очередь, неизменные серверный снимок, журнал и одна задача. Снимок каждого профиля сравнивайте с его собственной копией до перезапуска. Если байты отличаются от серверных на момент последней правки автора, [сверьте блоки, векторы состояния и слияние в обоих направлениях](handoff.md#b73f--группы-блоков-в-двух-окнах).
4. В `target/native-runs/<UUID>/` проверьте `block-groups-after-ack.json`, `block-groups-reopened.json` и 16 PNG в `screens/`. На снимках сверьте выделение, порядок строк и обе ссылки. Сравните `drag-owner.png` сразу после переноса и `peer-owner.png` после ввода коллеги. Указатель владельца остаётся над ручкой. В обоих случаях должны целиком читаться выбранный заголовок и строка со ссылкой под ним.

### Управление жирным начертанием в GPUI B7.2e

`CARGO_INCREMENTAL=0 cargo test --offline --locked -p nerveboard-desktop --features native-tests notes::surface::tests::toggle_bold` — [семь сценариев](../apps/desktop/src/notes/surface/tests/toggle_bold.rs) с `AppleTextSystem`, тестовым окном GPUI и синтетическим WebSocket на loopback. Клавиши и события мыши проходят через GPUI. Для текущего выделения проверяются доступное имя и состояние `block-bold`, геометрия при ширине 390 px, после изменения размера и прокрутки, отпускание вне кнопки, потеря фокуса, ACK, чужое оформление до и после опроса, смена направления, доступа и сессии. Для прямого и обратного выделения проверяются один пакет, отмена и повтор с чужой вставкой и UUID задачи, отдельно — редактирование без связи.

Общий прогон `nerveboard-desktop` с `native-tests` дополнительно включает [сырой KeyDown при IME и остановку очереди с SQLite](../apps/desktop/src/notes/surface/tests.rs). [Статус проверки B7.2e](handoff.md#b72e--управление-жирным-начертанием-в-gpui). Системная IME, VoiceOver и нативные окна проверяются отдельно.

### Жирное начертание в двух окнах B7.2f

[Сценарий](../scripts/native-bold.py) читает `bold` каждого блока из [тестовой проекции](#основные-native-scripts-b63b1). Это массив непересекающихся полуоткрытых диапазонов `{start,end}` в UTF-16 от начала блока. Соседние участки объединены. Обязательны точные границы символов. При расхождении текста с моделью, например во время композиции, прежние диапазоны для этой строки не выдаются. Нужна новая сборка с этим полем.

[Автономные тесты](../scripts/tests/test_native_bold.py) запускаются командой `python3 -B -m unittest discover -s scripts/tests -p test_native_bold.py`. Они проверяют разбор наблюдений, ожидание подтверждения и последовательность действий на синтетических ответах. [Результаты и ограничения](handoff.md#b72f--жирное-начертание-в-двух-окнах).

После [проверок GPUI](#управление-жирным-начертанием-в-gpui-b72e) и отдельного согласования подготовьте [окружение двух окон B7.1g](#два-окна-и-типы-блоков-b71g) и выполните `python3 -B scripts/native-bold.py` с явным `TEST_DATABASE_URL` своей новой тестовой базы. Сценарий ожидает 29 уникальных записей в журнале одной страницы. Владелец выделяет слово и нажимает ⌘B, затем применяет кнопку B к обратному выделению через эмодзи, пустой абзац и ссылку. Коллега меняет «Итог» на «Итоги». Отмена и повтор должны сохранить чужую букву, UUID и направление выделения. В конце владелец снимает и возвращает начертание.

После выхода ожидаются пустые очереди и отсутствие черновиков. Снимки SQLite должны совпасть с серверными на момент последней собственной правки каждого автора. Повторный вход на тех же профилях должен сохранить оформление без новых записей в журнале и с пустой историей. В `target/native-runs/<UUID>/` проверьте файлы `bold-after-ack.json` и `bold-reopened.json`, а в подкаталоге `screens/` — снимки обоих окон. Проверьте границы жирного текста, ссылку, сохранение выделения и состояние кнопки.

### Жирный текст в GPUI B7.2d

`CARGO_INCREMENTAL=0 cargo test --offline --locked -p nerveboard-desktop --features native-tests notes::surface::tests::bold` — [семь проверок на macOS](../apps/desktop/src/notes/surface/tests/bold.rs). Одна сверяет длины в байтах и пересечение диапазонов IME и начертания. Шесть используют `TestAppContext`, `AppleTextSystem` и синтетический WebSocket на loopback.

Для двух одинаковых строк измерить начало ссылок в широкой колонке до и после входящей правки только начертания второй строки. Выбрать ширину, при которой обычная строка помещается целиком, а жирная — только без ссылки. После сужения и расширения сверить UUID, размер и положение ссылки, обе границы курсора, выделение, попадание мышью, Home и вертикальную навигацию. Отдельно проверить точное заполнение строки двумя ссылками, буквальный U+FFFC, перенос по словам и неделимость графем, заголовки и номер, пустые строки, IME и отказ ввода, прокрутку у читателя без исходящей правки. [Результат и ограничения](handoff.md#b72d--жирный-текст-в-gpui).

### Типы блоков в GPUI B7.1e

`CARGO_INCREMENTAL=0 cargo test --offline --locked -p nerveboard-desktop --features native-tests` запускает в том числе [сценарии выбора типа и ввода](../apps/desktop/src/notes/surface/tests/kind.rs) и [проверку удержанной очереди и клавиш IME](../apps/desktop/src/notes/surface/tests.rs). Тестовая платформа GPUI, синтетический loopback WebSocket, для удержанной очереди — временная SQLite. [Результат](handoff.md#b71e--ввод-и-выбор-типа-в-gpui) не заменяет проверку macOS IME и двух окон B7.1g.

ID кнопки — `block-kind`, пунктов — `block-kind-paragraph`, `block-kind-heading`, `block-kind-heading2`, `block-kind-bulleted`, `block-kind-numbered`, `block-kind-unchecked`, `block-kind-checked`. После отказа виден `block-kind-refused`. [Наблюдение типов и номеров](#два-окна-и-типы-блоков-b71g).

### Геометрия типов в GPUI B7.1f

[Шесть сценариев](../apps/desktop/src/notes/surface/tests/markers.rs) входят в [тот же набор desktop](#типы-блоков-в-gpui-b71e). Фильтр — `notes::surface::tests::markers`. На macOS три теста используют `AppleTextSystem` в `TestAppContext`: колонка 145 px, реальные номера 9→10 и подставленный в проекцию 12345, пустые строки, переносы и границы UTF-16; оба заголовка, вертикальная навигация через пустой пункт, IME и прокрутка; отдельное попадание в задачу и чекбокс. Остальные проверяют нажатие, Shift и drag, фокус, сохранение обратного выделения, один пакет и отмену, ACK между нажатием и отпусканием, чтение, preedit, отказ и удаление цели до или после опроса. Щелчок при удержанной очереди проверяет [persistent host](../apps/desktop/src/notes/surface/tests.rs).

Для B7.1g: ID чекбокса — `("block-checkbox", start)`, где `start` — начало блока в единицах UTF-16 всей проекции. Подписи «Не выполнено» и «Выполнено». Маркеры списков рисуются вне текста: на снимках сверяйте первую строку, отступ продолжения, ширину номеров и отсутствие перекрытия соседней ссылки. [Результат headless](handoff.md#b71f--маркеры-и-заголовки-в-gpui).

### Два окна и типы блоков B7.1g

**[Нативный прогон на PG18.7 — PASS](handoff.md#b71g--типы-блоков-в-двух-окнах).** В [протоколе поверхности](#основные-native-scripts-b63b1) `kind` — [тег v1](editor.md#типы-блоков-b71a), `number` — [готовый номер](editor.md#нумерация-в-sync-b71c) или JSON `null`. В [общем парсере](../scripts/native-smoke.py) обязательны оба поля, непрерывные серии с 1, включая пустые пункты, и сброс на другом типе. Recovery может читать состояние ошибки, обычный ввод через такой снимок запрещён. Старые сборки без полей не подходят. [Автономные тесты](../scripts/tests/test_native_block_kinds.py) входят в `python3 -B -m unittest discover -s scripts/tests`; desktop — [команда B7.1e](#типы-блоков-в-gpui-b71e).

Для отдельно разрешённого повтора на macOS: из корня `python3 -B scripts/native-block-kinds.py`. Нужны `psql` в `PATH`, явный `TEST_DATABASE_URL` новой собственной синтетической БД `_test` на loopback PG18, актуальные `target/debug/nerveboard-server` и [debug test bundle с обеими features](#native-identity-b63a). Перед каждой сборкой проверить ≥3 GiB, использовать `CARGO_INCREMENTAL=0`, `CARGO_NET_OFFLINE=true` и `--locked`. Для упаковки — `bash scripts/package-macos.sh --test-identity`. Runner отвечает за свой кластер, остановку процессов и сохранение результатов; [сценарий](../scripts/native-block-kinds.py) использует изолированную схему, закреплённый бинарник и скрытые окна Kit без Launch Services и Keychain. Общий лимит `duo.pinned_client` — 90 секунд.

1. API создаёт пустую страницу, двух пользователей и три задачи. Ввод — через GPUI. Сверять оба заголовка, маркированный пункт, продолжение списка, Backspace, 9→10, выход по Enter из пустого №11 с тем же ID. В обоих окнах Home из конца №10 должен попасть в одну и ту же позицию внутри блока без LF.
2. Выбрать среднюю задачу, щёлкнуть соседний чекбокс, вставить `!` в первый заголовок из второго окна. Отмена и повтор меняют только отметку. Сверяются обе проекции, ID, порядок, UUID, UTF-16 курсоры, история, ACK и точная ревизия. Щелчок по `inline-task-<start>` с UUID открывает карточку: сохранение должно изменить только эту задачу.
3. После выхода обоих писателей проверить SQLite обоих профилей через `disk_evidence` (непустой WAL читать на отдельной копии). Открыть эти же профили с пустой историей, сверить содержимое и неизменность серверного снимка, после выхода снова проверить отсутствие очередей и черновиков. В `target/native-runs/<UUID>/` остаются `block-kinds-after-ack.json`, `block-kinds-reopened.json` и `screens/`: сверить `01` (заголовки и маркер), `02` (перенос и 9→10), `03`–`07` (соседние цели и история), `08` (карточка), `09`–`10` (начало и конец после перезапуска). Автоматическая проверка PNG не заменяет визуальную сверку.

## Legacy cleanup B5.3

Полный прогон рабочего дерева: `cargo test --offline --locked --workspace --exclude nerveboard-desktop`, отдельно desktop `--features native-tests`, strict workspace Clippy с native-tests, `cargo fmt --all --check`, normal desktop check и ignored E2E compile. Sync **152 passed / 5 ignored**, live **41**, outbox **14**, desktop **47**. После cleanup повтор PG18.7: **16 ignored E2E + 1 server PG-test**, новый cluster остановлен; [evidence](handoff.md#b53-legacy-cleanup). Нет GUI/OS IME/Compose/deployment acceptance.

Удалены 14 legacy sync tests (12 `tests/note.rs`, один limited-edit unit, один remap unit); вместо них добавлены 5 v1 regressions, остальные 147 v1 tests/5 ignored сохранены. Девять legacy live tests заменены тремя прямыми переносами и существующим v1-покрытием; все 38 прежних block/recovery/storage tests сохранены. Все 6 прежних outbox tests **перенесены**, не выброшены, плюс сохранены 8 snapshot tests. Сопоставление гарантий:

| Прежняя гарантия | Где проверяется теперь |
| --- | --- |
| Общий seed, три независимых автора, Unicode, оба порядка/повторы, server merge, reopen без истории | [block_regressions](../crates/sync/tests/block_regressions.rs) `three_independent_peers_share_seed_and_converge_with_duplicate_delivery`; [block_notes](../crates/sync/tests/block_notes.rs) `concurrent_snapshots_converge_in_both_orders`; [block_history](../crates/sync/tests/block_history.rs) `undo_first_input_preserves_peer_and_reopening_resets_history` |
| Undo первого ввода и clear сохраняют чужой текст/emoji, snapshot roundtrip | Новая `undo_clear_after_snapshot_merge_preserves_concurrent_emoji`, прежние `undo_first_input_preserves_peer_and_reopening_resets_history`, `backward_replacement_preserves_concurrent_typing_and_caret` и `deletion_keeps_concurrent_text_and_move_in_both_snapshots` |
| UTF-16 combining/ZWJ/CRLF, одна история на replacement, обратная доставка undo | Новая `unicode_replacements_are_one_step_each_and_roundtrip_through_server_merge`; прежние `caret_is_local_and_requires_a_utf16_boundary`, `selection_and_peer_input_survive_repeated_undo_redo` |
| Отказ сохраняет документ, следующий ID, selection и оба стека, последующие правки; точный wire limit/+1 | Прежние `local_packet_limit_includes_encoding_overhead`, `snapshot_and_packet_have_independent_inclusive_limits`, `rejected_edits_leave_the_next_id_available`, `rejected_undo_preserves_both_stacks_and_selection`, `oversized_redo_can_be_refused_repeatedly`; live новая `oversized_paste_leaves_blocks_pending_selection_and_history_intact` |
| Missing predecessor можно повторить без частичной записи; delete set не уходит повторно с новой вставкой | Прежние `incomplete_packet_can_be_retried_after_its_dependency`, [schema](../crates/sync/tests/blocks/schema.rs) `missing_dependency_can_be_retried_without_losing_local_redo`; новая `insertion_after_deletion_does_not_resend_the_delete_set` |
| Malformed/truncated/trailing bytes, скрытый map, исчезнувший seed не меняют историю | Новая `malformed_truncated_hidden_and_erased_state_preserve_document_and_history`; прежние `invalid_input_never_replaces_the_last_good_state`, schema tests и серверный merge boundary |
| Ввод до paint/после unseen remote, undo только своего | [live blocks](../crates/live/tests/live/blocks.rs) `unseen_peer_event_and_old_anchors_reject_before_selection_history_or_enqueue` теперь явно отклоняет stale intent вместо старого full-text diff; `insert_split_move_undo_redo_preserve_concurrent_input_and_duplicate_delivery`. [Desktop surface](../apps/desktop/src/notes/surface/tests.rs) сохраняет непринятый UI draft, не теряет ввод молча |
| Offline edit, lost ACK, исходные ID/bytes, reconnect не теряет две локальные undo | Расширенная `reconnect_replays_original_bytes_and_id_without_resetting_history` (ввод при offline + две отмены), прежняя persistent reconnect; реальный [ACK-loss relay](../crates/e2e/tests/network/recovery/ack.rs) |
| Silent socket timeout и drop неполного handshake | Два прямых переноса на v1 в `live/blocks.rs` с прежними именами |
| Forbidden останавливает retry, сохраняет текст; invalid_update/page_full/archive/restart | `rejected_v1_push_stops_without_running_legacy_recovery` расширен на четыре кода и draft/held; [persistent](../crates/live/tests/live/blocks/persistent.rs) refusal-in-middle, drop-before-pause, readonly/archive, prefix/independent-tail/task UUID/durable/reopen. Новый контракт **не retires хвост**, в отличие от прежнего archive-and-resume |
| Oversized undo после большого удаления сохраняет чужой текст | [blocks limits](../crates/sync/tests/blocks/limits.rs) `refused_undo_keeps_large_deletion_and_remote_input`, публичный `rejected_undo_preserves_both_stacks_and_selection`; новая модель сохраняет историю и отвергает команду до изменения, не использует сбрасывающий историю `UndoDraft` |
| FIFO не по UUID, WAL/process-exit без destructors, независимые readers, exact retry/different bytes, idempotent targeted ACK | Все три первых [outbox tests](../crates/outbox/tests/outbox.rs) перенесены на `enqueue_with_snapshot`/`restore_local`, дополнительно сверяют snapshot/version |
| Refusal durable до draft, export failure не теряет bytes, scope/profile drafts после restart/overview | Остальные три outbox tests перенесены на SQLite draft/held tail; [local tests](../crates/outbox/tests/local.rs) сохраняют реальные injected write/export faults, SQLITE_FULL, CAS, все оси scope; [storage tests](../crates/live/tests/storage.rs) — FIFO barrier/commit-before-send и сбои; B3.1 [pure recovery](../crates/live/tests/recovery.rs) по-прежнему принимает opaque rejected/malformed bytes |

Удалены только obsolete проверки конкретного механизма: gpdoc↔XML interoperability (приложение не использует gpdoc), diff/remap и small-wire disjoint full-text rewrite (вместо полного текста команды уже адресные). Полезная конкуренция в непереписанной середине проверяется `cross_block_edit_keeps_input_in_every_source`, `clear_middle_across_join_and_restore_in_one_step` и `edit_three_blocks_keeps_concurrent_input_in_every_source`. Файловый archive/retiring и default-path API не сохраняются ради тестов: wrong-schema fixture — неизменные байты, missing-snapshot disk fixture — прямой SQL. Старые файлы пользователей не удаляются и не мигрируются.

## Native identity B6.3a

Политика/точные opt-in и оставшиеся product defaults — [security](security.md#изоляция-native-test-identity-b63a). Изоляция — отдельная feature, не побочный эффект `native-tests`. Без БД, настоящего приложения и Keychain:

```sh
python3 -B -m unittest discover -s scripts/tests -v
cargo test --offline --locked -p nerveboard-desktop --features native-tests
cargo test --offline --locked -p nerveboard-desktop --features native-tests,isolated-test-identity
cargo test --offline --locked -p nerveboard-desktop --features isolated-test-identity identity::
cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests,nerveboard-desktop/isolated-test-identity -- -D warnings
cargo fmt --all --check
```

Rust проверяет compile-time выбор, каждый отсутствующий/пустой launch-параметр, loopback/порты, profile traversal/symlink и отдельные vault capabilities; все три vault wrappers отказывают в `cfg(test)` **до OS вызова**. Task-card fixtures явно задают root в уникальном target-каталоге, не используют device defaults. Python проверяет manifest/plist, отсутствие product fallback, отказ до subprocess для старого/отсутствующего бинарника, точный handshake path, profile/server/env scrub и только явный local mock. DB URL tests по-прежнему без соединений.

Сборка и **только локальная ad hoc упаковка**, без запуска app:

```sh
CARGO_NET_OFFLINE=true bash scripts/package-macos.sh --test-identity
```

Результат: `target/native-test/debug/Nervboard Native Test.app`; debug включает **обе** features. `--release --test-identity` выбирает ту же изолированную identity без driver, helper отвергнет его как GUI-test binary. Обычный `package-macos.sh [--release]` сохраняет product identity/output. Cargo cache общий `target/{debug,release}`: последующий Cargo build может заменить там loose binary другим feature-набором, но helper запускает проверенную копию **внутри test bundle**, не loose binary и не product app. Упаковщик сверяет безопасный `--print-build-identity` до копирования/подписи; сама команда ничего не читает из профилей и не инициализирует GPUI. Не открывать `.app` по имени.

Сценарии B6.3b1–b4 запускают проверенную копию бинарника напрямую. Профили в `/tmp`, запуск незакреплённого бинарника и пустой адрес сервера отклоняются. [NervBot](#nervbot-b67a) заблокирован до обращения к серверу, API и ОС. Для [локальной приёмки](#локальная-приёмка-macos-b911) доступен явный список оконных сценариев.

## Основные native scripts B6.3b1

Адаптирован **код** `native-first-run.py`, `native-smoke.py`, `native-duo.py`, не actual GUI. `Window` объединён в существующем smoke helper, `duo.Window` остаётся alias для следующих port. Бывшая адресация `NOTE_INPUT + value` намеренно отказывает, а не эмулирует Textarea. Контракт:

- Настоящая поверхность: `id:block-note-surface label:"Текст заметки" within=editor`. Read-only `id:block-note-state within=block-note-surface` под `native-tests` даёт JSON label `protocol=block-surface-v1`, ordered `blocks[{id,text,tasks,kind,number,bold}]` ([типы](#два-окна-и-типы-блоков-b71g), [оформление](#жирное-начертание-в-двух-окнах-b72f)), [`group`](#группы-блоков-в-двух-окнах-b73f), UTF-16 `selection{start,end,reversed}`, ready/connected/pending/held/error/writable/unsubmitted/history. Task markers — реальные U+FFFC + `(UTF-16 offset, canonical UUID)`, не `[[issue:…]]`; driver использует существующие native accessibility readers. Product labels не меняются; нет fake value, debug text endpoint или model setter.
- Готовность проверяется по ready/view, **не enabled undo** (на новом снимке оба стека пусты). До ухода ожидаются acknowledged `pending=0/held=0/connected`, exact texts/IDs/order; duplicate IDs/refusal/UI draft/error — failure, не retry/ослабление.
- Ввод идёт через реальные driver click/key/type/native callbacks. Kit `type` вызывает callback **на каждый scalar**, не вставляет всю фразу одной командой модели. С B6.4b длинный append — **одна driver-команда без ACK-wait между символами**; exact texts/IDs/order и acknowledged queue проверяются после burst. Structural keys отдельны. Peer history fixture использует один `!` = один шаг undo. Caret проверяется между двумя отдельными anchored inserts до/после курсора, не ожидает прежний full-text diff/remap.
- Каждый entrypoint создаёт новый run (`exist_ok=False`), pin из checked test bundle и readonly `build-manifest.json` (identity + SHA-256), отдельные `client-*` и own `screens`. Перед каждым exec manifest/hash/handshake проверяются вновь; профиль обязан относиться к тому же run. При restart нужны explicit прежний профиль и текущий адрес своего сервера. Child после terminate/kill обязательно reaped; implicit reuse/fallback нет. Унаследованы только platform/locale essentials; secrets/proxy/DB/driver flags отбрасываются. Старые runs не чистятся.
- First-run: регистрация/создание двух блоков/Unicode/relogin IDs/order. Smoke: notes/tasks/board/tools без вызовов провайдера. Duo: split/move + peer input + own undo/redo, join/undo, точный порядок/уникальность и синхронизация обоих клиентов, relogin и process restart без сброса содержимого, anchored caret. Это **написанные сценарии**, не результаты GUI-прогона.

Проверки B6.3b1 без приложения/БД/Keychain: Python **33 passed** (14 новых pure/mock checks pin/env/profile/selector/restart/entrypoints/no fallback + 19 прежних). Desktop **54 passed** с `native-tests` без/с identity: новый TestAppContext тест читает реальный label/value, ready при disabled undo, input/split/move/IME observation; существующий host тест дополнен проверкой task UUID marker через reader. Fmt, strict workspace Clippy с обеими features, normal product check, Python AST syntax прошли; собран только новый test app с ad hoc подписью. Точные команды, ранний compile failure и логи — [handoff](handoff.md#b63b1-основные-native-scripts). **В B6.3b1 GUI/БД/API/Keychain/OS IME не запускались.** Последующие B6.4a/b actual результаты — ниже; task port B6.3b2 не является их повтором.

## Конкурентный повтор создания задачи B8.1

[Автономные проверки](../scripts/tests/test_native_issue_concurrent.py) запускаются командой `python3 -B -m unittest discover -s scripts/tests -p test_native_issue_concurrent.py -v`. Ответы PostgreSQL, HTTP и окон имитируются.

После [подготовки и согласования](../README.md#проверки-для-разработчиков) запустите `python3 -B scripts/native-issue-concurrent.py` с явным `TEST_DATABASE_URL`. Нужны отдельный тестовый экземпляр PostgreSQL, `psql` и два скрытых окна Kit. Владелец работает через локальный прокси, читатель подключается к серверу напрямую. У каждого свой профиль.

1. Владелец выделяет «Срок» в начале абзаца «Срок и документы» и нажимает «Создать задачу». [Прокси](../scripts/native-issue-create.py) передаёт один PUT по двум соединениям с одинаковыми ID запроса и телом. Отдельная транзакция удерживает [блокировку создания](../apps/server/src/issues.rs) для этого пространства, автора и запроса. До её снятия в `pg_locks` должны одновременно ждать два разных процесса PostgreSQL.
2. [Сценарий](../scripts/native-issue-concurrent.py) ждёт ответы 201 и 200 с одинаковой задачей `ЗАП-1`. Прокси обрывает тело ответа 201. Заметка на обоих клиентах остаётся без ссылки. На снимке `01-response-lost-owner.png` проверьте, что подсказка о повторе видна целиком и не содержит адреса запроса. По кнопке «Повторить создание» тот же PUT должен вернуть 200 и прежний UUID.
3. В обеих копиях ожидается единственная ссылка на позиции 4 в UTF-16, на сервере одна новая ревизия. Отмена убирает только ссылку, повтор возвращает её. Каждое действие добавляет одну ревизию. Список задач с учётом архива остаётся прежним. Сценарий добавляет через API карточку на доску с тем же UUID задачи. Читатель открывает её без возможности редактировать.
4. После завершения операции оба клиента перезапускаются с прежними профилями и открывают задачу по ссылке из заметки. Проверьте права на карточке, неизменность снимка заметки, задачи и доски, отсутствие повторной отправки и пустую историю. В `target/native-runs/<UUID>/` сохраняются `issue-concurrent.json` и снимки в `screens/`. Перезапуск до ответа сервера проверяется [отдельно](#перезапуск-до-ответа-при-создании-задачи-b82).

## Перезапуск до ответа при создании задачи B8.2

Без окон и PostgreSQL запустите `python3 -B -m unittest discover -s scripts/tests -p test_native_issue_restart.py -v`. [Тесты сценария](../scripts/tests/test_native_issue_restart.py) используют временную SQLite и имитируют HTTP и Kit. Команда `cargo test --offline --locked -p nerveboard-desktop --features native-tests notes::surface::tests::creation` проверяет [редактор](../apps/desktop/src/notes/surface/tests/creation.rs), в том числе удаление блока, смену ревизии и прав, архив, очередь правок, отмену до подтверждения и конфликт записи SQLite.

После [отдельного согласования и подготовки](../README.md#проверки-для-разработчиков) запустите `python3 -B scripts/native-issue-restart.py` с явным `TEST_DATABASE_URL`. Нужны новый тестовый экземпляр PostgreSQL 18, `psql`, тестовая сборка и два скрытых окна Kit с новыми синтетическими профилями. Читатель подключается напрямую, владелец через локальный прокси. Keychain, Launch Services, системный буфер обмена и внешние сервисы не используются.

1. Владелец выделяет «Срок» во втором из двух одинаковых абзацев и нажимает «Создать задачу». Прокси удерживает весь ответ 201 до выхода клиента. Когда сервер уже показывает задачу, кнопка «Создаём задачу…» ещё заблокирована, ссылок нет. Команда `quit` драйвера Kit завершает процесс штатно. Эта проверка не охватывает аварийное завершение или системное закрытие окна.
2. После выхода сценарий проверяет в SQLite один незавершённый запрос с исходными ID, полями, блоком, смещением и ревизией. Владелец входит на тот же сервер в прежнем профиле, ставит курсор в начале первого абзаца. На снимке `02-retry-offered-owner.png` подсказка о повторе должна быть видна целиком. До нажатия «Повторить создание» второго PUT быть не должно.
3. Повтор с идентичным телом и ID должен вернуть 200 и прежний UUID задачи. В обоих окнах ожидается одна ссылка во втором блоке на позиции 4 в UTF-16. Отмена убирает ссылку, повтор возвращает её. Каждое действие добавляет одну ревизию. Читатель не может создавать задачи и открывает ту же карточку с доски для чтения.
4. Владелец открывает задачу по ссылке и архивирует её. После возврата в заметки у обеих ролей в подписи кнопки видна пометка «В архиве». Карточка доступна только для чтения, снимок заметки и доска неизменны. После выхода владельца его очередь и таблица незавершённых запросов пусты.

[Сценарий](../scripts/native-issue-restart.py) сохраняет `issue-before-restart.json`, `issue-restart.json` и `screens/` в `target/native-runs/<UUID>/`. [Результат и дополнительная сверка с PostgreSQL](handoff.md#проверка-b82-в-двух-окнах) относятся к указанной там ревизии.

## Task scripts B6.3b2

**Текущий actual результат B6.4d: link/create/assignee 3/3 PASS** на свежем synthetic PG18.7 после bounded marker fix. Исторические B6.3b2 code-only/B6.4c FAIL ниже сохранены; [точные результаты и cleanup](handoff.md#b64d--bounded-task-marker-hit-testing).

`native-issue-link.py`, `native-issue-create.py`, `native-issue-assignee.py` используют готовые core helpers; production links/create не переписывались. `native_task_observation.py` — только read-only reader/selectors поверх существующего `block-note-state`: exact text/ID/order/UTF-16 marker UUID, pending=held=0, error/draft refusal и явный writable=false для читателя. Переход по `role:button id:note-task-<index>` выбирается по единственному UUID marker, не Textarea/value/координатам токена. Кнопки — siblings scroll `editor`, поэтому selector не ограничивается `within=editor`; pure regression B6.4d фиксирует эту границу. Kanban/roadmap — UUID + label. Board canvas сохраняет настоящий pointer click по известной позиции synthetic карточки, а API проверки связывают её UUID с note и сохранённой задачей среди decoys.

Каждый entrypoint использует готовые `duo.pinned_client/window`: fresh run, checked pin/manifest/identity, own screens и per-client profiles; каждый completed-operation restart явно передаёт прежний профиль и текущий owned server (owner create — тот же proxy, reader — прямой сервер). Ввод только driver click/key/type, без model setter/fake DOM/ACK pacing. Create проверяет byte-identical body/request ID, 201→200/один issue/один embed, undo только embed сохраняет issue; отдельный source-блок удаляется native cross-block replacement до retry, не восстанавливается и не получает ссылку до явного выбора нового места. Длинный `type` остаётся per-scalar history, не одним undo. Reader no-write/roles/revocation и точное сохранение assignee/status/dates остаются assertions.

В B6.3b2 проверено **только без приложения/соединений**: `python3 -B -m unittest discover -s scripts/tests -v` — **54 passed** (35 прежних + 19 новых); AST всех **23** Python files под `scripts`, `git diff --check` — PASS. Новые pure/mock tests проверяют сами entrypoints/restarts, selectors/UUID/readonly state, unsafe proxy target до sockets, HTTP loss через mocked handler, сценарные assertions/no fallback и сохранение issue при undo. Это не приёмка B8/in-flight restart. Последующие actual результаты — ниже.

### Actual task runtime B6.4c

**Исторический результат, blocker устранён B6.4d:** 23.12.2026 **0/3 PASS**, link FAIL на трёх новых PG18.7 clusters (**17.800/17.282/17.063 s**), create/assignee тогда не запускались. Реально проверены picker insertion/canonical UUID `p:0` и exact acknowledged owner/reader state. Click по пустому краю task-only paragraph открывал карточку; native no-write/board/roles/restart и все create/assignee assertions в этом прогоне не завершены. Последний probe фиксирует bounds и click и проверяет note немедленно, до type/key: это не stale-input timeout и не повод для retries. Выданное тогда задание на failing geometry/host regression, отдельный marker hit-test и повтор трёх scripts выполнено B6.4d. Перезапуск до ответа проверен позднее в [B8.2](#перезапуск-до-ответа-при-создании-задачи-b82).

Current server build PASS (**18.149 s**), test app B6.4b актуален/checked, не rebuild. Два временных harness experiments сняты, source scripts/tests равны baseline; Python **54 PASS**, AST **23** scripts + runner, diff-check. Все **9** own children/3 server endpoints и **3** PG остановлены, schemas очищены, evidence сохранено. [Точные попытки, capacity и cleanup](handoff.md#b64c--actual-task-runtime-blocker), `target/verification/b6.4c/{defect.md,artifact-evidence.json}`. Никаких Keychain/Launch Services/OS dialogs/provider calls/real data/cleanup deletions.

### Bounded marker regression B6.4d

Два новых persistent-host теста в [surface/tests.rs](../apps/desktop/src/notes/surface/tests.rs) проверяют task-only blank click и матрицу task-only/mixed Unicode/wrapped+literal newline × owner/viewer. Настоящий headless AppleTextSystem воспроизвёл исходный zero-advance FAIL; итоговый набор проверяет bounded marker/button UUID, whitespace/caption/outside, Shift/drag/selection intent, caret/native UTF-16 и zero Push у читателя. Geometry contract — [editor](editor.md#production-host-b62b); это не OS IME/VoiceOver acceptance.

Финальные headless/build/Python и actual 3/3 task PASS, сохранённый первый selector FAIL, точные команды/артефакты/cleanup — [handoff](handoff.md#b64d--bounded-task-marker-hit-testing). Pointer input, assertions/timeouts/retries/pacing исходных scripts не ослаблены.

## Archive/task-cycle/recovery B6.3b3

`native-archive.py`, `native-task-cycle.py`, `native-recovery.py` используют существующие `duo.pinned_client/window`, `smoke.Window`, identity guards и task UUID observation без нового driver/framework. Fresh run/pin/readonly manifest/screens и per-client profiles; каждый restart передаёт прежний явный profile и текущий owned endpoint, peer recovery — тот же proxy. Только click/key/type; нет note Input.value/текстовых токенов, hand-encoded Yjs fixture, model setter или файлового archive/retire. Core helpers и task reader error gate **не изменены**.

- **Archive:** exact `p`/U+FFFC/task UUID и snapshot bytes/revision до/после rename/archive; active lists пусты, task version меняется только на archive, board хранит тот же объект/UUID. Viewer и оба читателя архивной заметки выполняют реальные type/Enter/undo с no-write assertion. Для expected denial после отзыва membership selector уже известной cached кнопки фиксируется **до** отзыва; нельзя использовать healthy reader после ожидаемой socket-ошибки. Затем старый button обязан отказать в открытии карточки, без fallback. Owner process restart открывает тот же archived note/task, история пуста.
- **Task cycle:** два edit views одной задачи из note/board, конфликт → только явный rebase → assignment/status/dates/version, Kanban/roadmap с UUID selectors; обе process restarts сохраняют note snapshot/UUID и board/task fields.
- **Recovery entrypoint:** одна unpaced native burst с Unicode/emoji; offline peer пишет один scalar, online peer — другой; reconnect сходится, personal undo/redo сохраняет чужой ввод. Revision учитывает native scalar callbacks, не старые full-text edits. Отдельный `read_observation` только читает текущую projection/UTF-16 markers/selection/live flags. `Event::Offline` допускает transport error при `ready=true/connected=false`; stopped/held/UI refusal — failure, не retry. После acknowledged shutdown/reap читается диск и оба клиента перезапускаются с теми же endpoint/profile; это **не pending/ACK-loss restart acceptance**.
- **Диск:** `disk_evidence` читается только после завершения всех писателей. Проверяются путь профиля, адрес сервера, BLOB UUID пользователя, страницы, версии и правок, снимок, FIFO `seq`, исходные байты, черновик и признаки отказа. При пустом или отсутствующем WAL используется `mode=ro&immutable=1`. С B6.4e при непустом WAL обязательна новая `disk-evidence-client-*` в том же каталоге прогона: SQLite открывает только побайтную копию БД и WAL в `mode=ro`, создавая SHM в копии. SHA-256 файлов исходного каталога SQLite сверяются до и после чтения. Без checkpoint и исправления данных.
- **Удержанная очередь:** `held_observation` отличает черновик LiveNote в памяти или на диске от UI `unsubmitted`. Первый записанный отказ удерживает весь хвост. `assert_retained` проверяет неизменность порядка, байтов, признаков отказа, снимка и черновика. Reader не декодирует v1 и не доказывает зависимости пакетов или сетевую доставку. [Отдельный нативный сценарий](#удержание-очереди-после-отказа-b64h) проверяет очередь при смене роли.
- **Большая отмена:** [отдельный режим `--oversized-undo`](#большая-отмена-b66b) проверяет отказ локальной команды после удаления большого абзаца и правки коллеги.

**Статус нативных сценариев:** [обе ветки явного решения в GPUI прошли B6.5d (2/2 PASS)](#выбор-после-отказа-b65c), [большая отмена прошла B6.6b](handoff.md#b66b--большая-отмена-в-gpui).

В B6.3b3 прошёл 81 тест без GUI/PG. В B6.4e добавлены [четыре проверки WAL](../scripts/tests/test_native_archive_recovery.py): последняя запись видна в копии, исходные файлы не меняются, небезопасный путь или открытый писатель отклоняются, изменение источника обнаруживается. [Нативный прогон B6.4e](handoff.md#b64e--actual-archivetask-cyclerecovery): **3/3 сценария PASS**. Копия WAL проверена отдельно на данных первой неудачной попытки. При успешном повторе recovery на новом контуре непустого WAL не было.

### Большая отмена B6.6a

[Генератор](../crates/e2e/examples/oversized_undo.rs) выдаёт детерминированный JSON `format: "native-oversized-undo-v1"`. `seed_pushes` — два упорядоченных `ClientMessage::Push` с фиксированными `change_id` и массивами байтов Yjs V1; runner отправляет исходные сообщения по WS в новую заметку и дожидается точного ACK каждого до создания двух окон. `snapshot` — ожидаемые V1-байты после второго Push, для побайтной сверки и проверки revision 2. `blocks` — упорядоченные `{id, text}` для `ids` и `large_texts` в [`oversized_undo`](../scripts/native-recovery.py); это один обычный `p` без задач с буквальными LF и 262 145 байтами ASCII. При `cmd-a backspace` должен остаться пустой `p`. Снимок не является телом HTTP-запроса: создание страницы принимает заголовок, API ресурсов ограничивает входное тело 16 КиБ, а каждый Push проходит отдельные бинарный (256 КиБ) и JSON/WS (`4 × 256 КиБ + 1024`) лимиты.

Перед сборкой — ≥3 GiB без очистки. Из корня репозитория, для нового файла (существующий не перезаписывать):

```sh
(set -C; cargo run --offline --locked -q -p nerveboard-e2e --example oversized_undo > target/oversized-undo-v1.json)
cargo test --offline --locked -p nerveboard-e2e --example oversized_undo
python3 -B -c 'import sys; sys.path.insert(0, "scripts"); import importlib; r=importlib.import_module("native-recovery"); print(r.load_oversized_fixture(r.DEFAULT_OVERSIZED_FIXTURE)["sha256"])'
```

Rust-тесты пропускают seed, удаление и чужой `!` через серверную функцию `merge_snapshot` и доставляют правки двум настоящим `Editor`. Удалённый текст на байт длиннее **бинарного лимита пакета**; повторные undo возвращают `UpdateTooLarge { max_bytes: 262144 }`, сохраняя байты локального снимка, выделение и историю. Отдельный вариант создаёт непустой redo, после отказа проверяет повтор малой правки и её отмену, затем снова тот же отказ большой отмены. Граница снимка покрыта существующими [sync-тестами](../crates/sync/tests/block_history.rs).

### Большая отмена B6.6b

**Повтор требует отдельного разрешения и нового изолированного контура.** Нужны `websockets` 15, `psql`, явный `TEST_DATABASE_URL` своей новой синтетической БД `_test` на loopback PG18, актуальный сервер и [тестовая сборка с обеими features](#native-identity-b63a). Внутри этого контура:

```sh
python3 -B scripts/native-recovery.py --oversized-undo --fixture target/oversized-undo-v1.json
```

Путь по умолчанию — тот же файл от корня проекта. Для другого файла передайте `--fixture` вместе с `--oversized-undo`. Без аргументов запускается прежний сценарий восстановления связи. [Автономные тесты](../scripts/tests/test_native_archive_recovery.py) используют сжатую копию вывода Rust и моки, не требуют локального артефакта.

1. До закрепления бинарника и запуска сервера проверяются SHA-256 **всего вывода Rust с завершающим LF**, точные поля, порядок UUID, размеры пакетов, кадров, снимка (до 4 МиБ) и абзаца. Python не создаёт пакеты или текст. На новой странице ревизии 0 начальный непустой снимок HTTP должен совпасть с WS. Каждое `Applied` должно вернуть исходные ID и байты на ревизиях 1 и 2. Только после сверки HTTP с `snapshot` открываются два окна с новыми профилями.
2. В обоих окнах проверяются точные блоки и пустая история. Удаление даёт ревизию 3, чужой `!` — 4. После `cmd-z` ожидаются «Ввод не сохранён · текст только в памяти», «Скопировать ввод» и «Вернуться к заметке». Сам текст красной плашки не имеет отдельной метки для драйвера; снимок экрана делается до сброса. Нажимается только «Вернуться к заметке». Проверяются текст, выделение, пустая очередь, состояние коллеги и серверный снимок. После сброса доступность отмены и повтора должна совпадать с исходной (непустая ветка повтора отдельно проверяется в Rust).
3. После выхода обоих клиентов проверяются пустые очереди SQLite, отсутствие черновиков и прежний серверный снимок. В новом `target/native-runs/<UUID>/` сохраняются два PNG в `screens/` и `oversized-undo-proof.json` с хешем, ответами сервера, наблюдениями окон и диска.

В [нативном прогоне B6.6b](handoff.md#b66b--большая-отмена-в-gpui) runner дополнительно сверил весь `page_changes` при каждом чтении снимка и перед снятием схемы. Для воспроизведения важны две детали: у активной [Page](../crates/core/src/lib.rs) поле `archived` может отсутствовать, а центр высокого абзаца лежит вне окна. Для повторного прогона с ручками блоков B7.3 щёлкайте по первой строке посередине ширины поверхности, за пределами ручки. До `Cmd-A` проверьте фокус.

### Перезапуск до ACK B6.4g

[Отдельный сценарий](../scripts/native-recovery-before-ack.py) проверяет одну уже принятую сервером правку. Прокси пропускает исходный `Push`, но не передаёт первый `Applied`. После проверки журнала `page_changes` и `pending=1` сценарий завершает только первый клиент через `SIGKILL`, дожидается выхода и читает SQLite до открытия того же профиля. В `before-ack.json` сохраняются пакет, ответ, снимок, журнал, состояние окна и очередь.

Новый процесс должен повторить тот же ID и байты. Пока второй ответ задержан, в окне по-прежнему одна неподтверждённая правка. После передачи ответа очередь должна опустеть без смены версии локального снимка, новой серверной ревизии или записи в истории отмены. Результат — `after-ack.json`. [Нативный прогон и сверка SQLite](handoff.md#b64g--перезапуск-до-ack) · [Автономные проверки](../scripts/tests/test_native_recovery_before_ack.py). Сбой до записи на сервере и восстановление нескольких правок этим прогоном не проверялись.

### Удержание очереди после отказа B6.4h

**[Нативный прогон на PG18.7 — PASS](handoff.md#b64h--удержание-очереди-после-отказа).** Все три копии SQLite сверены после штатного выхода, WAL не остался. [Автономные регрессии](../scripts/tests/test_native_recovery_refusal.py) используют синтетические потоки WebSocket и наблюдения; [проверки WAL](../scripts/tests/test_native_archive_recovery.py) — собственные SQLite-фикстуры.

Для следующего разрешённого прогона: `python3 -B scripts/native-recovery-refusal.py` из корня на macOS. Нужны актуальные сервер и [тестовая сборка с обеими features](#native-identity-b63a), `psql` в `PATH` и явный `TEST_DATABASE_URL` новой собственной синтетической БД `_test` на loopback PG18. Использовать [общие правила изоляции](#основные-native-scripts-b63b1). [Сценарий](../scripts/native-recovery-refusal.py) трижды открывает одну страницу под одним аккаунтом через тот же прокси, с тем же закреплённым бинарником и профилем `client-writer`:

1. **`queued.json`.** Одна команда `type "Да!"` даёт три последовательные правки. Прокси удерживает первый `Push` без передачи серверу. После `quit` и ожидания выхода в SQLite должны быть все три записи без отказа и черновика, первая совпадает с перехваченным ID и байтами. Это исходная очередь для побайтной сверки хвоста.
2. **`refused.json`.** Повтор первой правки задержан. После восстановления текста и `pending=3` у участника с правом записи владелец меняет его роль в команде на `viewer` и проверяет результат через API. Как в [сетевом E2E](../crates/e2e/tests/network/recovery.rs), запись отклоняет сам сервер. Прокси передаёт исходный кадр и требует настоящий `forbidden: This page is read-only` в ответ. В окне ожидаются «Да!», `pending=held=3` и черновик на диске. В SQLite меняются только отметка отказа первой записи и `draft` с полным текстом. Сверяются `seq`, ID и байты **всех** пакетов, версия и байты локального снимка.
3. **`reopened.json`.** До входа владелец возвращает `member`. Требуется именно `recorded server refusal`, а не блокировка правами. В редакторе остаётся пустой серверный абзац `p`, весь локальный текст доступен отдельно в SQLite. Показан статус удержания трёх правок и доступна кнопка черновика. Диск должен совпасть со второй фазой. После настоящего `Snapshot` клиент должен закрыть подписку без единого кадра ещё до команды выхода.

Каждый раз сверяются исходный HTTP-снимок, ревизия 0 и пустой `page_changes` всей схемы. Дополнительный клиентский кадр или подписка — ошибка. JSON и PNG остаются в `target/native-runs/<UUID>/`; чтение диска — только после завершения писателя, непустой WAL — с отдельной копией `disk-evidence-client-writer-<фаза>/`. Отсутствие повтора проверяется до выхода третьего процесса и завершения обработчиков прокси. Проверка охватывает отказ при смене роли и последовательный ввод одного автора. Независимый хвост и другие области проверяет E2E. Сценарий не вызывает буфер обмена, не моделирует `page_full` и не проверяет явный пользовательский повтор или отказ от черновика.

### Выбор после отказа B6.5c

**[Нативный прогон B6.5d на PG18.7 — 2/2 PASS](handoff.md#b65d--нативная-проверка-выбора-после-отказа).**

`cargo test --offline --locked -p nerveboard-desktop --features native-tests notes::surface::tests::rejection` — [интеграционные тесты](../apps/desktop/src/notes/surface/tests/rejection.rs) настоящего `Desktop::open_page`, редактора и persistent LiveNote. `TestAppContext`, тестовый буфер, временный профиль SQLite и локальные HTTP/WS-заглушки. Проверены отмена кнопкой и Escape, двойной клик, длинный Unicode и несколько страниц очереди, копирование, исходные пакеты/ACK поверх чужого ввода, удаление с новым вводом, смена прав, профиля и входа, конкурентное изменение FIFO, ошибка нового снимка, IME и потерянный ответ создания задачи с прежним request ID.

Автономные регрессии сценария находятся в [`test_native_recovery_resolution.py`](../scripts/tests/test_native_recovery_resolution.py): они проверяют строгие predicates обзора, порядок/ID/байты, ACK-журнал, отсутствие Push до выбора, сохранность SQLite-доказательства и замену экспорта первой новой правкой. Запуск без GUI, PostgreSQL и системного буфера: `python3 -B -m unittest discover -s scripts/tests`.

Сценарий [`native-recovery-resolution.py`](../scripts/native-recovery-resolution.py) требует отдельного разрешения и использует актуальный pinned test bundle, новый loopback PG18 `_test`, отдельные страницы, аккаунты и профили (`client-writer-retry`, `client-writer-discard`). Исходный [`native-recovery-refusal.py`](../scripts/native-recovery-refusal.py) остаётся регрессией B6.4h.

Для каждой ветки сценарий независимо воспроизводит [B6.4h](#удержание-очереди-после-отказа-b64h) до восстановленной роли и проверяет отсутствие отправки до выбора. В `rejection-change-0`…`-2` сверяются порядок, ID, размер и статус, в `rejection-draft` — «Да!». Обзор проверяет точные кнопки `Повторить отправку`, `Отказаться от правок…`, затем `Отмена` и `Удалить всю очередь`; `local-draft` не нажимается и системный буфер не используется.

1. В профиле retry: `rejection-discard` → `rejection-warning` → `rejection-cancel` оставляет прежнюю очередь без Push. Затем `rejection-retry` разрешает GET списка команд и новую WS-подписку; три исходных ID и байты проходят FIFO с настоящими ACK, а серверная ревизия/`page_changes` и SQLite подтверждают пустую очередь и сохранённый экспорт.
2. В отдельном профиле discard со своим отказом: `rejection-discard` → `rejection-confirm` открывает в редакторе свежий серверный снимок без Push. После штатной остановки writer в SQLite сверяются пустая FIFO, новая версия записи, прежний локальный снимок и черновик. Отдельный перезапуск делает первую новую правку, которая получает настоящий ACK, удаляет старый экспорт и сохраняется на сервере. Следить за `rejection-status`, `note-live-state` и `block-note-state`. При ошибке `rejection-reopen` только обновляет доступ и состояние.

Каждое дисковое доказательство собирается только после выхода и `wait()` соответствующего writer; непустой WAL читается только из побайтной копии по правилам B6.4h. Скрипт использует реальные ответы сервера и проверяет роль, ревизию и журнал; SQLite пишет только приложение.

## Настройки, смена сервера и моды B6.3b4

Три сценария используют [общие проверки запуска](#основные-native-scripts-b63b1) `duo.pinned_client` и `duo.window`. У каждого свой `target/native-runs/<UUID>/` с проверенным бинарником, профилем и снимками экрана. На каждом старте проверяется начальный адрес в форме входа. Только после завершения процесса можно повторно передать его профиль и тот же бинарник. Адрес берётся от работающего тестового сервера. Файл `server-url` служит только для сверки после авторизации. Заметка проверяется через `native_task_observation.note`: единственный блок `p`, точный текст, без ссылок, запись доступна, есть связь, нет очереди, ошибок и непринятого ввода, при открытии история пуста.

- [Роли](../scripts/native-settings-roles.py): две компании, три команды, семь прямых API-отказов с проверкой статуса. Сессия владельца отзывает права перед созданием команды, приглашением и подтверждением смены роли. Ожидаются отказ, обновлённое меню и прежнее состояние на сервере.
- [Сервер и аккаунт](../scripts/native-server-switch.py): четыре роли, проверка подключения, пустые личные настройки у новых пользователей. При A → B пароль очищается, затем пароль A не подходит B и не меняет сохранённый адрес. После успешного входа на B перезапуск явно получает B. На B и при возврате на A сверяются разные тексты и папки модов, ID страниц, ревизии и байты снимков. Непустой снимок ревизии 0 сам по себе не доказывает запись.
- [Моды](../scripts/native-mods.py): три запуска, выдача и отзыв разрешения, отчёт, изменение пакета и возврат пропавшего каталога. После первого выхода в **уже созданной пустой** `notes-v1/<хеш сервера и пользователя>/outbox.sqlite3` одна транзакция добавляет по удержанной записи и читаемому `outbox_local.draft` в трёх областях: своя, другой сервер, другой пользователь. Две контрольные записи в той же базе выявляют пропуск любого SQL-фильтра. Все UUID страниц синтетические, отсутствуют на сервере и отличны от открытой страницы. В «Данных» ожидаются очередь **1**, черновики **1** и одна кнопка «Скопировать черновик». Буфер обмена и Finder не вызываются. Снимок живой заметки не должен измениться. Байты фикстуры непрозрачны: это проверка обзора, не отказ сервера, доставка или восстановление LiveNote.

[Нативная проверка B6.4f](handoff.md#b64f--нативная-проверка-настроек): **3/3 PASS**. Два первых сбоя смены сервера исправлены в проверках. Введённый путь виден до завершения сканирования, а меню в это время игнорирует переходы. Перед навигацией сценарий ждёт доступности `mods-refresh`. Для снимков Kit получает путь с буквами UTF-8: `\uXXXX` в имени файла он не декодирует. [Регрессия навигации](../scripts/tests/test_native_settings.py) и [регрессия имени PNG](../scripts/tests/test_native_core_scripts.py) воспроизвели оба сбоя до исправлений; полный [набор Python](../README.md#проверки-для-разработчиков) прошёл без GUI и PostgreSQL.

## NervBot B6.7a

Проверяется только [автономный сценарий](../scripts/tests/test_native_nervbot.py) командой из [README](../README.md#проверки-для-разработчиков). [Основной скрипт](../scripts/native-nervbot.py) безусловно отказывает до создания run, проверки бинарника, открытия порта или подключения к БД. Флаги и переменные окружения отказ не снимают. Запуск с Keychain также закрыт в `smoke.child`, передача mock или Keychain через `native-bundle` отклоняется.

- Подготовленный путь: явный `TEST_DATABASE_URL` с loopback IP, портом и БД `_test` без подстановки из файла, `isolated_server`, отдельный `127.0.0.1:0` для заглушки, новая учётная запись `@example.test` и одна задача. Два скрытых окна последовательно через `duo.pinned_client/window`: один проверенный pin и `client-nervbot` того же run, повторный вход после завершения первого процесса. В окружении клиента нет `NERVBOT_*`, чтобы они не подменяли сохранённую конфигурацию. Снимки отключены и при таймауте. Кнопка копирования служит только признаком ответа.
- В тестах HTTP-обработчик получает байты в памяти без сокетов. Заглушка проверяет одноразовый Bearer, модель, `/v1/models` и `/v1/chat/completions`: список → текст и `ping` → после перезапуска текст и `ping` → вопрос с точной проекцией одной задачи → после замены ключа текст и `ping`. Любая попытка запроса на изменённый путь `/other` портит последовательность. Сохраняются только метки событий. В будущем после выхода проверяется и неизменность задачи через API своего сервера.
- Сопоставляются только ожидаемые `nervbot-v1/<SHA256(server + LF + user)>.json` и `.lock`. Для проверки наличия используется пара из тестового service и [хеша профиля, URL и UUIDv7 ключа](../apps/desktop/src/bot_profile.rs). После замены старой записи быть не должно, отключение сохраняет новую, удаление убирает её и конфигурацию. Проверка профиля на утечку — после выхода клиента. Чужой scope, ссылки, неверные URL/модель, лишние поля и повторный ID отклоняются. В Python проверка наличия пока имитируется.

## NervBot B6.7b

**Только автономно:** команды [B6.3a](#native-identity-b63a), для узкого среза `cargo test --offline --locked -p nerveboard-desktop --features native-tests,isolated-test-identity bot_profile::`. [Тесты](../apps/desktop/src/bot_profile/vault/tests.rs) используют память вместо ОС, временные профили и анонимный дескриптор. Проверяют коллизию, отказ и rollback, stale и чужие записи, смену профиля и run, перезапуск, блокировку параллельного доступа, замену, отключение, удаление и выход дочернего **тестового** процесса без деструкторов. В `cfg(test)` вызов нативного адаптера заменён безусловным отказом. Это не проверка подписи, поведения `SecItem` или отсутствия диалога на устройстве.

Контракт для будущего подключения к [B6.7a](#nervbot-b67a). **Сейчас не запускать:** [блокер подписи и политика отказа](security.md#хранилище-nervbot-b67b). Согласованная цель — настоящая Связка ключей тестового приложения. Блокировки Python остаются; команды ниже описывают интерфейс бинарника до запуска GPUI.

1. Проверять pin и handshake перед каждым exec, дополнительно требовать `nervbot_vault: "dp-receipts-v1"` (macOS debug с обеими features). Старый бинарник может проигнорировать CLI и открыть окно. Новый `target/native-runs/<uuid4.hex>/artifact/nerveboard-desktop`, заранее созданный пустой соседний `client-nervbot`, свой сервер, UUIDv7 пользователя и непрерывно занятый mock порт. Использовать `duo.window` с явным `profile` с первого окна.
2. К очищенному окружению [test identity](security.md#изоляция-native-test-identity-b63a) добавить `NERVEBOARD_TEST_NERVBOT=local-mock`, `NERVEBOARD_TEST_KEYCHAIN=synthetic-local`, `NERVEBOARD_TEST_USER_ID`, `NERVEBOARD_TEST_MOCK_URL=http://127.0.0.1:<порт>/v1` и `NERVEBOARD_TEST_RECEIPTS_FD` — номер унаследованного дескриптора ≥3. Runner держит один свежий `tempfile.TemporaryFile` (read/write, без имени, 0600) и передаёт его через `pass_fds` каждому процессу этого run. Никаких `NERVBOT_*`. Модель `test-model`, ввод `nervboard-test-<uuid4.hex>` только через защищённое от логирования поле Kit по stdin. Не писать команды, ответы драйвера и снимки в evidence.
3. `--nervbot-vault-init` один раз до окон: проверка прав, эксклюзивное создание `nervbot.lock` в run и привязка журнала. Оба окна — без аргументов, `GPUI_KIT_DRIVER=stdin`. Для `present` сверить service с manifest, передать **только** `--nervbot-vault-present <account>`; принять строго `true` или `false` и exit 0. Отсутствие подтверждения, занятый lock или ошибка — провал, не `false`.
4. После успешного init в `finally` завершить и дождаться клиентов, затем один раз `--nervbot-vault-finish` с тем же FD, включая аварийный выход клиента. Проверить exit 0 и закрыть FD. Удаляются только подтверждённые остатки с повторной проверкой отсутствия. Журнал закрывается для следующих запусков. При ошибке, требовании диалога или потере FD остановиться и сообщить о возможном остатке. При гибели самого runner или клиента **между** `SecItemAdd` и фиксацией ссылки бесспорное удаление не гарантировано. Не искать и не удалять неподтверждённое, не переиспользовать run.

## Actual isolated runtime B6.4a

23.12.2026 по отдельному узкому разрешению: actual `native-first-run.py`, `native-smoke.py`, `native-duo.py` **PASS (3/3)** через их entrypoints с task-local observation runner `target/verification/b6.4a/run-native.py`. Новый current server/test `.app`, pin/hash/manifest, hidden controllable GPUI windows, fresh synthetic PG18.7 `_test` DB/unique schemas и profiles; без Launch Services/Keychain/OS dialogs/provider API. В основных scripts ACK-paced scalar input; split/move/peer/history/join/relogin/process restart/caret проверены реально, не компиляцией.

**Исторический B6.4a high-frequency native `type` FAIL дважды** на новых clusters/profiles: полный UI draft, `unsubmitted=true/writable=false`, stale warning при pending=held=0; HTTP revision 2 и лишь 38-byte snapshot вместо полной фразы. Poscalar ACK waiting не является исправлением. Диагностика/evidence/cleanup сохранены в [handoff](handoff.md#блокер-быстрый-native-ввод-следующий-fix-b64b); production defect исправлен и повторён в **B6.4b ниже**, без pacing. Исходные проверки остановлены на первом production error каждого probe, без timeout/retry workaround. OS IME/candidate window/VoiceOver и остальные scripts остаются открыты.

`native-smoke.seed` теперь проверяет исходную page/revision **0**, nonempty byte array и затем decoded observation **empty `p`, no tasks/history**; legacy `update: []` больше не требуется. Pure regression отвергает empty/malformed bytes и wrong page/revision; Python **34 passed**. Rust не менялся; текущие build/package и Python syntax/diff проверены. Все 13 child processes и 3 собственных PG clusters остановлены, schemas/порты/PID проверены; сохранены logs/screenshots/readonly pins/profiles и UI draft export. Это не полная production GUI/IME или release acceptance.

## FIX B6.4b — ACK/status-safe typing

Контракт command revision и IME — [editor](editor.md#подготовленный-контракт-livenote-b2), исходный fail-before и точные runtime/cleanup artifacts — [handoff](handoff.md#b64b--ackstatus-safe-fast-native-typing). Desktop **57 passed** с `native-tests` без/с identity, live **46**, sync **152 / 5 ignored**, outbox **14**, workspace без desktop **279 / 22 ignored**. Fmt, strict workspace/all-target Clippy обоих feature-наборов, product check и Python **35 passed**; команды те же, что выше, все Rust offline/locked.

Новые проверки: настоящий native callback burst с queued ACK между callbacks до surface poll (сначала FAIL на прежнем коде), ACK между anchor creation/command drain, duplicate peer/own no-op, offline/reconnect без model change, deletion-only без clock advance/hidden real change, stale sync anchors с новым live token, selection/page/access/session changes, independent stop/archive gate, ACK-during-IME с/без poll, stale IME selection/access/remote/deletion отказ без enqueue; UI header при preedit/refusal не synced. Один callback — не более одного packet, duplicate native unmark не дублирует command.

Actual separately authorized runtime: **два `native-typing.py` PASS + first-run/smoke/duo PASS без scalar pacing**, fresh pin/manifest/server build, новые PG18.7 clusters/schemas/profiles. Новый probe требует один `type` исходной фразы, exact block `p`/text/caret, revision **25**, 81-byte **exact HTTP/SQLite equality**, no pending/draft, полный server content после нового reader-профиля. SQLite inspection только после exited/reaped writer, immutable read-only **лишь при отсутствии nonempty WAL**; BLOB UUID scope и отрицательные fixtures проверены pure tests. Failures reader/environment до полного PASS сохранены, assertions/timeouts не снижены. OS IME/candidate/VoiceOver, native offline/recovery/roles и остальные scripts этим не приняты; B6/B9 открыты.

## Когда работа готова

Проверен ожидаемый результат и существенный для задачи отказ. Для исправления воспроизведён исходный сбой и повторён тот же сценарий. Документация соответствует поведению. В отчёте укажите ревизию или рабочее дерево, результаты и пробелы. Если повтор прошёл после таймаута, сохраните оба результата.

## Статические проверки

В задании macOS GitHub Actions выполняется `cargo clippy --locked --workspace --all-targets --features nerveboard-desktop/native-tests -- -D warnings`. Команда охватывает пакеты рабочего пространства и тестовые цели на текущей платформе.

При пересмотре зависимостей запускайте `cargo audit` и `cargo deny --locked check`. Их результаты рассматриваются отдельно от Clippy. Открытые вопросы собраны в [реестре](technical-debt.md#зависимости).
