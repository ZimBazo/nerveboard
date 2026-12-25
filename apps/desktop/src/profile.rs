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
        Ok(crate::identity::data_dir()?
            .join(section)
            .join(format!("{}.json", self.0)))
    }

    /// A new format namespace; never open or migrate the legacy default queue.
    pub fn note_outbox_path(&self) -> Result<PathBuf> {
        Ok(self.note_outbox_under(&crate::identity::data_dir()?))
    }

    pub(crate) fn note_outbox_under(&self, root: &std::path::Path) -> PathBuf {
        root.join("notes-v1").join(&self.0).join("outbox.sqlite3")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_namespace_is_relative_scoped_and_not_the_legacy_queue() {
        let user = Uuid::now_v7();
        let first = Profile::new("https://one.example", user);
        let root = std::path::Path::new("synthetic-profile");
        let path = first.note_outbox_under(root);
        assert!(path.starts_with(root.join("notes-v1")));
        assert_ne!(path, root.join("outbox.sqlite3"));
        assert_ne!(
            path,
            Profile::new("https://two.example", user).note_outbox_under(root)
        );
        assert_ne!(
            path,
            Profile::new("https://one.example", Uuid::now_v7()).note_outbox_under(root)
        );
    }
}
