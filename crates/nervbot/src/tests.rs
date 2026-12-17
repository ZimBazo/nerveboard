use nerveboard_core::{ApiError, IssueStatus, Role};
use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    sync::mpsc::{self, UnboundedReceiver},
};
use uuid::Uuid;

use super::*;

struct Request {
    line: String,
    authorization: String,
    body: Value,
}

struct Fixture {
    url: String,
    requests: UnboundedReceiver<Request>,
}

// One loopback listener per service. Record each request before replying so tests can
// check exactly which writes have been sent at the point of user confirmation.
impl Fixture {
    async fn serve(responses: Vec<(u16, Value)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (tx, requests) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            for (status, response) in responses {
                let (socket, _) = listener.accept().await.unwrap();
                let mut socket = BufReader::new(socket);
                let mut line = String::new();
                socket.read_line(&mut line).await.unwrap();
                let mut authorization = String::new();
                let mut size = 0;
                loop {
                    let mut header = String::new();
                    socket.read_line(&mut header).await.unwrap();
                    if header.trim().is_empty() {
                        break;
                    }
                    let (name, value) = header.trim().split_once(':').unwrap();
                    match name.to_lowercase().as_str() {
                        "content-length" => size = value.trim().parse().unwrap(),
                        "authorization" => authorization = value.trim().into(),
                        _ => (),
                    }
                }
                let mut bytes = vec![0; size];
                socket.read_exact(&mut bytes).await.unwrap();
                let body = if size == 0 {
                    Value::Null
                } else {
                    serde_json::from_slice(&bytes).unwrap()
                };
                tx.send(Request {
                    line: line.trim().into(),
                    authorization,
                    body,
                })
                .unwrap();
                let response = response.to_string();
                let packet = format!(
                    "HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                    response.len()
                );
                socket.write_all(packet.as_bytes()).await.unwrap();
            }
        });
        Self { url, requests }
    }

    fn bot(&self) -> NervBot {
        NervBot::new(
            &format!("{}/custom/v1", self.url),
            "team/model-high",
            "fixture-key",
        )
        .unwrap()
    }

    fn client(&self) -> Client {
        Client::new(&self.url)
            .unwrap()
            .with_token("fixture-session")
    }

    fn next(&mut self) -> Request {
        self.requests.try_recv().unwrap()
    }
}

fn space(role: Role) -> Space {
    Space {
        id: Uuid::from_u128(1),
        workspace_id: Uuid::from_u128(2),
        name: "Проект".into(),
        role,
    }
}

fn issue(number: u128) -> Issue {
    Issue {
        id: Uuid::from_u128(1000 + number),
        space_id: Uuid::from_u128(1),
        key: format!("ПРО-{number}"),
        title: format!("Задача {number}"),
        status: IssueStatus::Todo,
        start_date: Some("2026-05-01".into()),
        due_date: Some("2026-05-06".into()),
        assignee: None,
        version: 17,
        archived: false,
    }
}

fn call(name: &str, args: Value) -> Value {
    json!({"id": "call_1", "type": "function", "function": {"name": name, "arguments": args.to_string()}})
}

fn tool_reply(calls: Vec<Value>) -> Value {
    json!({"choices": [{"finish_reason": "tool_calls", "message": {
        "role": "assistant", "content": null, "tool_calls": calls
    }}]})
}

#[test]
fn config_requires_a_model_key_and_clean_endpoint() {
    let local = "http://127.0.0.1:8080/v1";
    assert!(NervBot::new(local, " ", "fake").is_err());
    assert!(NervBot::new(local, "model", " ").is_err());
    assert!(NervBot::new("file:///private/", "model", "fake").is_err());
    assert!(NervBot::new("http://127.0.0.1/v1?token=redacted", "model", "fake").is_err());
}

#[tokio::test]
async fn viewer_gets_answers_only_and_provider_receives_a_minimal_snapshot() {
    let space = space(Role::Viewer);
    let foreign = Issue {
        space_id: Uuid::from_u128(99),
        ..issue(9)
    };
    let issues = json!([issue(1), foreign]);
    let mut api = Fixture::serve(vec![(200, issues); 2]).await;
    let text = "ПРО-1 нужно закончить 6 мая.";
    let mut provider = Fixture::serve(vec![
        (
            200,
            json!({"choices": [{"message": {"role": "assistant", "content": text}}]}),
        ),
        (
            200,
            tool_reply(vec![call(
                "move_issue",
                json!({"key": "ПРО-1", "status": "done"}),
            )]),
        ),
    ])
    .await;
    let bot = provider.bot();
    let client = api.client();
    let prompt = "Какой срок у ПРО-1?";
    let reply = bot.ask(&client, &space, prompt).await.unwrap();
    assert_eq!(reply.text, text);
    assert!(reply.proposal.is_none());
    let read = api.next();
    assert_eq!(
        read.line,
        format!("GET /api/v1/spaces/{}/issues HTTP/1.1", space.id)
    );
    assert_eq!(read.authorization, "Bearer fixture-session");
    let request = provider.next();
    assert_eq!(request.line, "POST /custom/v1/chat/completions HTTP/1.1");
    assert_eq!(request.authorization, "Bearer fixture-key");
    assert_eq!(request.body["model"], "team/model-high");
    assert!(request.body.get("tools").is_none());
    let raw = request.body.to_string();
    for secret in ["fixture-session", "fixture-key", "Проект", "00000000-0000-"] {
        assert!(!raw.contains(secret));
    }
    let messages = request.body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1]["role"], "user");
    let context: Value = serde_json::from_str(messages[1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(
        context,
        json!({"prompt": prompt, "issues": [{
            "key": "ПРО-1", "title": "Задача 1", "status": "todo",
            "start_date": "2026-05-01", "due_date": "2026-05-06"
        }]})
    );
    let reply = bot.ask(&client, &space, "Закрой ПРО-1").await.unwrap();
    assert!(reply.proposal.is_none());
    assert!(reply.text.contains("чтение"));
}

#[tokio::test]
async fn creation_is_bound_to_the_space_and_waits_for_apply() {
    let space = space(Role::Member);
    let created = Issue {
        title: "Проверить релиз".into(),
        start_date: None,
        due_date: None,
        ..issue(1)
    };
    let mut api = Fixture::serve(vec![(200, json!([])), (201, json!(created))]).await;
    let mut provider = Fixture::serve(vec![(
        200,
        tool_reply(vec![call(
            "create_issue",
            json!({"title": " Проверить релиз ", "status": "todo"}),
        )]),
    )])
    .await;
    let client = api.client();
    let reply = provider
        .bot()
        .ask(&client, &space, "Создай задачу проверить релиз")
        .await
        .unwrap();
    let request = provider.next();
    let names: Vec<_> = request.body["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["create_issue", "move_issue"]);
    assert!(api.next().line.starts_with("GET "));
    assert!(api.requests.is_empty());
    let proposal = reply.proposal.unwrap();
    assert!(proposal.summary().contains("Проверить релиз"));
    assert_eq!(proposal.apply(&client).await.unwrap(), created);
    let write = api.next();
    assert_eq!(
        write.line,
        format!("POST /api/v1/spaces/{}/issues HTTP/1.1", space.id)
    );
    assert_eq!(write.authorization, "Bearer fixture-session");
    assert_eq!(
        write.body,
        json!({"title": "Проверить релиз", "status": "todo", "start_date": null, "due_date": null})
    );
}

async fn confirm_move(patch_response: (u16, Value)) -> Result<Issue> {
    let issues: Vec<_> = (1..=60).map(issue).collect();
    let mut api = Fixture::serve(vec![(200, json!(issues)), patch_response]).await;
    let mut provider = Fixture::serve(vec![(
        200,
        tool_reply(vec![call(
            "move_issue",
            json!({"key": "ПРО-1", "status": "done"}),
        )]),
    )])
    .await;
    let client = api.client();
    let reply = provider
        .bot()
        .ask(&client, &space(Role::Member), "Закрой про-1.")
        .await
        .unwrap();
    let request = provider.next();
    assert_eq!(request.authorization, "Bearer fixture-key");
    assert!(!request.body.to_string().contains("fixture-session"));
    let context: Value =
        serde_json::from_str(request.body["messages"][1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(context["issues"].as_array().unwrap().len(), 50);
    assert_eq!(context["issues"][0]["key"], "ПРО-1");
    let proposal = reply.proposal.unwrap();
    assert!(proposal.summary().contains("ПРО-1"));
    assert!(proposal.summary().contains("К выполнению → Готово"));
    assert!(api.next().line.starts_with("GET "));
    assert!(api.requests.is_empty());
    let result = proposal.apply(&client).await;
    let write = api.next();
    assert_eq!(
        write.line,
        format!("PATCH /api/v1/issues/{} HTTP/1.1", issue(1).id)
    );
    assert_eq!(write.authorization, "Bearer fixture-session");
    assert_eq!(
        write.body,
        json!({
            "title": "Задача 1", "status": "done", "version": 17,
            "start_date": "2026-05-01", "due_date": "2026-05-06"
        })
    );
    result
}

#[tokio::test]
async fn move_returns_the_saved_issue_after_confirmation() {
    let mut saved = issue(1);
    saved.status = IssueStatus::Done;
    saved.version += 1;
    assert_eq!(confirm_move((200, json!(saved))).await.unwrap(), saved);
}

#[tokio::test]
async fn move_uses_the_named_snapshot_and_propagates_version_conflicts() {
    let conflict = json!({"code": "version_conflict", "message": "Changed"});
    let err = confirm_move((409, conflict)).await.unwrap_err();
    assert_eq!(
        err.downcast_ref::<ApiError>().unwrap().code,
        "version_conflict"
    );
}

#[tokio::test]
async fn move_propagates_forbidden_when_write_access_is_revoked_before_apply() {
    let denied = json!({"code": "forbidden", "message": "Access denied"});
    let err = confirm_move((403, denied)).await.unwrap_err();
    assert_eq!(err.downcast_ref::<ApiError>().unwrap().code, "forbidden");
}

#[tokio::test]
async fn unsupported_or_invalid_calls_never_produce_a_proposal() {
    let valid = call("move_issue", json!({"key": "ПРО-1", "status": "done"}));
    let cases = [
        vec![valid.clone(), valid],
        vec![call("delete_issue", json!({"key": "ПРО-1"}))],
        vec![call(
            "move_issue",
            json!({"key": "ПРО-1", "status": "done", "version": 8}),
        )],
        vec![call(
            "move_issue",
            json!({"key": "ПРО-2", "status": "done"}),
        )],
        vec![call(
            "move_issue",
            json!({"key": "ПРО-1", "status": "todo"}),
        )],
        vec![call(
            "move_issue",
            json!({"key": "ПРО-1", "status": "removed"}),
        )],
        vec![call(
            "create_issue",
            json!({"title": "  ", "status": "todo"}),
        )],
        vec![call(
            "create_issue",
            json!({"title": "a\nb", "status": "todo"}),
        )],
        vec![call(
            "create_issue",
            json!({"title": "я".repeat(251), "status": "todo"}),
        )],
    ];
    let count = cases.len();
    let api = Fixture::serve(vec![(200, json!([issue(1)])); count]).await;
    let provider = Fixture::serve(cases.into_iter().map(|c| (200, tool_reply(c))).collect()).await;
    let bot = provider.bot();
    let client = api.client();
    for _ in 0..count {
        assert!(
            bot.ask(&client, &space(Role::Member), "Измени задачу")
                .await
                .is_err()
        );
    }
    assert_eq!(provider.requests.len(), count);
}

#[tokio::test]
async fn denied_space_access_stops_before_contacting_the_model() {
    let api = Fixture::serve(vec![(
        403,
        json!({"code": "forbidden", "message": "Denied"}),
    )])
    .await;
    let provider = Fixture::serve(vec![(200, json!({}))]).await;
    let bot = provider.bot();
    let client = api.client();
    let space = space(Role::Member);
    assert!(bot.ask(&client, &space, "  ").await.is_err());
    assert!(api.requests.is_empty());
    let error = bot
        .ask(&client, &space, "Какие есть задачи?")
        .await
        .unwrap_err();
    assert_eq!(error.downcast_ref::<ApiError>().unwrap().code, "forbidden");
    assert!(provider.requests.is_empty());
}

#[tokio::test]
async fn provider_error_keeps_http_status_and_omits_response_body() {
    let api = Fixture::serve(vec![(200, json!([]))]).await;
    let provider = Fixture::serve(vec![(401, json!({"error": "Rejected fixture-key"}))]).await;
    let err = provider
        .bot()
        .ask(&api.client(), &space(Role::Viewer), "Что в работе?")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("401"));
    assert!(!format!("{err:#}").contains("fixture-key"));
}

#[test]
fn setup_limits_plain_http_to_loopback() {
    for url in [
        "http://localhost:9000/v1",
        "http://[::1]/v1",
        "https://ai.example.org/v1",
    ] {
        assert!(NervBot::endpoint(url).is_ok());
    }
    for url in [
        "http://localhost.example.org",
        "http://192.168.1.2",
        "https://key@example.org",
        "https://example.org/?key=value",
    ] {
        assert!(NervBot::endpoint(url).is_err());
    }
}

#[tokio::test]
async fn discovery_and_probe_keep_workspace_out_of_requests() {
    let mut provider = Fixture::serve(vec![
        (200, json!({"data":[{"id":"z"},{"id":"a"},{"id":"a"}]})),
        (200, json!({"choices":[{"message":{"content":"ok"}}]})),
        (400, json!({"error":"tools unsupported"})),
        (401, json!({"error":"private provider details"})),
    ])
    .await;
    let url = format!("{}/v1/", provider.url);
    assert_eq!(NervBot::models(&url, "fake").await.unwrap(), ["a", "z"]);
    assert_eq!(provider.next().line, "GET /v1/models HTTP/1.1");
    assert!(!NervBot::probe(&url, "z", "fake").await.unwrap());
    for text in ["Reply OK", "Call ping"] {
        let r = provider.next();
        assert_eq!(r.body["model"], "z");
        assert_eq!(r.body["messages"], json!([{"role":"user","content":text}]));
        assert_eq!(r.authorization, "Bearer fake");
    }
    let error = NervBot::models(&url, "fake").await.unwrap_err().to_string();
    assert_eq!(error, "Провайдер отклонил API-ключ.");
}

#[tokio::test]
async fn anonymous_catalog_does_not_allow_anonymous_probes_or_other_endpoints() {
    for error in [
        NervBot::probe(NervBot::OPENROUTER, "test", "")
            .await
            .unwrap_err(),
        NervBot::models("https://openrouter.ai/api/v1/other", "")
            .await
            .unwrap_err(),
        NervBot::models("https://api.openai.com/v1", "")
            .await
            .unwrap_err(),
    ] {
        assert_eq!(error.to_string(), "Проверьте API-ключ.");
    }
}
