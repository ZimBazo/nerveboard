//! Build identity is immutable; runtime flags can only restrict/opt in to test capabilities.
use anyhow::{Context, Result, ensure};
use std::path::{Component, Path, PathBuf};

include!(concat!(env!("OUT_DIR"), "/identity.rs"));

pub(crate) fn env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

pub fn manifest() -> serde_json::Value {
    let mut manifest = serde_json::json!({
        "protocol": "NERVBOARD_BUILD_IDENTITY_V1",
        "app_name": APP_NAME, "bundle_id": BUNDLE_ID, "keychain_service": KEYCHAIN_SERVICE,
        "isolated": ISOLATED,
        "driver": cfg!(all(feature = "native-tests", debug_assertions)),
    });
    if TEST_VAULT {
        manifest["nervbot_vault"] = "dp-receipts-v1".into();
    }
    manifest
}

const TEST_VAULT: bool = cfg!(all(
    target_os = "macos",
    feature = "isolated-test-identity",
    feature = "native-tests",
    debug_assertions,
    not(test)
));

pub(crate) fn target() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .components()
        .fold(PathBuf::new(), |mut path, part| {
            if part == Component::ParentDir {
                path.pop();
            } else {
                path.push(part);
            }
            path
        })
}

pub(crate) fn validate_profile(path: &Path, target: &Path) -> Result<()> {
    ensure!(
        path.is_absolute()
            && !path
                .components()
                .any(|p| matches!(p, Component::ParentDir | Component::CurDir)),
        "Test profile must be an explicit absolute target/native-runs/<unique>/<client>/… path."
    );
    let relative = path
        .strip_prefix(target.join("native-runs"))
        .context("Test profile must be inside this copy's target/native-runs.")?;
    ensure!(
        relative.components().count() >= 2,
        "Test profile needs a unique run and client directory."
    );
    // Reject symlink escapes, including a redirected target. Never create/delete a profile here.
    ensure!(
        target.canonicalize()? == target,
        "Test target must not be redirected."
    );
    let existing = path
        .ancestors()
        .find(|p| p.exists())
        .context("Missing test target.")?;
    let resolved = existing.canonicalize()?.join(path.strip_prefix(existing)?);
    ensure!(
        resolved
            .strip_prefix(target.join("native-runs"))
            .is_ok_and(|relative| relative.components().count() >= 2),
        "Test profile escapes target/native-runs through a symlink."
    );
    Ok(())
}

pub fn local_url(value: &str) -> Result<()> {
    let url = url::Url::parse(value).context("Explicit loopback test URL required.")?;
    ensure!(
        (value.starts_with("http://127.0.0.1:") || value.starts_with("http://[::1]:"))
            && url.scheme() == "http"
            && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))
            && url.port().is_some_and(|p| !matches!(p, 0 | 8787 | 8788))
            && url.username().is_empty()
            && url.password().is_none()
            && !value.contains(['?', '#'])
            && !value.chars().any(|c| c.is_whitespace() || c.is_control()),
        "Use an explicit HTTP loopback IP and non-product test port, without credentials/query/fragment."
    );
    Ok(())
}

fn validate_launch(get: impl Fn(&str) -> Option<String>, root: &Path) -> Result<()> {
    ensure!(
        get("NERVEBOARD_TEST_SYNTHETIC").as_deref() == Some("1"),
        "Explicit synthetic test identity required."
    );
    let path = get("NERVEBOARD_DATA_DIR").context("Explicit test data directory required.")?;
    validate_profile(Path::new(&path), root)?;
    local_url(&get("NERVEBOARD_SERVER_URL").context("Explicit local test server required.")?)?;
    Ok(())
}

pub fn startup() -> Result<()> {
    ensure!(
        ISOLATED || !cfg!(feature = "native-tests"),
        "native-tests is not an isolated app identity; rebuild with isolated-test-identity."
    );
    ensure!(
        ISOLATED || std::env::var_os("GPUI_KIT_DRIVER").is_none(),
        "Native automation requires isolated-test-identity."
    );
    if ISOLATED {
        validate_launch(env, &target())?;
        if std::env::var_os("NERVEBOARD_TEST_KEYCHAIN").is_some() {
            keychain_service()?;
            ensure!(
                !["NERVBOT_BASE_URL", "NERVBOT_MODEL", "NERVBOT_API_KEY"]
                    .iter()
                    .any(|k| std::env::var_os(k).is_some()),
                "Vault tests cannot use provider settings from the environment."
            );
        }
        if crate::bot_profile::environment() {
            bot_url(&env("NERVBOT_BASE_URL").unwrap_or_default())?;
            synthetic_key(&env("NERVBOT_API_KEY").unwrap_or_default())?;
            ensure!(
                env("NERVBOT_MODEL").is_some_and(|v| !v.trim().is_empty()),
                "Explicit mock model required."
            );
        }
    }
    Ok(())
}

pub fn data_dir() -> Result<PathBuf> {
    ensure!(
        !cfg!(test),
        "Headless Rust tests must inject an explicit profile root."
    );
    if ISOLATED {
        validate_launch(env, &target())?;
        return Ok(PathBuf::from(env("NERVEBOARD_DATA_DIR").unwrap()));
    }
    nerveboard_outbox::data_dir()
}

pub fn server(value: &str) -> Result<()> {
    if ISOLATED {
        local_url(value)?;
        if std::env::var_os("NERVEBOARD_TEST_KEYCHAIN").is_some() {
            ensure!(
                env("NERVEBOARD_SERVER_URL").as_deref() == Some(value),
                "Wrong test server."
            );
        }
    }
    Ok(())
}

pub fn bot_enabled() -> bool {
    !ISOLATED || env("NERVEBOARD_TEST_NERVBOT").as_deref() == Some("local-mock")
}

pub fn bot_url(value: &str) -> Result<()> {
    if ISOLATED {
        ensure!(
            bot_enabled(),
            "NervBot disabled in isolated tests; explicitly opt in to local-mock."
        );
        local_url(value)?;
        if std::env::var_os("NERVEBOARD_TEST_KEYCHAIN").is_some() {
            ensure!(
                env("NERVEBOARD_TEST_MOCK_URL").as_deref() == Some(value),
                "Wrong test mock."
            );
        }
    }
    Ok(())
}

pub fn synthetic_key(value: &str) -> Result<()> {
    if ISOLATED {
        ensure!(
            value.starts_with("nervboard-test-") && value.len() > "nervboard-test-".len(),
            "Only explicit synthetic mock keys are allowed."
        );
    }
    Ok(())
}

pub fn keychain_service() -> Result<&'static str> {
    // Unit/TestAppContext tests must never reach the OS, even with the identity feature.
    ensure!(!cfg!(test), "Keychain is disabled in Rust tests.");
    ensure!(
        ISOLATED || !cfg!(feature = "native-tests"),
        "Native tests cannot use the product Keychain."
    );
    if ISOLATED {
        ensure!(TEST_VAULT, "Isolated debug driver required.");
        validate_keychain(env, &target())?;
    }
    Ok(KEYCHAIN_SERVICE)
}

fn validate_keychain(get: impl Fn(&str) -> Option<String>, root: &Path) -> Result<()> {
    validate_launch(&get, root)?;
    ensure!(
        get("NERVEBOARD_TEST_NERVBOT").as_deref() == Some("local-mock")
            && get("NERVEBOARD_TEST_KEYCHAIN").as_deref() == Some("synthetic-local"),
        "Test Keychain requires separate explicit opt-in."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn immutable_identity_and_no_keychain_in_headless_tests() {
        let all: serde_json::Value =
            serde_json::from_str(include_str!("../../../packaging/macos/identities.json")).unwrap();
        let chosen = &all[if ISOLATED { "test" } else { "product" }];
        assert_eq!(manifest()["bundle_id"], chosen["bundle_id"]);
        assert_eq!(KEYCHAIN_SERVICE, chosen["keychain_service"]);
        for key in ["bundle_id", "app_name", "keychain_service"] {
            assert_ne!(all["test"][key], all["product"][key]);
        }
        assert!(keychain_service().is_err());
        assert!(data_dir().is_err());
    }

    #[test]
    fn explicit_local_urls_only() {
        for url in ["http://127.0.0.1:49152", "http://[::1]:49153/v1"] {
            local_url(url).unwrap();
        }
        for url in [
            "",
            "http://127.0.0.1",
            "http://127.0.0.1:80",
            "http://127.0.0.1:8787",
            "http://127.0.0.1:8788",
            "https://127.0.0.1:4444",
            "http://localhost:49152",
            "http://2130706433:49152",
            "http://127.1:49152",
            "http://127.0.0.1:0",
            "http://127.0.0.1:65536",
            "http://example.test:49152",
            "http://u:p@127.0.0.1:49152",
            "http://127.0.0.1:49152?",
            "http://127.0.0.1:49152#",
            " http://127.0.0.1:49152",
            "http://127.0.0.1:49152\n",
            "http://127.0.0.1:49152/\u{7f}",
        ] {
            assert!(local_url(url).is_err(), "{url}");
        }
    }

    #[test]
    fn launch_refuses_each_missing_or_unsafe_setting_without_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let settings = [
            ("NERVEBOARD_TEST_SYNTHETIC", "1".to_owned()),
            (
                "NERVEBOARD_DATA_DIR",
                root.join("native-runs/run-unique/client-a")
                    .display()
                    .to_string(),
            ),
            ("NERVEBOARD_SERVER_URL", "http://127.0.0.1:49152".to_owned()),
        ];
        let get = |key: &str| {
            settings
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.clone())
        };
        validate_launch(get, &root).unwrap();
        for missing in settings.iter().map(|(k, _)| k) {
            assert!(
                validate_launch(|key| if key == *missing { None } else { get(key) }, &root)
                    .is_err()
            );
            assert!(
                validate_launch(
                    |key| if key == *missing {
                        Some(String::new())
                    } else {
                        get(key)
                    },
                    &root
                )
                .is_err()
            );
        }
        // Build identity alone never grants access to even the isolated Keychain service.
        assert!(validate_keychain(get, &root).is_err());
        let capabilities = |key: &str| match key {
            "NERVEBOARD_TEST_NERVBOT" => Some("local-mock".into()),
            "NERVEBOARD_TEST_KEYCHAIN" => Some("synthetic-local".into()),
            _ => get(key),
        };
        validate_keychain(capabilities, &root).unwrap();
        for missing in ["NERVEBOARD_TEST_NERVBOT", "NERVEBOARD_TEST_KEYCHAIN"] {
            assert!(
                validate_keychain(
                    |key| if key == missing {
                        None
                    } else {
                        capabilities(key)
                    },
                    &root
                )
                .is_err()
            );
        }
        for path in [
            root.clone(),
            root.join("single"),
            root.join("dev/nerveboard2-client-a"),
            root.join("../foreign/client"),
            PathBuf::from("target/run/client"),
        ] {
            assert!(validate_profile(&path, &root).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlink_profile_cannot_escape_target() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.join("native-runs")).unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("native-runs/escape")).unwrap();
        assert!(validate_profile(&root.join("native-runs/escape/client"), &root).is_err());
        std::fs::create_dir(root.join("dev")).unwrap();
        std::os::unix::fs::symlink(root.join("dev"), root.join("native-runs/product")).unwrap();
        assert!(validate_profile(&root.join("native-runs/product/client"), &root).is_err());
        std::os::unix::fs::symlink(root.join("native-runs"), root.join("native-runs/alias"))
            .unwrap();
        assert!(validate_profile(&root.join("native-runs/alias/client"), &root).is_err());
    }

    #[test]
    fn test_keys_cannot_look_like_real_provider_keys() {
        if ISOLATED {
            assert!(synthetic_key("sk-real-looking").is_err());
            assert!(synthetic_key("").is_err());
            synthetic_key("nervboard-test-disposable").unwrap();
        }
    }
}
