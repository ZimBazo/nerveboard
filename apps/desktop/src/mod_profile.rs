use crate::profile::Profile;
use anyhow::{Context, Result, ensure};
use nerveboard_mods::{Discovery, InstalledMod, discover};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    pub root: Option<PathBuf>,
    grants: BTreeMap<String, String>,
}

pub struct Catalog {
    pub prefs: Preferences,
    pub scan: Discovery,
}

pub fn override_dir() -> Option<PathBuf> {
    std::env::var_os("NERVEBOARD_MODS_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

impl Preferences {
    pub fn permits(&self, item: &InstalledMod) -> bool {
        self.grants.get(&item.folder) == Some(&item.fingerprint)
    }
}

impl Profile {
    fn mods_path(&self) -> Result<PathBuf> {
        // A launch override must never replace the folder selected in the UI.
        self.settings_path(if override_dir().is_some() {
            "mods-env-v1"
        } else {
            "mods-v1"
        })
    }

    pub fn preferences(&self) -> Result<Preferences> {
        let mut prefs: Preferences = match fs::read(self.mods_path()?) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).context("Не удалось прочитать настройки модов.")?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Preferences::default(),
            Err(e) => return Err(e.into()),
        };
        if let Some(root) = override_dir() {
            let root = std::path::absolute(root)?;
            if prefs.root.as_ref() != Some(&root) {
                prefs = Preferences {
                    root: Some(root),
                    ..Default::default()
                };
            }
        }
        Ok(prefs)
    }

    fn store_mods(&self, before: &Preferences, next: &Preferences) -> Result<()> {
        let path = self.mods_path()?;
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        ensure!(
            &self.preferences()? == before,
            "Настройки изменились. Обновите каталог."
        );
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&serde_json::to_vec(next)?)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    pub fn catalog(&self, folder: Option<&Path>) -> Result<Catalog> {
        let before = self.preferences()?;
        let mut prefs = before.clone();
        if let Some(path) = folder {
            ensure!(override_dir().is_none(), "Папка задана при запуске.");
            ensure!(path.is_absolute(), "Укажите полный путь к папке.");
            let root = path
                .canonicalize()
                .context("Папка недоступна. Выберите её заново.")?;
            if prefs.root.as_ref() != Some(&root) {
                prefs = Preferences {
                    root: Some(root),
                    ..Default::default()
                };
            }
        }
        let scan = match &prefs.root {
            Some(root) => discover(root)
                .context("Папка недоступна. Выберите её заново или обновите каталог.")?,
            None => Discovery::default(),
        };
        if folder.is_some() {
            self.store_mods(&before, &prefs)?;
        }
        Ok(Catalog { prefs, scan })
    }

    pub fn toggle(&self, before: &Preferences, item: &InstalledMod) -> Result<Preferences> {
        let mut next = before.clone();
        if before.permits(item) {
            next.grants.remove(&item.folder);
        } else {
            next.grants
                .insert(item.folder.clone(), item.fingerprint.clone());
        }
        self.store_mods(before, &next)?;
        Ok(next)
    }

    pub fn commands(&self) -> Result<Vec<InstalledMod>> {
        let Catalog { prefs, scan } = self.catalog(None)?;
        Ok(scan
            .items
            .into_iter()
            .filter(|m| prefs.permits(m))
            .collect())
    }
}
