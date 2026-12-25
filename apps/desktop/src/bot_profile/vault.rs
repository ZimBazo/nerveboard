//! One direct, pinned macOS test run. The runner keeps the anonymous receipt file
//! open across client exits. Neither the settings JSON nor an account grants access.
use super::*;
use crate::identity::{self, env};
use anyhow::bail;
use std::{
    fs::File,
    io::{Read, Seek},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

mod macos;
#[cfg(test)]
mod tests;

struct Run {
    dir: PathBuf,
    profile: Profile,
    url: String,
    binding: String,
}

impl Run {
    fn checked(
        root: &Path,
        binary: &Path,
        data: &Path,
        server: &str,
        user: Uuid,
        url: &str,
    ) -> Result<Self> {
        identity::validate_profile(data, root)?;
        let dir = data.parent().context("Missing test run.")?;
        let id = dir
            .file_name()
            .and_then(|s| s.to_str())
            .context("Missing run ID.")?;
        ensure!(
            uuid4(id)
                && dir.parent() == Some(&root.join("native-runs"))
                && data == dir.join("client-nervbot")
                && data.is_dir()
                && data.canonicalize()? == data
                && binary == dir.join("artifact/nerveboard-desktop")
                && binary.canonicalize()? == binary
                && binary.is_file()
                && user.get_version_num() == 7,
            "Wrong NervBot run, pin or profile."
        );
        identity::local_url(server)?;
        identity::local_url(url)?;
        let port = url::Url::parse(url)?.port().context("Missing mock port.")?;
        ensure!(
            url == format!("http://127.0.0.1:{port}/v1")
                && url::Url::parse(server)?.port() != Some(port),
            "Expected the dedicated loopback mock."
        );
        let profile = Profile::new(server, user);
        let binding = format!(
            "{:x}",
            Sha256::digest(format!(
                "{}\n{}\n{}\n{url}",
                identity::KEYCHAIN_SERVICE,
                data.display(),
                profile.0
            ))
        );
        Ok(Self {
            dir: dir.to_owned(),
            profile,
            url: url.to_owned(),
            binding,
        })
    }

    fn current() -> Result<Self> {
        identity::keychain_service()?; // including cfg(test) refusal, before touching any device state
        Self::checked(
            &identity::target(),
            &std::env::current_exe()?,
            &identity::data_dir()?,
            &std::env::var("NERVEBOARD_SERVER_URL")?,
            std::env::var("NERVEBOARD_TEST_USER_ID")?.parse()?,
            &std::env::var("NERVEBOARD_TEST_MOCK_URL")?,
        )
    }

    fn check_profile(&self, profile: &Profile) -> Result<()> {
        ensure!(profile.0 == self.profile.0, "Wrong NervBot user or server.");
        let dir = self.dir.join("client-nervbot/nervbot-v1");
        if !dir.try_exists()? {
            ensure!(!dir.is_symlink(), "Redirected settings.");
            return Ok(());
        }
        ensure!(dir.canonicalize()? == dir, "Redirected settings.");
        let path = dir.join(format!("{}.json", profile.0));
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            ensure!(
                (entry.path() == path || entry.path() == path.with_extension("lock"))
                    && entry.file_type()?.is_file()
                    && entry.metadata()?.nlink() == 1,
                "Unexpected test profile entry."
            );
        }
        Ok(())
    }

    fn attach(self, init: bool) -> Result<Session<macos::Backend>> {
        let fd: i32 = std::env::var("NERVEBOARD_TEST_RECEIPTS_FD")?.parse()?;
        self.connect(fd, init, macos::Backend)
    }

    fn connect<B: Backend>(self, fd: i32, init: bool, backend: B) -> Result<Session<B>> {
        ensure!(fd >= 3, "Missing receipt descriptor.");
        let receipts = File::options()
            .read(true)
            .write(true)
            .open(format!("/dev/fd/{fd}"))?;
        let meta = receipts.metadata()?;
        ensure!(
            meta.is_file() && meta.nlink() == 0 && meta.mode() & 0o077 == 0,
            "Expected private anonymous receipts."
        );
        let path = self.dir.join("nervbot.lock");
        ensure!(!path.is_symlink(), "Redirected run lock.");
        let lock = File::options()
            .read(true)
            .write(true)
            .create_new(init)
            .open(path)?;
        ensure!(lock.metadata()?.nlink() == 1, "Shared run lock.");
        lock.try_lock()?;
        Session::attach(self, receipts, lock, backend, init)
    }
}

fn uuid4(s: &str) -> bool {
    Uuid::parse_str(s).is_ok_and(|id| {
        id.get_version_num() == 4
            && id.get_variant() == uuid::Variant::RFC4122
            && id.simple().to_string() == s
    })
}

pub(super) fn synthetic(key: &str) -> Result<()> {
    ensure!(
        key.strip_prefix("nervboard-test-").is_some_and(uuid4),
        "Expected a one-use mock credential."
    );
    Ok(())
}

pub(super) fn check_profile(profile: &Profile) -> Result<()> {
    Run::current()?.check_profile(profile)
}

pub(super) fn open(profile: &Profile) -> Result<impl Vault> {
    let run = Run::current()?;
    run.check_profile(profile)?;
    let session = run.attach(false)?;
    ensure!(
        !session.pending,
        "Unconfirmed Keychain operation. Stop this run."
    );
    Ok(session)
}

pub(crate) fn startup() -> Result<bool> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or_default();
    if !cmd.starts_with("--nervbot-vault-") && env("NERVEBOARD_TEST_KEYCHAIN").is_none() {
        return Ok(false);
    }
    let run = Run::current()?;
    let init = cmd == "--nervbot-vault-init";
    if init {
        ensure!(
            args.len() == 1
                && fs::read_dir(run.dir.join("client-nervbot"))?
                    .next()
                    .is_none(),
            "Expected fresh client."
        );
        macos::preflight()?;
    }
    let mut session = run.attach(init)?;
    match (cmd, args.len()) {
        ("--nervbot-vault-init", 1) => (),
        ("--nervbot-vault-present", 2) => println!("{}", session.present(&args[1])?),
        ("--nervbot-vault-finish", 1) => session.finish()?,
        ("", 0) if !session.pending && env("GPUI_KIT_DRIVER").as_deref() == Some("stdin") => {
            session.run.check_profile(&session.run.profile)?;
            return Ok(false);
        }
        _ => bail!("Invalid test vault invocation."),
    }
    Ok(true)
}

// Only SecItemAdd can issue a receipt. An intent alone never permits even a lookup.
#[derive(Serialize, Deserialize)]
enum Record {
    Start(String),
    Intent(Uuid),
    Added(Vec<u8>),
    Finished,
}

struct Item {
    account: String,
    owner: String,
    reference: Vec<u8>,
}

trait Backend {
    fn add(&mut self, account: &str, owner: &str, key: &str) -> Result<Vec<u8>>;
    fn present(&mut self, item: &Item) -> Result<bool>;
    fn read(&mut self, item: &Item) -> Result<String>;
    fn remove(&mut self, item: &Item) -> Result<()>;
}

struct Session<B> {
    run: Run,
    receipts: File,
    _lock: File,
    backend: B,
    items: Vec<Item>,
    pending: bool,
}

fn append(file: &mut File, record: Record) -> Result<()> {
    let mut bytes = serde_json::to_vec(&record)?;
    bytes.push(b'\n');
    file.write_all(&bytes)?;
    file.sync_all()?;
    Ok(())
}

impl<B: Backend> Session<B> {
    fn attach(run: Run, mut receipts: File, lock: File, backend: B, init: bool) -> Result<Self> {
        receipts.rewind()?;
        if init {
            ensure!(receipts.metadata()?.len() == 0, "Used receipt file.");
            append(&mut receipts, Record::Start(run.binding.clone()))?;
            receipts.rewind()?;
        }
        let mut bytes = Vec::new();
        Read::by_ref(&mut receipts)
            .take(16385)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() <= 16384 && bytes.ends_with(b"\n"),
            "Invalid receipt file."
        );
        let mut records = serde_json::Deserializer::from_slice(&bytes).into_iter::<Record>();
        ensure!(
            matches!(records.next(), Some(Ok(Record::Start(id))) if id == run.binding),
            "Wrong vault run."
        );
        let mut items: Vec<Item> = vec![];
        let mut pending = None;
        for record in records {
            match record? {
                Record::Intent(id)
                    if pending.is_none() && items.len() < 2 && id.get_version_num() == 7 =>
                {
                    let account = run.profile.key_account(&run.url, id);
                    ensure!(
                        !items.iter().any(|i| i.account == account),
                        "Reused account."
                    );
                    pending = Some(account);
                }
                Record::Added(reference) if !reference.is_empty() && reference.len() <= 1024 => {
                    let account = pending.take().context("Unmatched receipt.")?;
                    items.push(Item {
                        account,
                        owner: run.binding.clone(),
                        reference,
                    });
                }
                _ => bail!("Closed or invalid receipt file."),
            }
        }
        Ok(Self {
            run,
            receipts,
            _lock: lock,
            backend,
            items,
            pending: pending.is_some(),
        })
    }

    fn index(&self, account: &str) -> Result<usize> {
        self.items
            .iter()
            .position(|i| i.account == account)
            .context("No receipt for this account.")
    }

    fn present(&mut self, account: &str) -> Result<bool> {
        let i = self.index(account)?;
        self.backend.present(&self.items[i])
    }

    fn check(&self, cfg: &Config) -> Result<()> {
        ensure!(
            cfg.url == self.run.url
                && cfg.model == "test-model"
                && cfg.key_id.get_version_num() == 7,
            "Wrong mock configuration."
        );
        Ok(())
    }

    fn current(&mut self, cfg: &Config) -> Result<usize> {
        self.check(cfg)?;
        let account = self.run.profile.account(cfg);
        let i = self.index(&account)?;
        ensure!(
            !self.pending && self.backend.present(&self.items[i])?,
            "Stale vault configuration."
        );
        // A failed settings commit can leave a receipt for a rolled-back replacement.
        for later in &self.items[i + 1..] {
            ensure!(!self.backend.present(later)?, "Superseded credential.");
        }
        Ok(i)
    }

    fn finish(&mut self) -> Result<()> {
        for item in &self.items {
            if self.backend.present(item)? {
                self.backend.remove(item)?;
                ensure!(!self.backend.present(item)?, "Cleanup failed.");
            }
        }
        append(&mut self.receipts, Record::Finished)?;
        ensure!(
            !self.pending,
            "Unconfirmed add; no access without a receipt."
        );
        Ok(())
    }
}

impl<B: Backend> Vault for Session<B> {
    fn validate(
        &mut self,
        old: Option<&Config>,
        new: Option<&Config>,
        key: Option<&str>,
    ) -> Result<()> {
        if let Some(cfg) = old {
            self.current(cfg)?;
        } else {
            ensure!(
                self.items.is_empty() && key.is_some(),
                "Missing previous configuration."
            );
        }
        if let Some(cfg) = new {
            self.check(cfg)?;
            ensure!(
                if key.is_some() {
                    cfg.enabled
                } else {
                    !cfg.enabled && old.is_some_and(|prev| prev.key_id == cfg.key_id)
                },
                "Unexpected rotation."
            );
        } else {
            ensure!(key.is_none(), "Unexpected credential.");
        }
        Ok(())
    }

    fn get(&mut self, cfg: &Config) -> Result<String> {
        let i = self.current(cfg)?;
        let key = self.backend.read(&self.items[i])?;
        synthetic(&key)?;
        Ok(key)
    }

    fn put(&mut self, cfg: &Config, key: &str) -> Result<()> {
        self.check(cfg)?;
        synthetic(key)?;
        let account = self.run.profile.account(cfg);
        ensure!(
            !self.pending
                && self.items.len() < 2
                && self.items.iter().all(|i| i.account != account),
            "Unexpected add."
        );
        self.pending = true;
        append(&mut self.receipts, Record::Intent(cfg.key_id))?;
        let owner = self.run.binding.clone();
        let reference = self.backend.add(&account, &owner, key)?;
        let item = Item {
            account,
            owner,
            reference,
        };
        if let Err(error) = append(&mut self.receipts, Record::Added(item.reference.clone())) {
            self.backend
                .remove(&item)
                .context("Receipt and rollback failed.")?;
            return Err(error);
        }
        self.items.push(item);
        self.pending = false;
        Ok(())
    }

    fn delete(&mut self, cfg: &Config) -> Result<()> {
        self.check(cfg)?;
        let i = self.index(&self.run.profile.account(cfg))?;
        self.backend.remove(&self.items[i])
    }
}
