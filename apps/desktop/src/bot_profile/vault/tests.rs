use super::*;
use std::{cell::RefCell, collections::HashMap, os::fd::AsRawFd, rc::Rc, sync::RwLock};

const SERVER: &str = "http://127.0.0.1:49152";
const MOCK: &str = "http://127.0.0.1:49153/v1";
const RUN: &str = "00000000000040008000000000000001";

// On macOS a lock can remain busy after its session drops during spawn.
// Keep other fixtures parallel, but never overlap their sessions with spawn.
static SPAWN: RwLock<()> = RwLock::new(());

fn key() -> String {
    format!(
        "nervboard-test-{}",
        uuid::Builder::from_random_bytes(*Uuid::now_v7().as_bytes())
            .into_uuid()
            .simple()
    )
}

fn config() -> Config {
    Config {
        url: MOCK.into(),
        model: "test-model".into(),
        enabled: true,
        key_id: Uuid::now_v7(),
    }
}

#[derive(Default)]
struct State {
    items: HashMap<String, (String, Vec<u8>, String)>,
    adds: u8,
    checks: usize,
    reads: usize,
    deletes: usize,
    deny: bool,
}

#[derive(Default, Clone)]
struct Fake(Rc<RefCell<State>>);

impl Backend for Fake {
    fn add(&mut self, account: &str, owner: &str, key: &str) -> Result<Vec<u8>> {
        let mut state = self.0.borrow_mut();
        state.adds += 1;
        ensure!(
            !state.deny && !state.items.contains_key(account),
            "Add refused."
        );
        let reference = vec![state.adds];
        state.items.insert(
            account.into(),
            (owner.into(), reference.clone(), key.into()),
        );
        Ok(reference)
    }
    fn present(&mut self, item: &Item) -> Result<bool> {
        let mut state = self.0.borrow_mut();
        state.checks += 1;
        ensure!(!state.deny, "Interaction required.");
        Ok(state
            .items
            .get(&item.account)
            .is_some_and(|(owner, reference, _)| {
                owner == &item.owner && reference == &item.reference
            }))
    }
    fn read(&mut self, item: &Item) -> Result<String> {
        ensure!(self.present(item)?, "Not owned.");
        let mut state = self.0.borrow_mut();
        state.reads += 1;
        Ok(state.items[&item.account].2.clone())
    }
    fn remove(&mut self, item: &Item) -> Result<()> {
        ensure!(self.present(item)?, "Not owned.");
        let mut state = self.0.borrow_mut();
        state.deletes += 1;
        state.items.remove(&item.account);
        Ok(())
    }
}

struct Fixture {
    root: tempfile::TempDir,
    user: Uuid,
    receipts: File,
    backend: Fake,
}

impl Fixture {
    fn new() -> Self {
        let f = Self {
            root: tempfile::tempdir().unwrap(),
            user: Uuid::now_v7(),
            receipts: tempfile::tempfile().unwrap(),
            backend: Fake::default(),
        };
        let dir = f.dir();
        fs::create_dir_all(dir.join("client-nervbot")).unwrap();
        fs::create_dir(dir.join("artifact")).unwrap();
        File::create(dir.join("artifact/nerveboard-desktop")).unwrap();
        f.attach(f.run(), true).unwrap();
        f
    }

    fn dir(&self) -> PathBuf {
        self.root
            .path()
            .canonicalize()
            .unwrap()
            .join("native-runs")
            .join(RUN)
    }

    fn run(&self) -> Run {
        let dir = self.dir();
        Run::checked(
            &self.root.path().canonicalize().unwrap(),
            &dir.join("artifact/nerveboard-desktop"),
            &dir.join("client-nervbot"),
            SERVER,
            self.user,
            MOCK,
        )
        .unwrap()
    }

    fn attach(&self, run: Run, init: bool) -> Result<Session<Fake>> {
        run.connect(self.receipts.as_raw_fd(), init, self.backend.clone())
    }

    fn restart(&self) -> Session<Fake> {
        self.attach(self.run(), false).unwrap()
    }
}

#[test]
fn collision_and_denial_never_authorize_a_lookup_or_rollback() {
    let _guard = SPAWN.read().unwrap();
    for duplicate in [true, false] {
        let f = Fixture::new();
        let cfg = config();
        let account = f.run().profile.account(&cfg);
        if duplicate {
            f.backend.clone().add(&account, "foreign", &key()).unwrap();
        } else {
            f.backend.0.borrow_mut().deny = true;
        }
        let mut session = f.restart();
        assert!(
            super::super::persist(&mut session, &cfg, Some(&key()), || panic!("commit")).is_err()
        );
        drop(session);
        let mut session = f.restart();
        assert!(session.get(&cfg).is_err());
        assert!(session.present(&account).is_err());
        assert!(session.delete(&cfg).is_err());
        assert!(session.put(&config(), &key()).is_err());
        assert!(session.finish().is_err());
        let state = f.backend.0.borrow();
        assert_eq!((state.checks, state.reads, state.deletes), (0, 0, 0));
        assert_eq!(state.items.len(), usize::from(duplicate));
    }
}

#[test]
fn restart_rotate_disable_delete_and_metadata_only_witness() {
    let _guard = SPAWN.read().unwrap();
    let f = Fixture::new();
    let (first, second) = (config(), config());
    let original = key();
    f.restart().put(&first, &original).unwrap();
    let mut session = f.restart();
    assert!(f.attach(f.run(), false).is_err());
    let a = session.run.profile.account(&first);
    assert!(session.present(&a).unwrap());
    assert_eq!(f.backend.0.borrow().reads, 0);
    assert!(session.get(&first).unwrap() == original);
    assert!(session.put(&first, &key()).is_err());
    let next = key();
    session
        .validate(Some(&first), Some(&second), Some(&next))
        .unwrap();
    session.put(&second, &next).unwrap();
    assert!(session.get(&first).is_err());
    session.delete(&first).unwrap();
    assert!(!session.present(&a).unwrap());
    let disabled = Config {
        enabled: false,
        ..second.clone()
    };
    session
        .validate(Some(&second), Some(&disabled), None)
        .unwrap();
    assert!(session.get(&disabled).unwrap() == next);
    session.delete(&disabled).unwrap();
    session.finish().unwrap();
    drop(session);
    assert!(f.attach(f.run(), false).is_err());
    assert!(f.backend.0.borrow().items.is_empty());
    let mut evidence = String::new();
    let mut file = f.receipts;
    file.rewind().unwrap();
    file.read_to_string(&mut evidence).unwrap();
    assert!(!evidence.contains("nervboard-test-"));
}

#[test]
fn failed_commit_rolls_back_only_the_new_item_and_reports_failed_rollback() {
    let _guard = SPAWN.read().unwrap();
    for deny in [false, true] {
        let f = Fixture::new();
        let (old, new) = (config(), config());
        let original = key();
        let mut session = f.restart();
        session.put(&old, &original).unwrap();
        let error = super::super::persist(&mut session, &new, Some(&key()), || {
            f.backend.0.borrow_mut().deny = deny;
            bail!("Disk refused.")
        })
        .unwrap_err();
        assert_eq!(error.to_string().contains("откатить"), deny);
        drop(session);
        assert_eq!(f.backend.0.borrow().items.len(), if deny { 2 } else { 1 });
        let mut session = f.restart();
        if deny {
            assert!(session.finish().is_err());
            assert_eq!(f.backend.0.borrow().deletes, 0);
        } else {
            assert!(session.get(&old).unwrap() == original);
            assert!(session.get(&new).is_err());
            session.finish().unwrap();
        }
    }
}

#[test]
fn missing_replaced_or_foreign_receipts_never_read_or_remove_secrets() {
    let _guard = SPAWN.read().unwrap();
    let f = Fixture::new();
    let cfg = config();
    f.restart().put(&cfg, &key()).unwrap();
    let mut session = f.restart();
    assert!(session.validate(Some(&config()), None, None).is_err());
    assert!(session.validate(None, Some(&cfg), Some(&key())).is_err());
    assert!(session.validate(Some(&cfg), Some(&config()), None).is_err());
    let account = session.run.profile.account(&cfg);
    f.backend.0.borrow_mut().items.get_mut(&account).unwrap().1 = vec![99];
    assert!(session.get(&cfg).is_err());
    assert!(session.delete(&cfg).is_err());
    session.finish().unwrap();
    let state = f.backend.0.borrow();
    assert_eq!((state.reads, state.deletes, state.items.len()), (0, 0, 1));
}

#[test]
fn only_exact_run_profile_pin_and_mock_are_accepted() {
    let _guard = SPAWN.read().unwrap();
    let f = Fixture::new();
    let root = f.root.path().canonicalize().unwrap();
    let dir = f.dir();
    let pin = dir.join("artifact/nerveboard-desktop");
    let data = dir.join("client-nervbot");
    for url in [
        "http://127.0.0.1:49152/v1",
        "http://127.0.0.1:049153/v1",
        "http://[::1]:49153/v1",
        "http://127.0.0.1:49153/v1/other",
    ] {
        assert!(Run::checked(&root, &pin, &data, SERVER, f.user, url).is_err());
    }
    let other = root.join("native-runs/00000000000040008000000000000002");
    fs::create_dir_all(other.join("client-nervbot")).unwrap();
    fs::create_dir(other.join("artifact")).unwrap();
    let other_pin = other.join("artifact/nerveboard-desktop");
    File::create(&other_pin).unwrap();
    File::create(other.join("nervbot.lock")).unwrap();
    assert!(Run::checked(&root, &other_pin, &data, SERVER, f.user, MOCK).is_err());
    let another = Run::checked(
        &root,
        &other_pin,
        &other.join("client-nervbot"),
        SERVER,
        f.user,
        MOCK,
    )
    .unwrap();
    assert!(f.attach(another, false).is_err());
    assert!(f.attach(f.run(), true).is_err());
    let run = f.run();
    assert!(
        run.check_profile(&Profile::new(SERVER, Uuid::now_v7()))
            .is_err()
    );
    assert!(run.check_profile(&Profile::new(MOCK, f.user)).is_err());
    let mut session = f.restart();
    assert!(session.put(&config(), "nervboard-test-invalid").is_err());
    assert!(
        session
            .put(
                &Config {
                    url: format!("{MOCK}/other"),
                    ..config()
                },
                &key()
            )
            .is_err()
    );
    std::os::unix::fs::symlink(&other, data.join("nervbot-v1")).unwrap();
    assert!(run.check_profile(&run.profile).is_err());
    assert_eq!(f.backend.0.borrow().adds, 0);
    assert!(macos::preflight().is_err());
}

#[test]
fn rust_test_build_has_no_system_adapter_even_for_valid_synthetic_input() {
    let item = Item {
        account: "unused".into(),
        owner: "unused".into(),
        reference: vec![1],
    };
    let mut system = macos::Backend;
    assert!(system.add(&item.account, &item.owner, &key()).is_err());
    assert!(system.present(&item).is_err());
    assert!(system.read(&item).is_err());
    assert!(system.remove(&item).is_err());
}

#[test]
fn child_exit_between_add_and_commit_leaves_only_receipts_for_cleanup() {
    // Run this exact unit test in the child, never the desktop entrypoint. The parent
    // models the still-live backend; the child receives only the anonymous descriptor.
    if let Ok(root) = std::env::var("NERVBOT_FIXTURE_ROOT") {
        let root = Path::new(&root);
        let dir = root.join("native-runs").join(RUN);
        let run = Run::checked(
            root,
            &dir.join("artifact/nerveboard-desktop"),
            &dir.join("client-nervbot"),
            SERVER,
            std::env::var("NERVBOT_FIXTURE_USER")
                .unwrap()
                .parse()
                .unwrap(),
            MOCK,
        )
        .unwrap();
        let fd = File::options()
            .read(true)
            .write(true)
            .open("/dev/fd/0")
            .unwrap();
        let mut session = run.connect(fd.as_raw_fd(), false, Fake::default()).unwrap();
        let cfg = Config {
            key_id: std::env::var("NERVBOT_FIXTURE_ID")
                .unwrap()
                .parse()
                .unwrap(),
            ..config()
        };
        session.put(&cfg, &key()).unwrap();
        std::process::exit(43);
    }
    let f = Fixture::new();
    let cfg = config();
    let run = f.run();
    let account = run.profile.account(&cfg);
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "bot_profile::vault::tests::child_exit_between_add_and_commit_leaves_only_receipts_for_cleanup"])
        .env_clear()
        .env("NERVBOT_FIXTURE_ROOT", f.root.path().canonicalize().unwrap())
        .env("NERVBOT_FIXTURE_USER", f.user.to_string())
        .env("NERVBOT_FIXTURE_ID", cfg.key_id.to_string())
        .stdin(f.receipts.try_clone().unwrap())
        .stdout(std::process::Stdio::null());
    let mut child = {
        let _guard = SPAWN.write().unwrap();
        command.spawn()
    }
    .unwrap();
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(43));
    f.backend
        .clone()
        .add(&account, &run.binding, &key())
        .unwrap();
    let mut session = f.restart();
    assert!(session.present(&account).unwrap());
    session.finish().unwrap();
    let state = f.backend.0.borrow();
    assert_eq!((state.reads, state.deletes), (0, 1));
}
