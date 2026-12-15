# Свой сервер Nervboard

В примере один экземпляр Nervboard работает на Linux с Docker. Существующий
обратный прокси на том же хосте принимает HTTPS для `board.example.org`
и завершает TLS. Подставьте свой домен.

## База и запуск

В PostgreSQL 18 создайте отдельную базу и назначьте роль Nervboard её владельцем.
Сервер применяет встроенные миграции при запуске, до открытия порта.
Перед обновлением сделайте резервную копию базы.

Создайте вне репозитория `~/nerveboard.env` с правами `0600`. В `DATABASE_URL`
укажите доступное из контейнера имя сервера PostgreSQL и пароль в URL-кодировке.
В примере PostgreSQL предъявляет доверенный TLS-сертификат для `db.example.org`.

```dotenv
DATABASE_URL=postgres://nerveboard:PASSWORD@db.example.org:5432/nerveboard?sslmode=verify-full
```

В образе задано `NERVEBOARD_BIND=0.0.0.0:8787`. При таком адресе регистрация
по умолчанию закрыта. Для первой установки ограничьте доступ к домену участниками
команды и временно добавьте `NERVEBOARD_ALLOW_REGISTRATION=true` в `~/nerveboard.env`.

Выполните команды из корня репозитория с `Cargo.lock`. Docker соберёт только
сервер на Rust 1.100.1 и опубликует порт на `127.0.0.1` хоста.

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

Запустите клиент с `NERVEBOARD_SERVER_URL=https://board.example.org` и
зарегистрируйте участников команды. Затем удалите `NERVEBOARD_ALLOW_REGISTRATION`
из `~/nerveboard.env`. Чтобы применить изменения, выполните `docker stop nerveboard-server`,
затем `docker rm nerveboard-server` и повторите `docker run` выше.

После входа откройте одну заметку в двух клиентах. При успешном переходе на
WebSocket сервер отвечает `101 Switching Protocols`, и правки видны в обоих
клиентах без перезагрузки.
