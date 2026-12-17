use std::{collections::BTreeMap, env, fs, io::Read, path::Path};

use anyhow::{Context, Result, anyhow, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use wasmtime::{
    Config, Engine, OptLevel,
    component::{Component, Linker},
};

use crate::{InstalledMod, MEMORY_BYTES, bindings::ExtensionPre};

const API_VERSION: &str = "0.1.0";
const MANIFEST_BYTES: usize = 16 * 1024;
const COMPONENT_BYTES: usize = 4 * 1024 * 1024;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Manifest {
    enabled: bool,
    api_version: String,
    name: String,
    description: String,
    component: String,
    permissions: Vec<String>,
    settings: Vec<String>,
    config: BTreeMap<String, String>,
}

impl Manifest {
    fn validate(&mut self) -> Result<()> {
        ensure!(
            self.api_version == API_VERSION,
            "Expected API version {API_VERSION}"
        );
        ensure!(
            self.permissions == ["issues.read"],
            "Expected only issues.read permission"
        );
        ensure!(
            matches!(self.component.as_str(), "report.wat" | "report.wasm"),
            "Expected report.wat or report.wasm in the package directory"
        );
        for (field, text, limit) in [
            ("name", &self.name, 128),
            ("description", &self.description, 512),
        ] {
            ensure!(
                !text.trim().is_empty() && !text.contains(char::is_control) && text.len() <= limit,
                "Invalid mod {field}"
            );
        }
        self.settings.sort_unstable();
        ensure!(
            self.settings.iter().eq(self.config.keys())
                && self.settings.iter().all(|key| !key.trim().is_empty()),
            "Config keys must match the declared settings"
        );
        Ok(())
    }
}

/// Read enabled packages immediately below `NERVEBOARD_MODS_DIR`, in directory order.
/// An unset or empty variable disables discovery. Call again to pick up edits.
pub fn installed() -> Result<Vec<InstalledMod>> {
    match env::var_os("NERVEBOARD_MODS_DIR").filter(|path| !path.is_empty()) {
        Some(root) => load(Path::new(&root)),
        None => Ok(Vec::new()),
    }
}

pub(super) fn load(root: &Path) -> Result<Vec<InstalledMod>> {
    let mut scan = discover(root)?;
    if scan.items.is_empty() && !scan.errors.is_empty() {
        return Err(anyhow!(scan.errors.remove(0)));
    }
    Ok(scan.items)
}

#[derive(Default)]
pub struct Discovery {
    pub items: Vec<InstalledMod>,
    pub disabled: Vec<String>,
    pub errors: Vec<String>,
}

/// Validate and compile snapshots without instantiating or running the guest.
pub fn discover(root: &Path) -> Result<Discovery> {
    let mut dirs = Vec::new();
    for entry in fs::read_dir(root).with_context(|| format!("Cannot list {}", root.display()))? {
        let entry = entry?;
        if entry.file_type()?.is_dir() && !entry.file_name().to_string_lossy().starts_with('.') {
            dirs.push(entry.path());
        }
    }
    dirs.sort_unstable();

    let mut config = Config::new();
    config
        .wasm_component_model(true)
        .consume_fuel(true)
        .memory_reservation(MEMORY_BYTES as u64)
        .cranelift_opt_level(OptLevel::None);
    let engine = Engine::new(&config)?;
    let mut scan = Discovery::default();
    for dir in dirs {
        match package(&dir, &engine, &mut scan.disabled) {
            Ok(Some(command)) => scan.items.push(command),
            Ok(None) => (),
            Err(error) => {
                // Desktop displays the outer error. Avoid echoing the WAT source from
                // parser diagnostics, which can include an entire line of the file.
                let message = error.to_string();
                let reason = message.lines().next().unwrap_or("Invalid package");
                let error = anyhow!("Cannot load mod {}: {reason:.256}", dir.display());
                tracing::warn!("{error}");
                scan.errors.push(error.to_string());
            }
        }
    }
    Ok(scan)
}

fn package(
    dir: &Path,
    engine: &Engine,
    disabled: &mut Vec<String>,
) -> Result<Option<InstalledMod>> {
    let Some(bytes) = read_file(&dir.join("manifest.toml"), MANIFEST_BYTES)? else {
        return Ok(None);
    };
    let mut manifest: Manifest = toml::from_str(std::str::from_utf8(&bytes)?)
        .map_err(|err| anyhow!("Invalid manifest.toml: {}", err.message()))?;
    let folder = dir
        .file_name()
        .and_then(|n| n.to_str())
        .context("Invalid package directory")?
        .to_owned();
    if !manifest.enabled {
        disabled.push(folder);
        return Ok(None);
    }
    manifest.validate()?;
    let source = read_file(&dir.join(&manifest.component), COMPONENT_BYTES)?
        .with_context(|| format!("Missing {}", manifest.component))?;
    let mut hash = Sha256::new();
    hash.update(Sha256::digest(&bytes));
    hash.update(&source);
    let fingerprint = format!("{:x}", hash.finalize());
    let component = Component::new(engine, source)?;
    ensure!(
        component.component_type().imports(engine).next().is_none(),
        "Mod imports are forbidden"
    );
    let linker = Linker::new(engine);
    let component = ExtensionPre::new(linker.instantiate_pre(&component)?)?;
    Ok(Some(InstalledMod {
        folder,
        fingerprint,
        permissions: manifest.permissions,
        name: manifest.name,
        description: manifest.description,
        config: manifest.config.into_iter().collect(),
        component,
    }))
}

fn read_file(path: &Path, limit: usize) -> Result<Option<Vec<u8>>> {
    let metadata = match path.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    ensure!(
        metadata.is_file(),
        "Expected a regular file at {}",
        path.display()
    );
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= limit,
        "{} exceeds {limit} bytes",
        path.display()
    );
    Ok(Some(bytes))
}
