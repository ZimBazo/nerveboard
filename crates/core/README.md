# nerveboard-core

Общие типы клиента и сервера доступны из `nerveboard_core`. Базовый путь API — `/api/v1`.
Запросы и ответы используют JSON. Идентификаторы передаются строками UUID.
Кроме регистрации и входа, запросы требуют заголовок `Authorization: Bearer <token>`,
включая подключение WebSocket. Тело HTTP-ошибки — `ApiError { code, message }`.

| Метод | Путь | Тело запроса | Ответ |
| --- | --- | --- | --- |
| POST | `/auth/register` | `RegisterRequest` | `Session` |
| POST | `/auth/login` | `LoginRequest` | `Session` |
| GET | `/me` | — | `User` |
| POST | `/auth/logout` | — | 204 без тела |
| GET / POST | `/workspaces` | POST `CreateNamed` | `Vec<Workspace>` / `Workspace` |
| GET / POST | `/workspaces/{id}/members` | POST `AddMember` | `Vec<Member>` / `Member` |
| GET / POST | `/workspaces/{id}/spaces` | POST `CreateNamed` | `Vec<Space>` / `Space` |
| GET / POST | `/spaces/{id}/members` | POST `AddMember` | `Vec<Member>` / `Member` |
| GET / POST | `/spaces/{id}/pages` | POST `CreatePage` | `Vec<Page>` / `Page` |
| GET | `/pages/{id}` | — | `Snapshot` |
| GET | `/pages/{id}/sync` | — | WebSocket |
| GET / POST | `/spaces/{id}/issues` | POST `CreateIssue` | `Vec<Issue>` / `Issue` |
| PATCH | `/issues/{id}` | `UpdateIssue` | `Issue` |

Роли `owner` и `admin` позволяют управлять участниками и редактировать содержимое.
`member` может редактировать, `viewer` может только читать.

Статусы задач — `backlog`, `todo`, `in_progress`, `done`. Даты `start_date` и `due_date`
передаются как `YYYY-MM-DD` или `null`. При изменении задачи клиент передаёт в `version`
версию, которую он прочитал перед редактированием.

## Синхронизация заметки

Каждое текстовое сообщение WebSocket содержит один объект JSON с полем `type`.
Сервер отправляет `snapshot` с полем `snapshot` того же формата, что и `GET /pages/{id}`.
Для новой пустой заметки `snapshot.update` равен `[]`. Иначе это полное состояние
документа в формате Yjs Update V1 (y-octo). Байты в `update` передаются массивом чисел 0–255.

Клиент отправляет `push` с `change_id` и `update`. Сервер сообщает о принятой правке
через `applied` с тем же `change_id`, новой `revision` и `update`. При ошибке сервер
отправляет сообщение `error` с объектом `ApiError` в поле `error`.
