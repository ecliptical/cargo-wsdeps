use anyhow::Result;
use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use std::path::Path;

/// One member inheriting a dependency in two target tables is not a shared
/// use, so `show` reports nothing.
#[test]
fn show_target_only() -> Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-resources/target-only");
    let mut cmd = cargo_bin_cmd!();
    cmd.current_dir(&dir)
        .arg("wsdeps")
        .arg("show")
        .assert()
        .success()
        .stdout(predicate::eq(""));

    Ok(())
}

/// With `--aggressive`, the same dependency is reported as single-use, with
/// the member listed once.
#[test]
fn show_target_only_aggressive() -> Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-resources/target-only");
    let mut cmd = cargo_bin_cmd!();
    cmd.current_dir(&dir)
        .arg("wsdeps")
        .arg("show")
        .arg("--aggressive")
        .assert()
        .failure()
        .stdout(predicate::eq(
            "Move single-use dependencies from [workspace.dependencies] back into the member:\n  serde: crate1\n",
        ));

    Ok(())
}

/// One member declaring a dependency inline in two target tables passes
/// `show --aggressive`.
#[test]
fn show_target_only_inline_aggressive() -> Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-resources/target-only-inline");
    let mut cmd = cargo_bin_cmd!();
    cmd.current_dir(&dir)
        .arg("wsdeps")
        .arg("show")
        .arg("--aggressive")
        .assert()
        .success()
        .stdout(predicate::eq(""));

    Ok(())
}

/// Two members each declaring a dependency only in a target table share it.
#[test]
fn show_target_shared() -> Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-resources/target-shared");
    let mut cmd = cargo_bin_cmd!();
    cmd.current_dir(&dir)
        .arg("wsdeps")
        .arg("show")
        .assert()
        .failure()
        .stdout(predicate::eq(
            "Move dependencies from individual crates to [workspace.dependencies]:\n  serde: crate1, crate2\n",
        ));

    Ok(())
}
