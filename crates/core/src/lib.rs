//! Shared domain types and JSON contracts for the Nervboard HTTP and WebSocket APIs.

mod auth;

use std::str::FromStr;

pub use auth::{LoginRequest, RegisterRequest, Session, User};
use serde::{Deserialize, Serialize, de::value::StrDeserializer};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Owner,
    Admin,
    Member,
    Viewer,
}

impl Role {
    pub const fn can_write(self) -> bool {
        matches!(self, Self::Owner | Self::Admin | Self::Member)
    }

    pub const fn can_manage(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }

    /// Check both the existing and requested roles when changing a membership.
    pub const fn can_manage_role(self, role: Self) -> bool {
        match role {
            Self::Owner => false,
            Self::Admin => matches!(self, Self::Owner),
            Self::Member | Self::Viewer => self.can_manage(),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::Member => "member",
            Self::Viewer => "viewer",
        }
    }
}

impl FromStr for Role {
    type Err = serde::de::value::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::deserialize(StrDeserializer::new(value))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Workspace {
    pub id: Uuid,
    pub name: String,
    pub role: Role,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Space {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub name: String,
    pub role: Role,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Member {
    pub user: User,
    pub role: Role,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CreateNamed {
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AddMember {
    pub email: String,
    pub role: Role,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChangeRole {
    pub role: Role,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Page {
    pub id: Uuid,
    pub space_id: Uuid,
    pub title: String,
    pub revision: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CreatePage {
    pub title: String,
}

/// Maximum size of one binary Yjs V1 page update before JSON encoding.
pub const MAX_UPDATE_BYTES: usize = 256 * 1024;
/// Maximum size of the complete binary Yjs V1 page snapshot after merging.
pub const MAX_SNAPSHOT_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Snapshot {
    pub page: Page,
    /// Full Yjs Update V1 state, or an empty vector for a new note.
    pub update: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, thiserror::Error)]
#[error("{code}: {message}")]
pub struct ApiError {
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    Push { change_id: Uuid, update: Vec<u8> },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    Snapshot {
        snapshot: Snapshot,
    },
    Applied {
        change_id: Uuid,
        revision: i64,
        update: Vec<u8>,
    },
    Error {
        error: ApiError,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum IssueStatus {
    Backlog,
    Todo,
    InProgress,
    Done,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Issue {
    pub id: Uuid,
    pub space_id: Uuid,
    pub key: String,
    pub title: String,
    pub status: IssueStatus,
    pub start_date: Option<String>,
    pub due_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignee: Option<IssueAssignee>,
    pub version: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArchiveIssue {
    pub version: i64,
}

impl Issue {
    pub fn assignee_id(&self) -> Option<Uuid> {
        self.assignee.as_ref().map(|assignee| assignee.id)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct IssueAssignee {
    pub id: Uuid,
    pub display_name: String,
}

pub const MAX_ISSUE_TITLE_CHARS: usize = 250;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CreateIssue {
    pub title: String,
    pub status: IssueStatus,
    pub start_date: Option<String>,
    pub due_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignee_id: Option<Uuid>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum IssueAssignment {
    Set(Option<Uuid>),
    #[default]
    Keep,
}

impl IssueAssignment {
    pub fn is_keep(&self) -> bool {
        matches!(self, Self::Keep)
    }
}

impl<'de> Deserialize<'de> for IssueAssignment {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Option::<Uuid>::deserialize(deserializer).map(Self::Set)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct UpdateIssue {
    pub title: String,
    pub status: IssueStatus,
    pub start_date: Option<String>,
    pub due_date: Option<String>,
    #[serde(default, skip_serializing_if = "IssueAssignment::is_keep")]
    pub assignee_id: IssueAssignment,
    /// Version read by the client before editing the issue.
    pub version: i64,
}
