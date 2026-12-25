use anyhow::{Context, Result, ensure};
use nerveboard_nervbot::NervBot;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, io::Write};
use uuid::Uuid;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub url: String,
    pub model: String,
    pub enabled: bool,
    key_id: Uuid,
}

use crate::profile::Profile;

#[cfg(all(target_os = "macos", feature = "isolated-test-identity"))]
pub(crate) mod vault;

trait Vault {
    fn get(&mut self, cfg: &Config) -> Result<String>;
    fn put(&mut self, cfg: &Config, key: &str) -> Result<()>;
    fn delete(&mut self, cfg: &Config) -> Result<()>;
    fn validate(&mut self, _: Option<&Config>, _: Option<&Config>, _: Option<&str>) -> Result<()> {
        Ok(())
    }
}

pub fn environment() -> bool {
    ["NERVBOT_BASE_URL", "NERVBOT_MODEL", "NERVBOT_API_KEY"]
        .iter()
        .any(|k| std::env::var_os(k).is_some_and(|v| !crate::identity::ISOLATED || !v.is_empty()))
}

impl Profile {
    fn account(&self, cfg: &Config) -> String {
        self.key_account(&cfg.url, cfg.key_id)
    }

    fn key_account(&self, url: &str, id: Uuid) -> String {
        format!("{:x}", Sha256::digest(format!("{}\n{url}\n{id}", self.0)))
    }

    pub fn read(&self) -> Result<Option<Config>> {
        #[cfg(all(target_os = "macos", feature = "isolated-test-identity"))]
        if std::env::var_os("NERVEBOARD_TEST_KEYCHAIN").is_some() {
            vault::check_profile(self)?;
        }
        match fs::read(self.settings_path("nervbot-v1")?) {
            Ok(bytes) => Ok(Some(
                serde_json::from_slice(&bytes).context("Повреждены настройки NervBot.")?,
            )),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn load(&self) -> Result<Option<NervBot>> {
        if !crate::identity::bot_enabled() {
            return Ok(None);
        }
        if environment() {
            crate::identity::bot_url(&std::env::var("NERVBOT_BASE_URL").unwrap_or_default())?;
            crate::identity::synthetic_key(&std::env::var("NERVBOT_API_KEY").unwrap_or_default())?;
            return NervBot::from_env().map(Some);
        }
        let Some(cfg) = self.read()?.filter(|c| c.enabled) else {
            return Ok(None);
        };
        let key = self.key(Some(&cfg), &cfg.url, String::new())?;
        NervBot::new(&cfg.url, &cfg.model, &key).map(Some)
    }

    pub fn key(&self, saved: Option<&Config>, url: &str, input: String) -> Result<String> {
        crate::identity::bot_url(url)?;
        if !input.trim().is_empty() {
            #[cfg(all(target_os = "macos", feature = "isolated-test-identity"))]
            if std::env::var_os("NERVEBOARD_TEST_KEYCHAIN").is_some() {
                vault::open(self)?;
                vault::synthetic(input.trim())?;
            }
            crate::identity::synthetic_key(input.trim())?;
            return Ok(input.trim().to_owned());
        }
        let cfg = saved
            .filter(|cfg| cfg.url == url)
            .context("Введите API-ключ для этого адреса.")?;
        let mut vault = vault::open(self)?;
        if crate::identity::ISOLATED {
            ensure!(
                self.read()?.as_ref() == Some(cfg),
                "Настройки изменились. Откройте окно заново."
            );
        }
        let key = vault.get(cfg)?;
        crate::identity::synthetic_key(&key)?;
        Ok(key)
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
        let mut vault = vault::open(self)?;
        let path = self.settings_path("nervbot-v1")?;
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
        vault.validate(previous, next.as_ref(), key)?;
        if let Some(cfg) = &next {
            let mut file = tempfile::NamedTempFile::new_in(dir)?;
            file.write_all(&serde_json::to_vec(cfg)?)?;
            file.as_file().sync_all()?;
            persist(&mut vault, cfg, key, || {
                file.persist(path).map(|_| ()).map_err(Into::into)
            })?;
        }
        if let Some(old) = previous
            && next.as_ref().is_none_or(|c| c.key_id != old.key_id)
        {
            vault.delete(old)?;
        }
        if next.is_none() {
            fs::remove_file(self.settings_path("nervbot-v1")?)?;
        }
        Ok(())
    }
}

fn persist(
    vault: &mut impl Vault,
    cfg: &Config,
    key: Option<&str>,
    save: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if let Some(key) = key {
        vault.put(cfg, key)?;
    }
    if let Err(error) = save() {
        if key.is_some() {
            vault
                .delete(cfg)
                .context("Не удалось откатить запись ключа.")?;
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(all(target_os = "macos", not(feature = "isolated-test-identity")))]
mod vault {
    use super::*;
    use security_framework::passwords::*;
    pub(super) fn open(profile: &Profile) -> Result<impl Vault + '_> {
        crate::identity::keychain_service()?;
        Ok(profile)
    }
    impl Vault for &Profile {
        fn get(&mut self, cfg: &Config) -> Result<String> {
            let bytes =
                get_generic_password(crate::identity::keychain_service()?, &self.account(cfg))
                    .context("Не удалось прочитать ключ из Keychain.")?;
            String::from_utf8(bytes).context("Неверный формат ключа.")
        }
        fn put(&mut self, cfg: &Config, key: &str) -> Result<()> {
            crate::identity::synthetic_key(key)?;
            set_generic_password(
                crate::identity::keychain_service()?,
                &self.account(cfg),
                key.as_bytes(),
            )
            .context("Не удалось сохранить ключ в Keychain.")
        }
        fn delete(&mut self, cfg: &Config) -> Result<()> {
            match delete_generic_password(crate::identity::keychain_service()?, &self.account(cfg))
            {
                Err(e) if e.code() == -25300 => Ok(()),
                r => r.context("Не удалось удалить прежний ключ из Keychain."),
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod vault {
    use super::*;
    use anyhow::bail;
    pub(super) fn open(_: &Profile) -> Result<()> {
        bail!("Keychain отключён.")
    }
    impl Vault for () {
        fn get(&mut self, _: &Config) -> Result<String> {
            bail!("Keychain отключён.")
        }
        fn put(&mut self, _: &Config, _: &str) -> Result<()> {
            bail!("Keychain отключён.")
        }
        fn delete(&mut self, _: &Config) -> Result<()> {
            bail!("Keychain отключён.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rust_tests_refuse_all_vault_operations_before_the_os() {
        let profile = Profile::new("http://127.0.0.1:49152", Uuid::now_v7());
        assert!(vault::open(&profile).is_err());
    }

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
