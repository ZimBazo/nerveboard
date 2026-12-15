# nerveboard-e2e

Сетевые тесты запускают сервер на свободном порту `127.0.0.1` и обращаются к нему
через `nerveboard-client`. Нужна отдельная тестовая база PostgreSQL с правом создавать
схемы. Каждый тест применяет миграции сервера в своей схеме `nerveboard_e2e_<uuid>`.
Все соединения используют только эту схему в `search_path`. После завершения тест
удаляет её, в том числе при ошибке, таймауте или панике.

Для локального запуска выполните эти команды в корне репозитория с настройками [Compose](../../compose.yaml).

```sh
docker compose up -d --wait postgres
TEST_DATABASE_URL=postgres://nerveboard:nerveboard@127.0.0.1:55432/nerveboard_test cargo test -p nerveboard-e2e -- --ignored
```

`cargo test -p nerveboard-e2e` и `cargo test --workspace` по умолчанию показывают
сетевые сценарии как `ignored`. Явный запуск без `TEST_DATABASE_URL` завершается
ошибкой. Тесты не используют `DATABASE_URL`.

Сценарий с двумя `LiveNote` проверяет слой синхронизации, который использует GPUI.
Чтобы запустить только его с уже заданной переменной `TEST_DATABASE_URL`,
выполните `cargo test -p nerveboard-e2e live:: -- --ignored`.
