use anyhow::Result;
use nerveboard_core::{
    AddMember, CreateIssue, CreateNamed, CreatePage, Issue, LoginRequest, Member, Page,
    RegisterRequest, Session, Snapshot, Space, UpdateIssue, User, Workspace,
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

    pub async fn pages(&self, space_id: Uuid) -> Result<Vec<Page>> {
        self.get(&format!("/spaces/{space_id}/pages")).await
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

    pub async fn issues(&self, space_id: Uuid) -> Result<Vec<Issue>> {
        self.get(&format!("/spaces/{space_id}/issues")).await
    }

    pub async fn create_issue(&self, space_id: Uuid, req: &CreateIssue) -> Result<Issue> {
        self.post(&format!("/spaces/{space_id}/issues"), req).await
    }

    pub async fn update_issue(&self, issue_id: Uuid, req: &UpdateIssue) -> Result<Issue> {
        let request = self.request(Method::PATCH, &format!("/issues/{issue_id}"))?;
        self.json(request.json(req)).await
    }

    pub async fn issue(&self, issue_id: Uuid) -> Result<Issue> {
        self.get(&format!("/issues/{issue_id}")).await
    }
}
