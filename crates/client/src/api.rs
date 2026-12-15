use anyhow::Result;
use nerveboard_core::{
    AddMember, ArchiveIssue, ChangeRole, CreateIssue, CreateNamed, CreatePage, Issue, LoginRequest,
    Member, Page, RegisterRequest, Role, Session, Snapshot, Space, UpdateIssue, User, Workspace,
};
use reqwest::Method;
use uuid::Uuid;

use crate::Client;

impl Client {
    pub async fn register(&self, req: &RegisterRequest) -> Result<Session> {
        self.post("/auth/register", req).await
    }

    pub async fn login(&self, req: &LoginRequest) -> Result<Session> {
        self.post("/auth/login", req).await
    }

    pub async fn logout(&self) -> Result<()> {
        self.no_content(Method::POST, "/auth/logout").await
    }

    pub async fn me(&self) -> Result<User> {
        self.get("/me").await
    }

    pub async fn workspaces(&self) -> Result<Vec<Workspace>> {
        self.get("/workspaces").await
    }

    pub async fn create_workspace(&self, name: &str) -> Result<Workspace> {
        self.post("/workspaces", &CreateNamed { name: name.into() })
            .await
    }

    pub async fn workspace_members(&self, workspace_id: Uuid) -> Result<Vec<Member>> {
        self.get(&format!("/workspaces/{workspace_id}/members"))
            .await
    }

    pub async fn add_workspace_member(
        &self,
        workspace_id: Uuid,
        req: &AddMember,
    ) -> Result<Member> {
        self.post(&format!("/workspaces/{workspace_id}/members"), req)
            .await
    }

    pub async fn change_workspace_role(
        &self,
        workspace_id: Uuid,
        user_id: Uuid,
        role: Role,
    ) -> Result<Member> {
        self.patch(
            &format!("/workspaces/{workspace_id}/members/{user_id}"),
            &ChangeRole { role },
        )
        .await
    }

    pub async fn remove_workspace_member(&self, workspace_id: Uuid, user_id: Uuid) -> Result<()> {
        self.no_content(
            Method::DELETE,
            &format!("/workspaces/{workspace_id}/members/{user_id}"),
        )
        .await
    }

    pub async fn spaces(&self, workspace_id: Uuid) -> Result<Vec<Space>> {
        self.get(&format!("/workspaces/{workspace_id}/spaces"))
            .await
    }

    pub async fn create_space(&self, workspace_id: Uuid, name: &str) -> Result<Space> {
        self.post(
            &format!("/workspaces/{workspace_id}/spaces"),
            &CreateNamed { name: name.into() },
        )
        .await
    }

    pub async fn space_members(&self, space_id: Uuid) -> Result<Vec<Member>> {
        self.get(&format!("/spaces/{space_id}/members")).await
    }

    pub async fn add_space_member(&self, space_id: Uuid, req: &AddMember) -> Result<Member> {
        self.post(&format!("/spaces/{space_id}/members"), req).await
    }

    pub async fn change_space_role(
        &self,
        space_id: Uuid,
        user_id: Uuid,
        role: Role,
    ) -> Result<Member> {
        self.patch(
            &format!("/spaces/{space_id}/members/{user_id}"),
            &ChangeRole { role },
        )
        .await
    }

    pub async fn remove_space_member(&self, space_id: Uuid, user_id: Uuid) -> Result<()> {
        self.no_content(
            Method::DELETE,
            &format!("/spaces/{space_id}/members/{user_id}"),
        )
        .await
    }

    /// Transfer ownership to another member and return the new owner.
    pub async fn transfer_space(&self, space_id: Uuid, user_id: Uuid) -> Result<Member> {
        let path = format!("/spaces/{space_id}/members/{user_id}/transfer");
        self.json(self.request(Method::POST, &path)?).await
    }

    pub async fn pages(&self, space_id: Uuid) -> Result<Vec<Page>> {
        self.get(&format!("/spaces/{space_id}/pages")).await
    }

    pub async fn all_pages(&self, space_id: Uuid) -> Result<Vec<Page>> {
        self.get(&format!("/spaces/{space_id}/pages?include_archived=true"))
            .await
    }

    pub async fn create_page(&self, space_id: Uuid, title: &str) -> Result<Page> {
        self.post(
            &format!("/spaces/{space_id}/pages"),
            &CreatePage {
                title: title.into(),
            },
        )
        .await
    }

    pub async fn page(&self, page_id: Uuid) -> Result<Snapshot> {
        self.get(&format!("/pages/{page_id}")).await
    }

    pub async fn rename_page(&self, page_id: Uuid, title: &str) -> Result<Page> {
        self.patch(
            &format!("/pages/{page_id}"),
            &CreatePage {
                title: title.into(),
            },
        )
        .await
    }

    pub async fn archive_page(&self, page_id: Uuid) -> Result<Page> {
        self.json(self.request(Method::POST, &format!("/pages/{page_id}/archive"))?)
            .await
    }

    pub async fn issues(&self, space_id: Uuid) -> Result<Vec<Issue>> {
        self.get(&format!("/spaces/{space_id}/issues")).await
    }

    pub async fn all_issues(&self, space_id: Uuid) -> Result<Vec<Issue>> {
        self.get(&format!("/spaces/{space_id}/issues?include_archived=true"))
            .await
    }

    pub async fn create_issue(&self, space_id: Uuid, req: &CreateIssue) -> Result<Issue> {
        self.post(&format!("/spaces/{space_id}/issues"), req).await
    }

    /// Retry with the same request ID to recover the task after a lost response.
    pub async fn create_issue_once(
        &self,
        space_id: Uuid,
        request_id: Uuid,
        req: &CreateIssue,
    ) -> Result<Issue> {
        let path = format!("/spaces/{space_id}/issue-requests/{request_id}");
        self.json(self.request(Method::PUT, &path)?.json(req)).await
    }

    pub async fn update_issue(&self, issue_id: Uuid, req: &UpdateIssue) -> Result<Issue> {
        self.patch(&format!("/issues/{issue_id}"), req).await
    }

    pub async fn issue(&self, issue_id: Uuid) -> Result<Issue> {
        self.get(&format!("/issues/{issue_id}")).await
    }

    pub async fn archive_issue(&self, issue_id: Uuid, version: i64) -> Result<Issue> {
        self.post(
            &format!("/issues/{issue_id}/archive"),
            &ArchiveIssue { version },
        )
        .await
    }
}
