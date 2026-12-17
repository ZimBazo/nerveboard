//! Local, read-only report commands. Load and run on a blocking worker.

mod install;
#[cfg(test)]
mod tests;

use anyhow::{Result, bail, ensure};
use nerveboard_core::{Issue, IssueStatus};
use wasmtime::{Store, StoreLimits, StoreLimitsBuilder};

pub use install::{Discovery, discover, installed};

mod bindings {
    wasmtime::component::bindgen!({ world: "extension" });
}

use bindings::exports::nerveboard::mods::report::{Issue as ReportIssue, Status};

const MAX_ISSUES: usize = 10_000;
const MAX_INPUT_BYTES: usize = 1024 * 1024;
const MAX_REPORT_BYTES: usize = 64 * 1024;
const MEMORY_BYTES: usize = 16 * 1024 * 1024;
const FUEL: u64 = 5_000_000;

/// A snapshot of one enabled package. Clones share compiled code, never a store.
#[derive(Clone)]
pub struct InstalledMod {
    pub name: String,
    pub description: String,
    pub folder: String,
    pub permissions: Vec<String>,
    pub fingerprint: String,
    config: Vec<(String, String)>,
    component: bindings::ExtensionPre<StoreLimits>,
}

impl InstalledMod {
    /// Pass only issues the current user can read in the selected space.
    pub fn run(&self, issues: &[Issue]) -> Result<String> {
        let input = project(issues)?;
        // memory_size applies per memory. Permit just one across the entire store.
        let limits = StoreLimitsBuilder::new()
            .memories(1)
            .memory_size(MEMORY_BYTES)
            .instances(8)
            .tables(2)
            .table_elements(4096)
            .trap_on_grow_failure(true)
            .build();
        let mut store = Store::new(self.component.engine(), limits);
        store.limiter(|limits| limits);
        // Start functions and the canonical ABI allocator also spend this budget.
        store.set_fuel(FUEL)?;
        let extension = self.component.instantiate(&mut store)?;
        let result =
            extension
                .nerveboard_mods_report()
                .call_run(&mut store, &input, &self.config)?;
        let text = match &result {
            Ok(text) | Err(text) => text,
        };
        ensure!(
            text.len() <= MAX_REPORT_BYTES,
            "Mod response exceeds 64 KiB"
        );
        ensure!(!text.trim().is_empty(), "Empty mod response");
        ensure!(
            !text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')),
            "Unexpected control character in mod response"
        );
        match result {
            Ok(report) => Ok(report),
            Err(message) => bail!("{}: {message}", self.name),
        }
    }
}

fn project(issues: &[Issue]) -> Result<Vec<ReportIssue>> {
    ensure!(issues.len() <= MAX_ISSUES, "Too many issues for a mod");
    let mut bytes = 0;
    let mut input = Vec::with_capacity(issues.len());
    for issue in issues {
        ensure!(
            issue.space_id == issues[0].space_id,
            "Expected issues from one space"
        );
        bytes += issue.key.len()
            + issue.title.len()
            + issue.start_date.as_ref().map_or(0, String::len)
            + issue.due_date.as_ref().map_or(0, String::len);
        ensure!(bytes <= MAX_INPUT_BYTES, "Issue text exceeds 1 MiB");
        input.push(ReportIssue {
            key: issue.key.clone(),
            title: issue.title.clone(),
            status: match issue.status {
                IssueStatus::Backlog => Status::Backlog,
                IssueStatus::Todo => Status::Todo,
                IssueStatus::InProgress => Status::InProgress,
                IssueStatus::Done => Status::Done,
            },
            start_date: issue.start_date.clone(),
            due_date: issue.due_date.clone(),
        });
    }
    Ok(input)
}
