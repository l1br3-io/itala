//! End-to-end `itala plugin` suite (ext-pkg PK-2): install → record →
//! list → uninstall, consent and trust gates, tamper fallout.

use assert_cmd::Command;
use tempfile::TempDir;

fn cli() -> Command {
    Command::cargo_bin("itala").expect("itala binary built")
}

fn fresh_vault() -> TempDir {
    let tmp = TempDir::new().expect("tempdir");
    cli().arg("init").arg(tmp.path()).assert().success();
    tmp
}

const fn seed(first: u8) -> [u8; 32] {
    [first; 32]
}

fn manifest(id: &str, version: &str, caps: &[&str]) -> String {
    let caps = caps
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "id = \"{id}\"\nversion = \"{version}\"\napi_range = \">=0.1, <2.0\"\nplugin_type = \"tool\"\ncapabilities = [{caps}]\n"
    )
}

/// Writes a signed `.italapkg` into the tempdir; returns its path.
fn package_file(tmp: &TempDir, name: &str, manifest: &str, key: &[u8; 32]) -> std::path::PathBuf {
    let bytes = itala_plugin_host::pack_package(manifest, b"component", Some(key)).unwrap();
    let path = tmp.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn run_install(
    vault: &TempDir,
    path: &std::path::Path,
    extra: &[&str],
) -> assert_cmd::assert::Assert {
    let mut cmd = cli();
    cmd.arg("plugin")
        .arg("install")
        .arg(path)
        .arg("--vault")
        .arg(vault.path());
    for arg in extra {
        cmd.arg(arg);
    }
    cmd.assert()
}

#[test]
fn install_shows_fingerprint_records_and_lists() {
    let vault = fresh_vault();
    let pkg = package_file(
        &vault,
        "hello.italapkg",
        &manifest("test.hello", "0.1.0", &["vault.read"]),
        &seed(1),
    );

    let out = run_install(&vault, &pkg, &["--yes"]);
    let stdout = String::from_utf8(out.get_output().stdout.clone()).unwrap();
    out.success();
    assert!(
        stdout.contains("publisher fingerprint: "),
        "TOFU identity shown, got: {stdout}"
    );
    assert!(stdout.contains("test.hello 0.1.0 (tool)"));
    assert!(stdout.contains("vault.read"));
    assert!(stdout.contains("installed test.hello 0.1.0"));

    // The durable record and the installed files exist where the loader
    // scans; `plugin list` renders the deterministic row.
    assert!(vault.path().join(".itala/plugins/registry.json").is_file());
    assert!(
        vault
            .path()
            .join(".itala/plugins/test.hello/plugin.wasm")
            .is_file()
    );

    let list = cli()
        .arg("plugin")
        .arg("list")
        .arg("--vault")
        .arg(vault.path())
        .assert()
        .success();
    let stdout = String::from_utf8(list.get_output().stdout.clone()).unwrap();
    assert_eq!(stdout, "test.hello  0.1.0  tool  vault.read\n");
}

#[test]
fn unsigned_is_refused_without_flag_and_allowed_with_it() {
    let vault = fresh_vault();
    let bytes = itala_plugin_host::pack_package(
        &manifest("test.unsigned", "0.1.0", &[]),
        b"component",
        None,
    )
    .unwrap();
    let pkg = vault.path().join("unsigned.italapkg");
    std::fs::write(&pkg, bytes).unwrap();

    let refused = run_install(&vault, &pkg, &["--yes"]);
    let stderr = String::from_utf8(refused.get_output().stderr.clone()).unwrap();
    refused.failure();
    assert!(
        stderr.contains("--allow-unsigned"),
        "the refusal must name the flag, got: {stderr}"
    );
    cli()
        .arg("plugin")
        .arg("list")
        .arg("--vault")
        .arg(vault.path())
        .assert()
        .success()
        .stdout("no plugins installed\n");

    run_install(&vault, &pkg, &["--yes", "--allow-unsigned"]).success();
    let list = cli()
        .arg("plugin")
        .arg("list")
        .arg("--vault")
        .arg(vault.path())
        .assert()
        .success();
    let stdout = String::from_utf8(list.get_output().stdout.clone()).unwrap();
    assert_eq!(stdout, "test.unsigned  0.1.0  tool  -\n");
}

#[test]
fn reinstall_upserts_to_one_updated_row() {
    let vault = fresh_vault();
    let v1 = package_file(
        &vault,
        "v1.italapkg",
        &manifest("test.hello", "0.1.0", &[]),
        &seed(1),
    );
    let v2 = package_file(
        &vault,
        "v2.italapkg",
        &manifest("test.hello", "0.2.0", &[]),
        &seed(1),
    );
    run_install(&vault, &v1, &["--yes"]).success();
    run_install(&vault, &v2, &["--yes"]).success();

    let list = cli()
        .arg("plugin")
        .arg("list")
        .arg("--vault")
        .arg(vault.path())
        .assert()
        .success();
    let stdout = String::from_utf8(list.get_output().stdout.clone()).unwrap();
    assert_eq!(stdout, "test.hello  0.2.0  tool  -\n");
}

#[test]
fn publisher_change_is_refused() {
    let vault = fresh_vault();
    let a = package_file(
        &vault,
        "a.italapkg",
        &manifest("test.hello", "0.1.0", &[]),
        &seed(1),
    );
    let b = package_file(
        &vault,
        "b.italapkg",
        &manifest("test.hello", "0.2.0", &[]),
        &seed(2),
    );
    run_install(&vault, &a, &["--yes"]).success();
    let refused = run_install(&vault, &b, &["--yes"]);
    let stderr = String::from_utf8(refused.get_output().stderr.clone()).unwrap();
    refused.failure();
    assert!(stderr.contains("publisher"), "got: {stderr}");
}

#[test]
fn tampered_package_fails_typed_with_no_side_effects() {
    let vault = fresh_vault();
    let pkg = package_file(
        &vault,
        "t.italapkg",
        &manifest("test.hello", "0.1.0", &[]),
        &seed(1),
    );
    let mut bytes = std::fs::read(&pkg).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xFF;
    std::fs::write(&pkg, bytes).unwrap();

    run_install(&vault, &pkg, &["--yes"]).failure();
    assert!(!vault.path().join(".itala/plugins/test.hello").exists());
    cli()
        .arg("plugin")
        .arg("list")
        .arg("--vault")
        .arg(vault.path())
        .assert()
        .success()
        .stdout("no plugins installed\n");
}

#[test]
fn consent_prompt_declines_without_yes() {
    let vault = fresh_vault();
    let pkg = package_file(
        &vault,
        "p.italapkg",
        &manifest("test.hello", "0.1.0", &["vault.read"]),
        &seed(1),
    );

    let mut cmd = cli();
    cmd.arg("plugin")
        .arg("install")
        .arg(&pkg)
        .arg("--vault")
        .arg(vault.path())
        .write_stdin("n\n");
    let out = cmd.assert();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    out.failure();
    assert!(stderr.contains("aborted"), "got: {stderr}");
    cli()
        .arg("plugin")
        .arg("list")
        .arg("--vault")
        .arg(vault.path())
        .assert()
        .success()
        .stdout("no plugins installed\n");
}

#[test]
fn uninstall_removes_everything_and_missing_is_typed() {
    let vault = fresh_vault();
    let pkg = package_file(
        &vault,
        "u.italapkg",
        &manifest("test.hello", "0.1.0", &[]),
        &seed(1),
    );
    run_install(&vault, &pkg, &["--yes"]).success();

    cli()
        .arg("plugin")
        .arg("uninstall")
        .arg("test.hello")
        .arg("--vault")
        .arg(vault.path())
        .assert()
        .success()
        .stdout("uninstalled test.hello\n");
    assert!(!vault.path().join(".itala/plugins/test.hello").exists());

    let missing = cli()
        .arg("plugin")
        .arg("uninstall")
        .arg("test.hello")
        .arg("--vault")
        .arg(vault.path())
        .assert();
    let stderr = String::from_utf8(missing.get_output().stderr.clone()).unwrap();
    missing.failure();
    assert!(stderr.contains("not installed"), "got: {stderr}");
}

#[test]
fn list_sorts_by_id_and_is_identical_across_runs() {
    let vault = fresh_vault();
    let z = package_file(
        &vault,
        "z.italapkg",
        &manifest("test.zulu", "1.0.0", &["vault.write", "vault.read"]),
        &seed(1),
    );
    let a = package_file(
        &vault,
        "a.italapkg",
        &manifest("test.alpha", "0.1.0", &[]),
        &seed(1),
    );
    run_install(&vault, &z, &["--yes"]).success();
    run_install(&vault, &a, &["--yes"]).success();

    let mut cmd = cli();
    let first = String::from_utf8(
        cmd.arg("plugin")
            .arg("list")
            .arg("--vault")
            .arg(vault.path())
            .assert()
            .success()
            .get_output()
            .stdout
            .clone(),
    )
    .unwrap();
    let second = String::from_utf8(
        cli()
            .arg("plugin")
            .arg("list")
            .arg("--vault")
            .arg(vault.path())
            .assert()
            .success()
            .get_output()
            .stdout
            .clone(),
    )
    .unwrap();
    assert_eq!(first, second, "output is deterministic across runs");
    assert_eq!(
        first,
        concat!(
            "test.alpha  0.1.0  tool  -\n",
            "test.zulu  1.0.0  tool  vault.read,vault.write\n",
        ),
        "rows sorted by id, grants sorted"
    );
}
