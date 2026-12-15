//! Shared notes store issue links as `[[issue:UUID]]` with a hyphenated UUID.
//! Only the ID is stored. Preview data comes from the reader's issue list for
//! the current Space. Missing issues are skipped without fetching them by ID.

use std::collections::HashMap;

use nerveboard_core::Issue;
use uuid::{Uuid, fmt::Hyphenated};

const PREFIX: &str = "[[issue:";
const SUFFIX: &str = "]]";

/// Format a link for insertion into the shared note.
pub fn token(id: Uuid) -> String {
    format!("{PREFIX}{id}{SUFFIX}")
}

/// Return each visible issue once, in order of first mention.
pub fn referenced_issues<'a>(text: &str, visible: &'a [Issue]) -> Vec<&'a Issue> {
    if visible.is_empty() {
        return Vec::new();
    }
    let Some((_, rest)) = text.split_once(PREFIX) else {
        return Vec::new();
    };

    let mut remaining: HashMap<_, _> = visible.iter().map(|issue| (issue.id, issue)).collect();
    // Each new prefix starts a candidate even if the previous link was never closed.
    rest.split(PREFIX)
        .filter_map(|candidate| {
            let (id, tail) = candidate.split_at_checked(Hyphenated::LENGTH)?;
            tail.strip_prefix(SUFFIX)?;
            let id = Uuid::try_parse(id).ok()?;
            remaining.remove(&id)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nerveboard_core::IssueStatus;

    fn issue(n: u128) -> Issue {
        Issue {
            id: Uuid::from_u128(n),
            space_id: Uuid::nil(),
            key: format!("DEV-{n}"),
            title: "Проверить перевод".into(),
            status: IssueStatus::Todo,
            start_date: None,
            due_date: None,
            assignee: None,
            version: 1,
            archived: false,
        }
    }

    #[test]
    fn round_trip_in_first_mention_order() {
        let visible = [issue(1), issue(2)];
        let a = token(visible[0].id);
        let b = token(visible[1].id);
        assert_eq!(a, "[[issue:00000000-0000-0000-0000-000000000001]]");
        let text = format!("Задачи 📝{b}{a}と{b}");
        assert_eq!(
            referenced_issues(&text, &visible),
            [&visible[1], &visible[0]]
        );
    }

    #[test]
    fn skips_issues_outside_the_readers_space_query() {
        let visible = [issue(1)];
        let text = format!("{} {}", token(issue(2).id), token(visible[0].id));
        assert_eq!(referenced_issues(&text, &visible), [&visible[0]]);
        assert!(referenced_issues(&text, &[]).is_empty());
    }

    #[test]
    fn malformed_links_do_not_swallow_later_mentions() {
        let visible = [issue(1), issue(2)];
        let id = visible[0].id;
        let broken = "[[issue:未完".repeat(10_000);
        let unicode = "📝".repeat(10);
        let valid = token(visible[1].id);
        let text = format!(
            "{broken}[[issue:x{unicode}]] [[issue:{id}|title]] [[issue:{id}{valid}[[issue:{id}]"
        );
        assert_eq!(referenced_issues(&text, &visible), [&visible[1]]);
    }
}
