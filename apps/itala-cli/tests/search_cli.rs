//! End-to-end `itala search` / `itala find` suite (search-cli SC-1…SC-3).
//!
//! Exercises the search command family as a user would: seed a vault
//! through `notes create`, then query it, quick-open it, and maintain the
//! index (`search rebuild` / `search stats`).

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

/// Creates a note, returning its vault-relative path from stdout.
fn create_note(vault: &TempDir, title: &str, body: &str) -> String {
    let out = cli()
        .arg("notes")
        .arg("create")
        .arg("--vault")
        .arg(vault.path())
        .arg("--body")
        .arg(body)
        .arg(title)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let line = String::from_utf8(out).expect("create output is UTF-8");
    line.trim()
        .strip_prefix("created: ")
        .and_then(|rest| rest.split(' ').next())
        .expect("path in create output")
        .to_string()
}

fn write_config(vault: &TempDir, text: &str) {
    let cfg = vault.path().join(".itala").join("config.toml");
    std::fs::write(&cfg, text).expect("write config");
}

/// Writes a `[storage.search]` section into the vault's config.
fn set_search_backend(vault: &TempDir, backend: &str) {
    write_config(
        vault,
        &format!("[storage.search]\nbackend = \"{backend}\"\n"),
    );
}

/// Asserts the files search store holds exactly `count` note records.
fn assert_store_count(vault: &TempDir, count: usize) {
    let store = vault.path().join(".itala").join("index").join("notes");
    let records = std::fs::read_dir(&store).expect("search store dir populated");
    assert_eq!(records.count(), count, "unexpected search store size");
}

// --- SC-1: wiring, help, backend selection --------------------------------

#[test]
fn help_renders_search_and_find() {
    let out = cli()
        .arg("--help")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8(out).expect("help is UTF-8");
    assert!(out.contains("search"), "search missing from help:\n{out}");
    assert!(out.contains("find"), "find missing from help:\n{out}");
    // The maintenance subcommands render under `search --help`.
    let sub = cli()
        .arg("search")
        .arg("--help")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let sub = String::from_utf8(sub).expect("search help is UTF-8");
    assert!(sub.contains("rebuild"), "rebuild missing:\n{sub}");
    assert!(sub.contains("stats"), "stats missing:\n{sub}");
}

#[test]
fn search_without_query_or_action_is_a_usage_error() {
    let tmp = fresh_vault();
    cli()
        .arg("search")
        .arg("--vault")
        .arg(tmp.path())
        .assert()
        .failure()
        .code(2);
}

#[test]
fn query_positional_and_maintenance_skeletons_dispatch() {
    let tmp = fresh_vault();
    // The positional query path…
    cli()
        .arg("search")
        .arg("--vault")
        .arg(tmp.path())
        .arg("anything")
        .assert()
        .success();
    // …and the maintenance subcommands.
    for sub in ["rebuild", "stats"] {
        cli()
            .arg("search")
            .arg("--vault")
            .arg(tmp.path())
            .arg(sub)
            .assert()
            .success();
    }
}

#[test]
fn find_skeleton_dispatches() {
    let tmp = fresh_vault();
    cli()
        .arg("find")
        .arg("--vault")
        .arg(tmp.path())
        .arg("foo")
        .assert()
        .success();
}

#[test]
fn default_backend_populates_search_store() {
    let tmp = fresh_vault();
    create_note(&tmp, "Hello", "some body text\n");
    cli()
        .arg("search")
        .arg("--vault")
        .arg(tmp.path())
        .arg("body")
        .assert()
        .success();
    assert_store_count(&tmp, 1);
}

#[test]
fn files_backend_populates_search_store() {
    let tmp = fresh_vault();
    set_search_backend(&tmp, "files");
    create_note(&tmp, "Hello", "some body text\n");
    cli()
        .arg("search")
        .arg("--vault")
        .arg(tmp.path())
        .arg("body")
        .assert()
        .success();
    assert_store_count(&tmp, 1);
}

#[test]
fn sqlite_backend_is_reserved() {
    let tmp = fresh_vault();
    set_search_backend(&tmp, "sqlite");
    cli()
        .arg("search")
        .arg("--vault")
        .arg(tmp.path())
        .arg("anything")
        .assert()
        .failure()
        .code(1)
        .stderr(predicates::str::contains(
            "\"sqlite\" search backend is reserved for a future adapter",
        ))
        .stderr(predicates::str::contains("\"files\""));
}

#[test]
fn non_string_backend_is_typed_error() {
    let tmp = fresh_vault();
    // A present-but-wrong-type value must not fall through to the
    // default: the config is broken, so the selector says so.
    write_config(&tmp, "[storage.search]\nbackend = 42\n");
    cli()
        .arg("search")
        .arg("--vault")
        .arg(tmp.path())
        .arg("anything")
        .assert()
        .failure()
        .stderr(predicates::str::contains("search backend must be a string"))
        .stderr(predicates::str::contains("\"files\""));
}

#[test]
fn unknown_backend_names_files_as_available() {
    let tmp = fresh_vault();
    set_search_backend(&tmp, "postgres");
    cli()
        .arg("search")
        .arg("--vault")
        .arg(tmp.path())
        .arg("anything")
        .assert()
        .failure()
        .stderr(predicates::str::contains(
            "unknown search backend \"postgres\"",
        ))
        .stderr(predicates::str::contains("\"files\""));
}
