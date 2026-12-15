use std::fmt::Debug;

use nerveboard_core::{
    ApiError, ChangeRole, ClientMessage, IssueAssignment, IssueStatus, LoginRequest, Page,
    RegisterRequest, Role, ServerMessage, Session, Snapshot, UpdateIssue, User,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use uuid::Uuid;

fn assert_wire<T: Serialize + DeserializeOwned + Debug + PartialEq>(value: T, wire: Value) {
    assert_eq!(serde_json::to_value(&value).unwrap(), wire);
    assert_eq!(serde_json::from_value::<T>(wire).unwrap(), value);
}

#[test]
fn role_names_and_permissions_agree_across_interfaces() {
    for (role, name, write, manage) in [
        (Role::Owner, "owner", true, true),
        (Role::Admin, "admin", true, true),
        (Role::Member, "member", true, false),
        (Role::Viewer, "viewer", false, false),
    ] {
        assert_eq!(role.can_write(), write);
        assert_eq!(role.can_manage(), manage);
        assert_eq!(role.as_str(), name);
        assert_eq!(name.parse::<Role>().unwrap(), role);
        assert_wire(role, json!(name));
        assert_wire(ChangeRole { role }, json!({"role": name}));
    }
    assert!("Admin".parse::<Role>().is_err());
}

#[test]
fn member_management_excludes_peers_and_owners() {
    use Role::*;

    for (actor, expected) in [
        (Owner, vec![Admin, Member, Viewer]),
        (Admin, vec![Member, Viewer]),
        (Member, vec![]),
        (Viewer, vec![]),
    ] {
        let allowed: Vec<_> = [Owner, Admin, Member, Viewer]
            .into_iter()
            .filter(|&role| actor.can_manage_role(role))
            .collect();
        assert_eq!(allowed, expected);
    }
}

#[test]
fn credentials_are_sent_but_omitted_from_debug() {
    let user = User {
        id: Uuid::now_v7(),
        email: "name@example.org".into(),
        display_name: "Name".into(),
    };
    let register = RegisterRequest {
        email: user.email.clone(),
        display_name: user.display_name.clone(),
        password: "private-password".into(),
    };
    let login = LoginRequest {
        email: user.email.clone(),
        password: register.password.clone(),
    };
    let session = Session {
        token: "private-token".into(),
        user,
    };
    assert!(!format!("{register:?} {login:#?} {session:?}").contains("private-"));
    assert_eq!(json!(register)["password"], "private-password");
    assert_eq!(json!(login)["password"], "private-password");
    assert_eq!(json!(session)["token"], "private-token");
}

#[test]
fn push_and_applied_share_a_change_id_and_byte_array() {
    let change_id = Uuid::now_v7();
    let id = change_id.to_string();
    assert_wire(
        ClientMessage::Push {
            change_id,
            update: vec![0, 255],
        },
        json!({"type": "push", "change_id": id, "update": [0, 255]}),
    );
    assert_wire(
        ServerMessage::Applied {
            change_id,
            revision: 2,
            update: vec![0, 255],
        },
        json!({"type": "applied", "change_id": id, "revision": 2, "update": [0, 255]}),
    );
}

#[test]
fn socket_wraps_http_snapshots_and_errors() {
    let page = Page {
        id: Uuid::now_v7(),
        space_id: Uuid::now_v7(),
        title: "Notes".into(),
        revision: 0,
        archived: false,
    };
    let wire = json!({"type": "snapshot", "snapshot": {"page": page, "update": []}});
    assert_wire(
        ServerMessage::Snapshot {
            snapshot: Snapshot {
                page,
                update: vec![],
            },
        },
        wire,
    );
    assert_wire(
        ServerMessage::Error {
            error: ApiError {
                code: "forbidden".into(),
                message: "Read only".into(),
            },
        },
        json!({"type": "error", "error": {"code": "forbidden", "message": "Read only"}}),
    );
}

#[test]
fn issue_edits_require_a_version_and_allow_open_ended_dates() {
    let mut wire = json!({
        "title": "Release",
        "status": "in_progress",
        "start_date": "2026-12-15",
        "due_date": null,
    });
    assert!(serde_json::from_value::<UpdateIssue>(wire.clone()).is_err());
    wire["version"] = json!(7);
    let edit = UpdateIssue {
        title: "Release".into(),
        status: IssueStatus::InProgress,
        start_date: Some("2026-12-15".into()),
        due_date: None,
        assignee_id: IssueAssignment::Keep,
        version: 7,
    };
    assert_wire(edit.clone(), wire.clone());
    let id = Uuid::from_u128(9);
    for assignee in [None, Some(id)] {
        wire["assignee_id"] = json!(assignee);
        assert_wire(
            UpdateIssue {
                assignee_id: IssueAssignment::Set(assignee),
                ..edit.clone()
            },
            wire.clone(),
        );
    }
}
