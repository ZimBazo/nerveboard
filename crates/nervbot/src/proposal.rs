use anyhow::{Context, Result, anyhow, ensure};
use genai::chat::{Tool, ToolCall};
use nerveboard_client::Client;
use nerveboard_core::{CreateIssue, Issue, IssueStatus, Space, UpdateIssue};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

pub(super) fn tools() -> [Tool; 2] {
    let status = json!({"type": "string", "enum": ["backlog", "todo", "in_progress", "done"]});
    [
        Tool::new("create_issue")
            .with_description("Предложить новую задачу без дат. По умолчанию статус backlog.")
            .with_schema(json!({
                "type": "object", "additionalProperties": false,
                "properties": {
                    "title": {"type": "string", "minLength": 1, "maxLength": 250},
                    "status": status
                },
                "required": ["title", "status"]
            })),
        Tool::new("move_issue")
            .with_description("Предложить смену статуса задачи. Скопируй точный key из issues.")
            .with_schema(json!({
                "type": "object", "additionalProperties": false,
                "properties": {"key": {"type": "string"}, "status": status},
                "required": ["key", "status"]
            })),
    ]
}

#[derive(Deserialize)]
#[serde(
    tag = "name",
    content = "arguments",
    rename_all = "snake_case",
    deny_unknown_fields
)]
enum Command {
    CreateIssue { title: String, status: IssueStatus },
    MoveIssue { key: String, status: IssueStatus },
}

/// A checked change bound to the space and issue snapshot used for the answer.
#[derive(Clone, Debug)]
pub struct Proposal {
    space_name: String,
    change: Change,
}

#[derive(Clone, Debug)]
enum Change {
    Create { space_id: Uuid, input: CreateIssue },
    Move { issue: Issue, status: IssueStatus },
}

impl Proposal {
    pub(super) fn validate(space: &Space, issues: &[Issue], call: &ToolCall) -> Result<Self> {
        ensure!(
            call.fn_arguments.is_object(),
            "Ожидались параметры изменения задачи."
        );
        let command = serde_json::from_value(json!({
            "name": call.fn_name, "arguments": call.fn_arguments,
        }))
        .map_err(|_| anyhow!("Модель предложила неизвестное действие или неверные параметры."))?;
        let change = match command {
            Command::CreateIssue { title, status } => {
                let title = title.trim();
                ensure!(
                    (1..=250).contains(&title.chars().count()) && !title.contains(char::is_control),
                    "Заголовок задачи должен содержать от 1 до 250 символов без управляющих знаков."
                );
                Change::Create {
                    space_id: space.id,
                    input: CreateIssue {
                        title: title.into(),
                        status,
                        start_date: None,
                        due_date: None,
                        assignee_id: None,
                    },
                }
            }
            Command::MoveIssue { key, status } => {
                let mut matches = issues.iter().filter(|i| i.key == key);
                let issue = matches
                    .next()
                    .context("Задачи с таким ключом нет в переданном списке.")?;
                ensure!(matches.next().is_none(), "Ключ задачи неоднозначен.");
                ensure!(issue.status != status, "У задачи уже этот статус.");
                Change::Move {
                    issue: issue.clone(),
                    status,
                }
            }
        };
        Ok(Self {
            space_name: space.name.clone(),
            change,
        })
    }

    /// Local confirmation text, independent of the assistant's wording.
    pub fn summary(&self) -> String {
        let space = &self.space_name;
        match &self.change {
            Change::Create { input, .. } => format!(
                "{space} · Создать задачу «{}» в колонке «{}» без дат",
                input.title,
                label(input.status)
            ),
            Change::Move { issue, status } => format!(
                "{space} · {} «{}» · {} → {}",
                issue.key,
                issue.title,
                label(issue.status),
                label(*status)
            ),
        }
    }

    /// Submit the confirmed change using the session that requested it.
    pub async fn apply(&self, client: &Client) -> Result<Issue> {
        match &self.change {
            Change::Create { space_id, input } => client.create_issue(*space_id, input).await,
            Change::Move { issue, status } => {
                let input = UpdateIssue {
                    title: issue.title.clone(),
                    status: *status,
                    start_date: issue.start_date.clone(),
                    due_date: issue.due_date.clone(),
                    assignee_id: nerveboard_core::IssueAssignment::Keep,
                    version: issue.version,
                };
                client.update_issue(issue.id, &input).await
            }
        }
    }
}

fn label(status: IssueStatus) -> &'static str {
    match status {
        IssueStatus::Backlog => "Бэклог",
        IssueStatus::Todo => "К выполнению",
        IssueStatus::InProgress => "В работе",
        IssueStatus::Done => "Готово",
    }
}
