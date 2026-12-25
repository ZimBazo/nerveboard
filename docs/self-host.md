# Свой сервер Nervboard

## На одном компьютере

При [локальном запуске](../README.md#первый-запуск-на-macos) клиент подключается к
`NERVEBOARD_SERVER_URL=http://127.0.0.1:8788` из окружения этой копии. Адрес базы `DATABASE_URL` нужен серверу.
В [Compose](../compose.yaml) это `postgres:5432`, при запуске через Cargo на хосте —
`127.0.0.1:55433` из [`.env.example`](../.env.example). Контур копии и прямой запуск клиента — в README;
развёртывание команды ниже использует собственные параметры, не dev/test-том копии.

Если `NERVEBOARD_ALLOW_REGISTRATION` не задана, сервер разрешает регистрацию только
при привязке к адресу loopback, например `127.0.0.1:8787` по умолчанию или `[::1]:8787`.
Значение `true` или `1` открывает регистрацию на любом адресе, `false` или `0` закрывает.
При закрытой регистрации сервер отвечает `403 registration_disabled` на попытку
создать аккаунт. Вход в существующий аккаунт доступен.

В образе задано `NERVEBOARD_BIND=0.0.0.0:8787`. Сервер учитывает адрес внутри
контейнера. Локальный Compose публикует порты только на `127.0.0.1` хоста и явно
включает регистрацию. Чтобы закрыть её, добавьте `NERVEBOARD_ALLOW_REGISTRATION=false`
в отдельный локальный env-файл и выполните `docker compose --env-file /путь/к/env -p nerveboard2 up -d --wait server`.

## Сервер для команды

В примере один экземпляр Nervboard работает на Linux с Docker. Обратный прокси
на том же хосте принимает HTTPS для `board.example.org`. Подставьте свой домен.

В PostgreSQL 18 создайте отдельную базу и назначьте роль Nervboard её владельцем.
Сервер применяет встроенные миграции при запуске, до открытия порта.
Перед обновлением сделайте резервную копию базы.

Создайте вне репозитория `~/nerveboard.env` с правами `0600`. В `DATABASE_URL`
укажите доступное из контейнера имя сервера PostgreSQL и пароль в URL-кодировке.
В примере PostgreSQL предъявляет доверенный TLS-сертификат для `db.example.org`.
На время создания аккаунтов ограничьте доступ к домену участниками команды.

```dotenv
DATABASE_URL=postgres://nerveboard:PASSWORD@db.example.org:5432/nerveboard?sslmode=verify-full
NERVEBOARD_ALLOW_REGISTRATION=true
```

Из корня репозитория с `Cargo.lock` соберите образ и запустите сервер.

```sh
docker build -t nerveboard-server:local .
docker run -d --name nerveboard-server --restart unless-stopped \
  --env-file "$HOME/nerveboard.env" -p 127.0.0.1:8787:8787 nerveboard-server:local
curl -fsS --retry 5 --retry-connrefused http://127.0.0.1:8787/health
```

`GET /health` проверяет связь с PostgreSQL и возвращает `200 {"status":"ok"}`
или `503`, если база недоступна. Ошибки запуска смотрите в `docker logs nerveboard-server`.

## Домен и синхронизация

Направьте `https://board.example.org` на `http://127.0.0.1:8787`, сохраняя
пути и заголовок `Authorization`. Для прокси на другой машине опубликуйте
порт на частном адресе хоста и разрешите доступ к нему только с прокси.

Клиент получает правки заметки по защищённому WebSocket на том же домене
по адресу `wss://board.example.org/api/v1/pages/{id}/sync`. Для этого пути
включите HTTP/1.1 до сервера, передавайте `Upgrade: websocket` и
`Connection: Upgrade` и разрешите долгие соединения. Проверьте HTTPS
командой `curl -fsS https://board.example.org/health`.

## Первые пользователи

На каждом Mac откройте Nervboard.app, нажмите **Настройки подключения** и введите `https://board.example.org` в поле **Адрес сервера**, заменив домен на свой. После успешного входа или регистрации клиент запомнит адрес. Для подключения к другому серверу выйдите из аккаунта.

При запуске из терминала можно задать начальное значение поля вместо сохранённого адреса.

```sh
NERVEBOARD_SERVER_URL=https://board.example.org target/debug/Nervboard.app/Contents/MacOS/nerveboard-desktop
```

Для [запуска из исходников](../README.md#сборка-и-разработка) замените путь к клиенту
на `cargo run --locked -p nerveboard-desktop`. Проверьте адрес в настройках подключения.

После регистрации участников установите `NERVEBOARD_ALLOW_REGISTRATION=false`
в `~/nerveboard.env`. Выполните `docker stop nerveboard-server`, затем
`docker rm nerveboard-server` и повторите `docker run` выше. Войдите под двумя
аккаунтами и [проверьте совместную правку](../README.md#одна-заметка-в-двух-окнах).
Кнопка **Пригласить** даёт доступ к пространству уже зарегистрированному пользователю.

## Резервная копия и пробное восстановление

Из корня репозитория сохраните архив базы Compose в домашний каталог.

```sh
nervboard_pg() { docker compose exec -T postgres "$@"; }
archive=$(mktemp "$HOME/nerveboard.dump.XXXXXXXX") &&
  nervboard_pg pg_dump -U nerveboard -Fc nerveboard > "$archive" &&
  echo "Архив $archive"
```

После успешного `pg_dump` выполните следующий блок в том же терминале. Для проверки
другого архива сначала задайте `archive=/путь/к/архиву`. Копия останется в отдельной
базе того же PostgreSQL. Если имя занято, `createdb` остановит блок до восстановления.

```sh
(
  set -e
  restored=nerveboard_restore_$(date +%Y%m%d_%H%M%S)
  nervboard_pg createdb -U nerveboard -T template0 "$restored"
  nervboard_pg pg_restore -U nerveboard -d "$restored" \
    --single-transaction --no-owner --no-privileges < "$archive"
  for db in nerveboard "$restored"; do
    nervboard_pg psql -X -U nerveboard -d "$db" -v ON_ERROR_STOP=1 \
      -c 'SELECT current_database(), (SELECT count(*) FROM users) AS users,
                 count(*) AS pages, coalesce(sum(revision), 0) AS revisions FROM pages'
  done
)
```

Если за время проверки данные не менялись, число пользователей, заметок и сумма
их версий должны совпасть.

Для внешней базы запустите оба блока с утилитами PostgreSQL 18 и `nervboard_pg() { "$@"; }`.
Экспортируйте `PGHOST`, `PGPORT`, `PGSSLMODE=verify-full` и подставьте имена своей базы и роли.
Для `createdb` нужна роль с правом создавать базы.

## Обновление и откат

1. Подготовьте новый образ с отдельным тегом и запишите тег или digest текущего образа. Проверьте, что в файле окружения осталось `NERVEBOARD_ALLOW_REGISTRATION=false`.
2. На время переключения остановите запись, завершите работу старого сервера и сделайте копию базы по инструкции выше. Сохраните архив вне контейнера. Проверьте восстановление в отдельную базу перед обновлением.
3. Запустите новый образ с прежними параметрами подключения к основной базе. Дождитесь успешного `/health` через HTTPS. Проверьте вход обоих участников, их роли, текст заметки, связанную задачу, доску и получение правки во втором окне. Убедитесь, что новая регистрация возвращает `403 registration_disabled`.
4. Если нужна предыдущая версия, остановите новый сервер, восстановите копию до обновления в отдельную базу и укажите её в `DATABASE_URL` старого образа. Сохраните обновлённую базу для разбора. В копии не будет записей, сделанных после экспорта. До возобновления работы проверьте данные и подключение клиентов.

## Локальная проверка развёртывания

[Сценарий проверки](../scripts/check-deployment.py) использует Docker, OpenSSL 3 и Python с пакетом `websockets` версии 15.0.1. Запускайте из корня репозитория. Если образы уже собраны, достаточно последней команды.

```sh
for rev in 549a41b 90d6fa2; do
  git archive "$rev" Dockerfile .dockerignore Cargo.toml Cargo.lock apps crates |
    docker build -t "nerveboard-server:$rev" - || exit 1
done
python3 scripts/check-deployment.py nerveboard-server:549a41b nerveboard-server:90d6fa2
```

Для прогона создаются отдельная сеть Docker, PostgreSQL 18 с базой `nerveboard_test` в памяти и Nginx на случайном порту `127.0.0.1`. Клиент проверяет временный сертификат и IP-адрес без изменения системного хранилища доверия. Сценарий проверяет закрытие регистрации, обновление на существующих данных, восстановление обеих копий и обмен правками по WSS. При штатном завершении тестовые контейнеры, копии и сеть удаляются.

Для приёмки у команды отдельно проверьте настоящий домен и цепочку сертификатов с двух Mac, а также подключение к внешней PostgreSQL с `sslmode=verify-full`.
