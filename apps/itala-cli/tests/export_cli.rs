//! End-to-end `itala export` suite (ext-export XP-2): plugin exporters by
//! id, stdout artifact vs stderr status, `--out` verified by hash,
//! unknown-format usage error listing what *is* available, exit taxonomy.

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

/// The pinned proving component built by `just build-plugins`.
const EXPORT_TXT_COMPONENT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/itala-wasmtime/tests/fixtures/export_txt.wasm"
);

/// The pinned word-count component, used as a wrong-surface installation.
const WORD_COUNT_COMPONENT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/itala-wasmtime/tests/fixtures/word_count.wasm"
);

fn manifest(id: &str, plugin_type: &str) -> String {
    format!(
        "id = \"{id}\"\nversion = \"0.1.0\"\napi_range = \">=0.1, <2.0\"\nplugin_type = \"{plugin_type}\"\ncapabilities = []\n"
    )
}

/// Installs a real component under `id`, signed, no grants.
fn install_component(vault: &TempDir, component_path: &str, id: &str, plugin_type: &str) {
    let component = std::fs::read(component_path)
        .unwrap_or_else(|e| panic!("component missing (run `just build-plugins`): {e}"));
    let bytes =
        itala_plugin_host::pack_package(&manifest(id, plugin_type), &component, Some(&seed(3)))
            .unwrap();
    let pkg = vault.path().join(format!("{id}.italapkg"));
    std::fs::write(&pkg, bytes).unwrap();
    cli()
        .arg("plugin")
        .arg("install")
        .arg(&pkg)
        .arg("--vault")
        .arg(vault.path())
        .arg("--yes")
        .assert()
        .success();
}

fn install_export_txt(vault: &TempDir) {
    install_component(vault, EXPORT_TXT_COMPONENT, "export-txt", "exporter");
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

/// One note exercising every strip rule: ATX headings, both link syntaxes,
/// and a fenced block with an info string.
const NOTE_BODY: &str = "# Title\n\nSee [the docs](https://example.com/docs) and [[notes/other|Other]].\n\n## Sub\n\n```rust\nlet x = 1;\n```\n\ndone.\n";

/// What export-txt makes of [`NOTE_BODY`] (fence marker lines collapse to
/// empty lines, their newline stays — line structure preserved).
const EXPECTED_TEXT: &str = "Title\n\nSee the docs and Other.\n\nSub\n\n\nlet x = 1;\n\n\ndone.\n";

fn export(vault: &TempDir, format: &str, note: &str, extra: &[&str]) -> assert_cmd::assert::Assert {
    let mut cmd = cli();
    cmd.arg("export")
        .arg(format)
        .arg(note)
        .arg("--vault")
        .arg(vault.path());
    for arg in extra {
        cmd.arg(arg);
    }
    cmd.assert()
}

#[test]
fn export_writes_artifact_to_stdout_and_status_to_stderr() {
    let vault = fresh_vault();
    install_export_txt(&vault);
    let note = create_note(&vault, "Demo", NOTE_BODY);

    // Stdout is the artifact, exactly — the status line lives on stderr
    // so it can never corrupt the bytes.
    let first = export(&vault, "export-txt", &note, &[]);
    let stdout = String::from_utf8(first.get_output().stdout.clone()).unwrap();
    let stderr = String::from_utf8(first.get_output().stderr.clone()).unwrap();
    first.success();
    assert_eq!(
        stdout, EXPECTED_TEXT,
        "stdout carries the plain-text artifact and nothing else"
    );
    assert!(
        stderr.contains("export-txt") && stderr.contains("text/plain") && stderr.contains("stdout"),
        "status names format, media type, destination: {stderr}"
    );

    let second = export(&vault, "export-txt", &note, &[]);
    assert_eq!(
        String::from_utf8(second.get_output().stdout.clone()).unwrap(),
        stdout,
        "same note → byte-identical output across runs"
    );
}

#[test]
fn export_out_file_content_verified_by_hash() {
    let vault = fresh_vault();
    install_export_txt(&vault);
    let note = create_note(&vault, "Demo", NOTE_BODY);
    let out = vault.path().with_file_name("exported-note.txt");

    let result = export(
        &vault,
        "export-txt",
        &note,
        &["--out", out.to_str().expect("tempdir is UTF-8")],
    );
    let stderr = String::from_utf8(result.get_output().stderr.clone()).unwrap();
    result.success();
    assert_eq!(std::fs::read(&out).unwrap(), EXPECTED_TEXT.as_bytes());
    let file_hash = blake3::hash(&std::fs::read(&out).unwrap());
    let expect_hash = blake3::hash(EXPECTED_TEXT.as_bytes());
    assert_eq!(file_hash, expect_hash, "--out content verified by hash");
    assert!(
        stderr.contains("exported-note.txt"),
        "status names the destination: {stderr}"
    );
}

#[test]
fn unknown_format_is_a_usage_error_listing_what_is_available() {
    let vault = fresh_vault();
    install_export_txt(&vault);
    let note = create_note(&vault, "Demo", NOTE_BODY);

    let out = export(&vault, "nope", &note, &[]);
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    out.failure().code(2);
    assert!(
        stderr.contains("nope") && stderr.contains("export-txt"),
        "names the unknown format and what *is* available: {stderr}"
    );
}

#[test]
fn unknown_format_with_nothing_installed_names_the_empty_set() {
    let vault = fresh_vault();
    let note = create_note(&vault, "Demo", NOTE_BODY);

    let out = export(&vault, "nope", &note, &[]);
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    out.failure().code(2);
    assert!(
        stderr.contains("no formats available"),
        "no built-ins and no exporters is said out loud: {stderr}"
    );
}

#[test]
fn missing_note_is_a_typed_runtime_error() {
    let vault = fresh_vault();
    install_export_txt(&vault);

    let out = export(&vault, "export-txt", "Notes/missing.md", &[]);
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    out.failure().code(1);
    assert!(
        stderr.contains("Notes/missing.md"),
        "the missing note is named: {stderr}"
    );
}

#[test]
fn export_on_a_non_vault_fails() {
    let tmp = tempfile::tempdir().expect("tempdir");
    std::fs::write(tmp.path().join("loose.md"), "text\n").unwrap();

    let out = export(&tmp, "export-txt", "loose.md", &[]);
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    out.failure().code(1);
    assert!(
        stderr.contains("not an Itala vault"),
        "non-vault is named: {stderr}"
    );
}

#[test]
fn wrong_surface_plugin_is_typed() {
    let vault = fresh_vault();
    install_component(&vault, WORD_COUNT_COMPONENT, "word-count", "tool");
    let note = create_note(&vault, "Demo", NOTE_BODY);

    let out = export(&vault, "word-count", &note, &[]);
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    out.failure().code(1);
    assert!(
        stderr.contains("not an exporter"),
        "the surface mismatch is named: {stderr}"
    );
}

#[test]
fn out_inside_itala_is_refused() {
    let vault = fresh_vault();
    install_export_txt(&vault);
    let note = create_note(&vault, "Demo", NOTE_BODY);
    let inside = vault.path().join(".itala").join("leak.txt");

    let out = export(
        &vault,
        "export-txt",
        &note,
        &["--out", inside.to_str().unwrap()],
    );
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    out.failure().code(1);
    assert!(
        stderr.contains(".itala"),
        "the refusal names the boundary: {stderr}"
    );
    assert!(!inside.exists(), "nothing was written");
}
