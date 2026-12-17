use std::{fs, path::Path};

use anyhow::Result;
use nerveboard_core::{Issue, IssueStatus};
use tempfile::tempdir;
use uuid::Uuid;

use crate::install::load;

const MANIFEST: &str = include_str!("../examples/unscheduled/manifest.toml");
const REPORT: &str = include_str!("../examples/unscheduled/report.wat");
const HEADLINE: &str = "Открытые задачи без срока";

fn install(dir: &Path, manifest: &str, component: &str) -> Result<()> {
    fs::create_dir_all(dir)?;
    fs::write(dir.join("manifest.toml"), manifest)?;
    fs::write(dir.join("report.wat"), component)?;
    Ok(())
}

fn issue(key: &str, status: IssueStatus) -> Issue {
    Issue {
        id: Uuid::now_v7(),
        space_id: Uuid::nil(),
        key: key.into(),
        title: "Карта 🗺".into(),
        status,
        start_date: None,
        due_date: None,
        assignee: None,
        version: 1,
        archived: false,
    }
}

#[test]
fn example_reports_only_open_issues_without_due_dates() -> Result<()> {
    let root = tempdir()?;
    install(&root.path().join("unscheduled"), MANIFEST, REPORT)?;
    let mods = load(root.path())?;
    let command = &mods[0];
    assert_eq!(command.name, "Задачи без срока");
    let mut active = issue("DEL-1", IssueStatus::InProgress);
    active.start_date = Some("2026-12-15".into());
    let mut scheduled = issue("DEL-2", IssueStatus::Todo);
    scheduled.due_date = Some("2026-12-23".into());
    let report = command.run(&[
        active,
        scheduled,
        issue("DEL-3", IssueStatus::Done),
        issue("DEL-4", IssueStatus::Backlog),
    ])?;
    assert_eq!(
        report,
        format!("{HEADLINE}\nDEL-1 · Карта 🗺 [2026-12-15]\nDEL-4 · Карта 🗺")
    );
    assert_eq!(command.run(&[])?, format!("{HEADLINE}\n—"));
    Ok(())
}

#[test]
fn guest_memory_is_fresh_even_when_reusing_a_command_in_another_space() -> Result<()> {
    let root = tempdir()?;
    // Reserve a marker just past the return area and trap on a second use.
    let single_use = REPORT.replace(
        "(local.set $start",
        "(if (i32.load (i32.const 12)) (then unreachable))
         (i32.store (i32.const 12) (i32.const 1))
         (local.set $start",
    );
    assert_ne!(single_use, REPORT);
    install(&root.path().join("single-use"), MANIFEST, &single_use)?;
    let command = &load(root.path())?[0];
    command.run(&[issue("A-1", IssueStatus::Todo)])?;
    let mut next = issue("B-1", IssueStatus::Todo);
    next.space_id = Uuid::now_v7();
    assert_eq!(command.run(&[next])?, format!("{HEADLINE}\nB-1 · Карта 🗺"));
    Ok(())
}

#[test]
fn installations_have_separate_config_and_reload_as_snapshots() -> Result<()> {
    let root = tempdir()?;
    let first = root.path().join("a");
    let second = root.path().join("b");
    install(&second, &MANIFEST.replace(HEADLINE, "B"), REPORT)?;
    install(&first, &MANIFEST.replace(HEADLINE, "A"), REPORT)?;
    install(&root.path().join("broken"), MANIFEST, "(module)")?;
    let mods = load(root.path())?;
    assert_eq!(mods.len(), 2);
    let command = mods[0].clone();
    let worker = std::thread::spawn(move || command.run(&[]));
    assert_eq!(mods[1].run(&[])?, "B\n—");
    assert_eq!(worker.join().unwrap()?, "A\n—");

    fs::write(first.join("manifest.toml"), "enabled = false")?;
    fs::remove_file(first.join("report.wat"))?;
    fs::write(
        second.join("manifest.toml"),
        MANIFEST.replace(HEADLINE, "C"),
    )?;
    let reloaded = load(root.path())?;
    assert_eq!(reloaded.len(), 1);
    assert_eq!(reloaded[0].run(&[])?, "C\n—");
    assert_eq!(mods[1].run(&[])?, "B\n—");
    Ok(())
}

#[test]
fn discovery_is_shallow_explicit_and_opt_in() -> Result<()> {
    let root = tempdir()?;
    install(root.path(), MANIFEST, REPORT)?;
    install(&root.path().join(".staging"), MANIFEST, REPORT)?;
    install(&root.path().join("other/nested"), MANIFEST, REPORT)?;
    install(&root.path().join("disabled"), "enabled = false", "invalid")?;
    install(
        &root.path().join("draft"),
        &MANIFEST.replace("enabled = true", ""),
        "invalid",
    )?;
    assert!(load(root.path())?.is_empty());
    Ok(())
}

#[cfg(unix)]
#[test]
fn does_not_follow_package_or_file_symlinks() -> Result<()> {
    use std::os::unix::fs::symlink;
    let root = tempdir()?;
    let outside = tempdir()?;
    install(outside.path(), MANIFEST, REPORT)?;
    symlink(outside.path(), root.path().join("link"))?;
    assert!(load(root.path())?.is_empty());
    let package = root.path().join("package");
    fs::create_dir(&package)?;
    fs::write(package.join("manifest.toml"), MANIFEST)?;
    symlink(
        outside.path().join("report.wat"),
        package.join("report.wat"),
    )?;
    assert!(load(root.path()).is_err());
    Ok(())
}

#[test]
fn rejects_incompatible_packages_and_imports() -> Result<()> {
    let root = tempdir()?;
    let dir = root.path().join("invalid");
    for manifest in [
        MANIFEST.replace("0.1.0", "0.2.0"),
        MANIFEST.replace("issues.read", "issues.write"),
        MANIFEST.replace("report.wat", "../report.wat"),
        MANIFEST.replace("headline =", "title ="),
        MANIFEST.replace("enabled = true", "enabled = 1"),
    ] {
        install(&dir, &manifest, REPORT)?;
        assert!(load(root.path()).is_err());
    }
    install(&dir, MANIFEST, &REPORT.replace("@0.1.0", "@0.2.0"))?;
    assert!(load(root.path()).is_err());
    let wasi = REPORT.replacen(
        "(component",
        r#"(component (import "wasi:cli/stdout@0.2.0" (instance))"#,
        1,
    );
    install(&dir, MANIFEST, &wasi)?;
    let error = load(root.path()).err().unwrap();
    assert!(
        format!("{error:#}").contains("imports are forbidden"),
        "{error:#}"
    );
    Ok(())
}

#[test]
fn rejects_mixed_spaces_and_large_inputs_or_reports() -> Result<()> {
    let root = tempdir()?;
    install(&root.path().join("report"), MANIFEST, REPORT)?;
    let command = &load(root.path())?[0];
    let mut first = issue("T-1", IssueStatus::Todo);
    let mut other = issue("T-2", IssueStatus::Todo);
    other.space_id = Uuid::now_v7();
    assert!(
        command
            .run(&[first.clone(), other])
            .unwrap_err()
            .to_string()
            .contains("one space")
    );
    first.title = "a".repeat(crate::MAX_INPUT_BYTES + 1);
    assert!(
        command
            .run(std::slice::from_ref(&first))
            .unwrap_err()
            .to_string()
            .contains("1 MiB")
    );
    first.title = "a".repeat(crate::MAX_REPORT_BYTES);
    assert!(
        command
            .run(&[first])
            .unwrap_err()
            .to_string()
            .contains("64 KiB")
    );
    Ok(())
}

#[test]
fn guest_can_report_a_configuration_error() -> Result<()> {
    let root = tempdir()?;
    install(
        &root.path().join("report"),
        &MANIFEST.replace(HEADLINE, ""),
        REPORT,
    )?;
    let error = load(root.path())?[0].run(&[]).unwrap_err();
    assert!(error.to_string().contains("Invalid headline"));
    Ok(())
}

#[test]
fn rejects_terminal_control_characters_in_guest_output() -> Result<()> {
    let root = tempdir()?;
    let manifest = MANIFEST.replace(HEADLINE, r"\u001b[2J");
    install(&root.path().join("report"), &manifest, REPORT)?;
    let error = load(root.path())?[0].run(&[]).unwrap_err();
    assert!(error.to_string().contains("control character"));
    Ok(())
}

#[test]
fn fuel_exhaustion_stops_the_guest_and_does_not_affect_its_neighbour() -> Result<()> {
    let root = tempdir()?;
    let busy = REPORT.replace(
        "(local.set $start",
        "(loop $busy (br $busy)) (local.set $start",
    );
    install(&root.path().join("busy"), MANIFEST, &busy)?;
    install(&root.path().join("good"), MANIFEST, REPORT)?;
    let mods = load(root.path())?;
    let error = mods[0].run(&[]).unwrap_err();
    assert_eq!(
        error.downcast_ref::<wasmtime::Trap>(),
        Some(&wasmtime::Trap::OutOfFuel)
    );
    assert_eq!(mods[1].run(&[])?, format!("{HEADLINE}\n—"));
    Ok(())
}

#[test]
fn memory_limit_already_applies_to_start_functions() -> Result<()> {
    let root = tempdir()?;
    let greedy = REPORT.replace(
        "(core module $report",
        r#"(core module $report
        (func $grow (drop (memory.grow (i32.const 256)))) (start $grow)"#,
    );
    install(&root.path().join("greedy"), MANIFEST, &greedy)?;
    let error = load(root.path())?[0].run(&[]).unwrap_err();
    assert!(format!("{error:#}").contains("growing memory"), "{error:#}");
    Ok(())
}

#[test]
fn discovery_reports_blocked_and_broken_neighbors_and_identifies_changed_code() -> Result<()> {
    let root = tempdir()?;
    let dir = root.path().join("report");
    install(&dir, MANIFEST, REPORT)?;
    install(&root.path().join("disabled"), "enabled = false", "invalid")?;
    install(
        &root.path().join("unknown"),
        &MANIFEST.replace("issues.read", "issues.write"),
        REPORT,
    )?;
    let scan = crate::discover(root.path())?;
    assert_eq!(scan.items.len(), 1);
    assert_eq!(scan.items[0].permissions, ["issues.read"]);
    assert_eq!(scan.disabled, ["disabled"]);
    assert_eq!(scan.errors.len(), 1);
    let before = &scan.items[0].fingerprint;
    install(&dir, MANIFEST, &format!("{REPORT}\n"))?;
    assert_ne!(&crate::discover(root.path())?.items[0].fingerprint, before);
    install(&dir, &format!("{MANIFEST}\n"), REPORT)?;
    assert_ne!(&crate::discover(root.path())?.items[0].fingerprint, before);
    Ok(())
}
