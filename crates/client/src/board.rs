use anyhow::Result;
use nerveboard_whiteboard::Shape;
use reqwest::Method;
use uuid::Uuid;

use crate::Client;

impl Client {
    pub async fn board(&self, space_id: Uuid) -> Result<Vec<Shape>> {
        self.get(&format!("/spaces/{space_id}/board")).await
    }

    pub async fn add_shape(&self, space_id: Uuid, shape: &Shape) -> Result<Shape> {
        self.post(&format!("/spaces/{space_id}/board"), shape).await
    }

    pub async fn delete_shape(&self, space_id: Uuid, shape_id: Uuid) -> Result<()> {
        self.no_content(
            Method::DELETE,
            &format!("/spaces/{space_id}/board/{shape_id}"),
        )
        .await
    }
}
