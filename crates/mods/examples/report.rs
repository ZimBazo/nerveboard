//! Run installed commands against sample issues without a desktop or server.

use anyhow::Result;
use nerveboard_core::{Issue, IssueStatus};
use uuid::Uuid;

fn main() -> Result<()> {
    let open = Issue {
        id: Uuid::now_v7(),
        space_id: Uuid::now_v7(),
        key: "DEL-42".into(),
        title: "Курьер на карте".into(),
        status: IssueStatus::InProgress,
        start_date: Some("2026-12-15".into()),
        due_date: None,
        assignee: None,
        version: 1,
        archived: false,
    };
    let completed = Issue {
        id: Uuid::now_v7(),
        key: "DEL-43".into(),
        title: "Выбрать цвет метки".into(),
        status: IssueStatus::Done,
        ..open.clone()
    };
    let issues = [open, completed];
    let commands = nerveboard_mods::installed()?;
    if commands.is_empty() {
        println!("Нет включённых модов. Проверьте NERVEBOARD_MODS_DIR и manifest.toml.");
    }
    for command in commands {
        println!("{}", command.run(&issues)?);
    }
    Ok(())
}
