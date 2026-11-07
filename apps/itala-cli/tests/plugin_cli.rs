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

// ---- plugin run (ext-tool TL-2) ----

/// The pinned proving component built by `just build-plugins`.
const WORD_COUNT_COMPONENT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/itala-wasmtime/tests/fixtures/word_count.wasm"
);

fn typed_manifest(id: &str, plugin_type: &str) -> String {
    format!(
        "id = \"{id}\"\nversion = \"0.1.0\"\napi_range = \">=0.1, <2.0\"\nplugin_type = \"{plugin_type}\"\ncapabilities = []\n"
    )
}

/// Installs the real word-count component under `id`, signed, no grants.
fn install_word_count(vault: &TempDir, id: &str, plugin_type: &str) {
    let component = std::fs::read(WORD_COUNT_COMPONENT)
        .unwrap_or_else(|e| panic!("word-count component missing (run `just build-plugins`): {e}"));
    let bytes = itala_plugin_host::pack_package(
        &typed_manifest(id, plugin_type),
        &component,
        Some(&seed(3)),
    )
    .unwrap();
    let pkg = vault.path().join(format!("{id}.italapkg"));
    std::fs::write(&pkg, bytes).unwrap();
    run_install(vault, &pkg, &["--yes"]).success();
}

/// Creates a note via the CLI and returns its vault-relative path.
fn create_note(vault: &TempDir, title: &str, body: &str) -> String {
    let out = cli()
        .arg("notes")
        .arg("create")
        .arg(title)
        .arg("--body")
        .arg(body)
        .arg("--vault")
        .arg(vault.path())
        .assert()
        .success();
    let stdout = String::from_utf8(out.get_output().stdout.clone()).unwrap();
    stdout
        .trim()
        .strip_prefix("created: ")
        .and_then(|rest| rest.split(" (id").next())
        .unwrap_or_else(|| panic!("unparseable create output: {stdout}"))
        .to_string()
}

fn run_tool(vault: &TempDir, id: &str, extra: &[&str]) -> assert_cmd::assert::Assert {
    let mut cmd = cli();
    cmd.arg("plugin")
        .arg("run")
        .arg(id)
        .arg("--vault")
        .arg(vault.path());
    for arg in extra {
        cmd.arg(arg);
    }
    cmd.assert()
}

#[test]
fn plugin_run_over_note_and_loose_text_is_deterministic() {
    let vault = fresh_vault();
    install_word_count(&vault, "word-count", "tool");
    let path = create_note(&vault, "Demo", "# T\n\none two three\n\n## Sub\n");

    let first = run_tool(&vault, "word-count", &["--note", &path]);
    let out1 = String::from_utf8(first.get_output().stdout.clone()).unwrap();
    assert_eq!(
        out1,
        format!("note: {path}\nwords: 7\nchars: 27\nheadings: 2\n"),
        "counts over the created note's body, note path echoed"
    );

    let second = run_tool(&vault, "word-count", &["--note", &path]);
    let out2 = String::from_utf8(second.get_output().stdout.clone()).unwrap();
    assert_eq!(out1, out2, "same note → byte-identical output across runs");

    run_tool(&vault, "word-count", &["--input", "one two three"])
        .success()
        .stdout("words: 3\nchars: 13\nheadings: 0\n");
}

#[test]
fn plugin_run_requires_exactly_one_of_note_or_input() {
    let vault = fresh_vault();
    install_word_count(&vault, "word-count", "tool");

    run_tool(&vault, "word-count", &[]).failure().code(2);
    run_tool(
        &vault,
        "word-count",
        &["--note", "Notes/x.md", "--input", "loose"],
    )
    .failure()
    .code(2);
}

#[test]
fn plugin_run_unknown_plugin_is_typed() {
    let vault = fresh_vault();
    install_word_count(&vault, "word-count", "tool");

    let out = run_tool(&vault, "ghost", &["--input", "text"]);
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    out.failure().code(1);
    assert!(
        stderr.contains("no loaded plugin") && stderr.contains("ghost"),
        "typed unknown-id failure, got: {stderr}"
    );
}

#[test]
fn plugin_run_missing_note_is_a_runtime_error() {
    let vault = fresh_vault();
    install_word_count(&vault, "word-count", "tool");

    let out = run_tool(&vault, "word-count", &["--note", "Notes/missing.md"]);
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    out.failure().code(1);
    assert!(
        stderr.contains("Notes/missing.md"),
        "the missing note is named, got: {stderr}"
    );
}

#[test]
fn plugin_run_on_a_non_vault_fails() {
    let tmp = tempfile::tempdir().expect("tempdir");

    let out = run_tool(&tmp, "word-count", &["--input", "text"]);
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    out.failure().code(1);
    assert!(
        stderr.contains("not an Itala vault"),
        "non-vault is named, got: {stderr}"
    );
}

#[test]
fn plugin_run_type_mismatch_is_typed() {
    let vault = fresh_vault();
    install_word_count(&vault, "plain.exporter", "exporter");

    let out = run_tool(&vault, "plain.exporter", &["--input", "text"]);
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    out.failure().code(1);
    assert!(
        stderr.contains("not a tool"),
        "the surface mismatch is named, got: {stderr}"
    );
}

#[test]
fn plugin_run_flattens_control_bytes_from_guest_output() {
    let vault = fresh_vault();
    install_word_count(&vault, "word-count", "tool");

    // An externally created file can carry control bytes in its name (the
    // M4 lesson); the vault still accepts it while a valid ULID segment
    // follows, and the tool echoes the note path — so the flattening has
    // a hook at the CLI boundary.
    std::fs::create_dir_all(vault.path().join("Notes")).unwrap();
    let evil = "Notes/evil\x1b[31m-01AAAAAAAAAAAAAAAAAAAAAAAA.md";
    std::fs::write(vault.path().join(evil), "one two\n").unwrap();

    let out = run_tool(&vault, "word-count", &["--note", evil]);
    let stdout = String::from_utf8(out.get_output().stdout.clone()).unwrap();
    out.success();
    assert_eq!(
        stdout,
        "note: Notes/evil[31m-01AAAAAAAAAAAAAAAAAAAAAAAA.md\nwords: 2\nchars: 8\nheadings: 0\n",
        "the echoed path arrives flattened: {stdout:?}"
    );
}

// ---- plugin exec (ext-command CM-2) ----

/// The pinned proving component built by `just build-plugins`.
const CMD_OUTLINE_COMPONENT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/itala-wasmtime/tests/fixtures/cmd_outline.wasm"
);

/// A typed manifest with explicit capabilities (the install-time consent).
fn manifest_caps(id: &str, plugin_type: &str, caps: &[&str]) -> String {
    let caps = caps
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "id = \"{id}\"\nversion = \"0.1.0\"\napi_range = \">=0.1, <2.0\"\nplugin_type = \"{plugin_type}\"\ncapabilities = [{caps}]\n"
    )
}

/// Installs the real cmd-outline component under `id`, signed, with
/// exactly `caps` granted.
fn install_cmd_outline(vault: &TempDir, id: &str, caps: &[&str]) {
    let component = std::fs::read(CMD_OUTLINE_COMPONENT).unwrap_or_else(|e| {
        panic!("cmd-outline component missing (run `just build-plugins`): {e}")
    });
    let bytes = itala_plugin_host::pack_package(
        &manifest_caps(id, "command", caps),
        &component,
        Some(&seed(3)),
    )
    .unwrap();
    let pkg = vault.path().join(format!("{id}.italapkg"));
    std::fs::write(&pkg, bytes).unwrap();
    run_install(vault, &pkg, &["--yes"]).success();
}

/// `plugin exec --vault <vault> <name> [args…]` — `--vault` must precede
/// the name; everything after it is the command's argv.
fn run_exec(vault: &TempDir, name: &str, args: &[&str]) -> assert_cmd::assert::Assert {
    let mut cmd = cli();
    cmd.arg("plugin")
        .arg("exec")
        .arg("--vault")
        .arg(vault.path())
        .arg(name);
    for arg in args {
        cmd.arg(arg);
    }
    cmd.assert()
}

#[test]
fn plugin_exec_prints_outline_and_passes_spaced_args_exactly() {
    let vault = fresh_vault();
    install_cmd_outline(&vault, "cmd-outline", &["vault.read"]);
    let path = create_note(&vault, "Demo", "# T\n\n## Sub one\n");

    let out = run_exec(&vault, "outline", &[&path]);
    out.success().stdout("T\n  Sub one\n");

    // A filename with a space crosses as ONE argv element, verbatim: the
    // vault has no slug constraint on direct-written files.
    std::fs::create_dir_all(vault.path().join("Notes")).unwrap();
    let spaced = "Notes/My Demo-01AAAAAAAAAAAAAAAAAAAAAAAA.md";
    std::fs::write(vault.path().join(spaced), "# Spaced\n").unwrap();
    run_exec(&vault, "outline", &[spaced])
        .success()
        .stdout("Spaced\n");
}

#[test]
fn plugin_exec_wrong_arg_count_is_the_plugins_usage_failure() {
    let vault = fresh_vault();
    install_cmd_outline(&vault, "cmd-outline", &["vault.read"]);

    let missing = run_exec(&vault, "outline", &[]);
    let stderr = String::from_utf8(missing.get_output().stderr.clone()).unwrap();
    missing.failure().code(2);
    assert!(
        stderr.contains("usage: outline <note-path>"),
        "the plugin's usage text shows, got: {stderr}"
    );

    let extra = run_exec(&vault, "outline", &["a", "b"]);
    extra.failure().code(2);
}

#[test]
fn plugin_exec_grant_deny_matrix_e2e() {
    // Same component, two installs: with the `vault.read` grant the
    // outline prints; without it the guest relays the typed denial as a
    // nonzero exit — the CLI survives both.
    let granted = fresh_vault();
    install_cmd_outline(&granted, "cmd-outline", &["vault.read"]);
    let path = create_note(&granted, "Demo", "# T\n\n## Sub\n");
    run_exec(&granted, "outline", &[&path])
        .success()
        .stdout("T\n  Sub\n");

    let denied = fresh_vault();
    install_cmd_outline(&denied, "cmd-outline", &[]);
    let path = create_note(&denied, "Demo", "# T\n");
    let out = run_exec(&denied, "outline", &[&path]);
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    out.failure().code(1).stdout("");
    assert!(
        stderr.contains("denied") && stderr.contains("vault.read"),
        "the typed denial names the capability, got: {stderr}"
    );
}

#[test]
fn plugin_exec_unknown_name_lists_installed_commands() {
    let vault = fresh_vault();
    install_cmd_outline(&vault, "cmd-outline", &["vault.read"]);

    let out = run_exec(&vault, "ghost", &[]);
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    out.failure().code(1);
    assert!(
        stderr.contains("no installed command named ghost"),
        "the unknown name is named, got: {stderr}"
    );
    assert!(
        stderr.contains("outline"),
        "the usage error lists the installed commands, got: {stderr}"
    );
}

#[test]
fn plugin_exec_flattens_control_bytes_from_guest_output() {
    let vault = fresh_vault();
    install_cmd_outline(&vault, "cmd-outline", &["vault.read"]);

    // A heading whose text carries an ANSI escape: the outline line the
    // guest emits must arrive flattened.
    std::fs::create_dir_all(vault.path().join("Notes")).unwrap();
    let evil = "Notes/evil-01AAAAAAAAAAAAAAAAAAAAAAAA.md";
    std::fs::write(vault.path().join(evil), "# evil\x1b[31m.md\n").unwrap();

    let out = run_exec(&vault, "outline", &[evil]);
    let stdout = String::from_utf8(out.get_output().stdout.clone()).unwrap();
    out.success();
    assert_eq!(
        stdout, "evil[31m.md\n",
        "the heading line arrives flattened: {stdout:?}"
    );
}
