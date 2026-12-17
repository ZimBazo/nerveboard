use anyhow::{Context, Result, ensure};
use nerveboard_nervbot::NervBot;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::PathBuf};
use uuid::Uuid;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub url: String,
    pub model: String,
    pub enabled: bool,
    key_id: Uuid,
}

#[derive(Clone)]
pub struct Profile(String);

pub fn environment() -> bool {
    ["NERVBOT_BASE_URL", "NERVBOT_MODEL", "NERVBOT_API_KEY"]
        .iter()
        .any(|k| std::env::var_os(k).is_some())
}

impl Profile {
    pub fn new(server: &str, user: Uuid) -> Self {
        Self(format!("{:x}", Sha256::digest(format!("{server}\n{user}"))))
    }

    fn path(&self) -> Result<PathBuf> {
        Ok(nerveboard_outbox::data_dir()?
            .join("nervbot-v1")
            .join(format!("{}.json", self.0)))
    }

    fn account(&self, cfg: &Config) -> String {
        format!(
            "{:x}",
            Sha256::digest(format!("{}\n{}\n{}", self.0, cfg.url, cfg.key_id))
        )
    }

    pub fn read(&self) -> Result<Option<Config>> {
        match fs::read(self.path()?) {
            Ok(bytes) => Ok(Some(
                serde_json::from_slice(&bytes).context("Повреждены настройки NervBot.")?,
            )),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn load(&self) -> Result<Option<NervBot>> {
        if environment() {
            return NervBot::from_env().map(Some);
        }
        let Some(cfg) = self.read()?.filter(|c| c.enabled) else {
            return Ok(None);
        };
        let key = vault::get(&self.account(&cfg))?;
        NervBot::new(&cfg.url, &cfg.model, &key).map(Some)
    }

    pub fn key(&self, saved: Option<&Config>, url: &str, input: String) -> Result<String> {
        if !input.trim().is_empty() {
            return Ok(input.trim().to_owned());
        }
        let cfg = saved
            .filter(|cfg| cfg.url == url)
            .context("Введите API-ключ для этого адреса.")?;
        vault::get(&self.account(cfg))
    }

    pub fn save(
        &self,
        previous: Option<&Config>,
        url: String,
        model: String,
        input: String,
    ) -> Result<()> {
        let key = self.key(previous, &url, input)?;
        NervBot::new(&url, &model, &key)?;
        self.update(
            previous,
            Some(Config {
                url,
                model,
                enabled: true,
                key_id: Uuid::now_v7(),
            }),
            Some(&key),
        )
    }

    pub fn update(
        &self,
        previous: Option<&Config>,
        next: Option<Config>,
        key: Option<&str>,
    ) -> Result<()> {
        let path = self.path()?;
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        ensure!(
            self.read()?.as_ref() == previous,
            "Настройки изменились. Откройте окно заново."
        );
        if let Some(cfg) = &next {
            let mut file = tempfile::NamedTempFile::new_in(dir)?;
            file.write_all(&serde_json::to_vec(cfg)?)?;
            file.as_file().sync_all()?;
            let account = self.account(cfg);
            if let Some(key) = key {
                vault::put(&account, key)?;
            }
            if let Err(e) = file.persist(path) {
                if key.is_some() {
                    let _ = vault::delete(&account);
                }
                return Err(e.into());
            }
        }
        if let Some(old) = previous
            && next.as_ref().is_none_or(|c| c.key_id != old.key_id)
        {
            vault::delete(&self.account(old))?;
        }
        if next.is_none() {
            fs::remove_file(self.path()?)?;
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod vault {
    use anyhow::{Context, Result};
    use security_framework::passwords::*;
    const SERVICE: &str = "Nervboard.NervBot.v1";
    pub fn get(account: &str) -> Result<String> {
        let bytes = get_generic_password(SERVICE, account)
            .context("Не удалось прочитать ключ из Keychain.")?;
        String::from_utf8(bytes).context("Неверный формат ключа.")
    }
    pub fn put(account: &str, key: &str) -> Result<()> {
        set_generic_password(SERVICE, account, key.as_bytes())
            .context("Не удалось сохранить ключ в Keychain.")
    }
    pub fn delete(account: &str) -> Result<()> {
        match delete_generic_password(SERVICE, account) {
            Err(e) if e.code() == -25300 => Ok(()),
            r => r.context("Не удалось удалить прежний ключ из Keychain."),
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod vault {
    use anyhow::{Result, bail};
    pub fn get(_: &str) -> Result<String> {
        bail!("Keychain доступен только на macOS.")
    }
    pub fn put(_: &str, _: &str) -> Result<()> {
        bail!("Keychain доступен только на macOS.")
    }
    pub fn delete(_: &str) -> Result<()> {
        bail!("Keychain доступен только на macOS.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn key_binding_includes_account_server_and_provider() {
        let user = Uuid::now_v7();
        let p = Profile::new("https://board.example/team", user);
        let mut cfg = Config {
            url: "https://ai.example/v1".into(),
            model: "test".into(),
            key_id: Uuid::now_v7(),
            enabled: true,
        };
        let account = p.account(&cfg);
        assert_ne!(
            account,
            Profile::new("https://board.example/team", Uuid::now_v7()).account(&cfg)
        );
        assert_ne!(
            account,
            Profile::new("https://board.example/other", user).account(&cfg)
        );
        assert!(
            p.key(Some(&cfg), "https://ai.example/other", String::new())
                .is_err()
        );
        cfg.url.push_str("/other");
        assert_ne!(account, p.account(&cfg));
    }
}
