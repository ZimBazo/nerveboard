use anyhow::Result;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use uuid::Uuid;

/// Local settings are scoped to the authenticated server and user, across teams.
#[derive(Clone)]
pub(crate) struct Profile(pub(crate) String);

impl Profile {
    pub fn new(server: &str, user: Uuid) -> Self {
        Self(format!("{:x}", Sha256::digest(format!("{server}\n{user}"))))
    }

    pub fn settings_path(&self, section: &str) -> Result<PathBuf> {
        Ok(nerveboard_outbox::data_dir()?
            .join(section)
            .join(format!("{}.json", self.0)))
    }
}
