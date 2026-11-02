//! Golden-output tests for `itala doc render` (M2 DR-3): the ANSI
//! reference consumer over the shared corpus, via `assert_cmd`.

use std::path::PathBuf;

use assert_cmd::Command;

fn cli() -> Command {
    Command::cargo_bin("itala").expect("itala binary built")
}

/// The shared corpus in `itala-note` (same fixtures as the IR snapshots).
const FIXTURES: &[&str] = &[
    "headings",
    "emphasis",
    "code",
    "lists",
    "blockquote",
    "table",
    "links-images",
    "links-extended",
    "multibyte",
    "frontmatter",
    "wikilinks",
    "embeds",
    "tags",
    "extensions-multibyte",
];

fn fixture_path(name: &str) -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("../../crates/itala-note/tests/corpus");
    p.push(format!("{name}.md"));
    p
}

/// One golden ANSI snapshot per corpus fixture: exit success, stdout
/// captured to a snapshot string.
#[test]
fn corpus_golden_output() {
    for name in FIXTURES {
        let output = cli()
            .arg("doc")
            .arg("render")
            .arg(fixture_path(name))
            .output()
            .expect("run itala doc render");
        assert!(
            output.status.success(),
            "{name}: exit {:?}, stderr: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let mut settings = insta::Settings::clone_current();
        settings.set_snapshot_suffix(*name);
        settings.bind(|| insta::assert_snapshot!(stdout));
    }
}

/// A missing file is a user-facing error: non-zero exit, a diagnostic on
/// stderr — never a panic.
#[test]
fn render_missing_file_errors_user_facing() {
    cli()
        .arg("doc")
        .arg("render")
        .arg("/nonexistent/itala-note.md")
        .assert()
        .failure()
        .stderr(predicates::str::contains(
            "reading /nonexistent/itala-note.md",
        ));
}

/// A path that is not a readable file (a directory) fails the same way.
#[test]
fn render_directory_errors_user_facing() {
    cli()
        .arg("doc")
        .arg("render")
        .arg(fixture_path(".").parent().expect("corpus dir"))
        .assert()
        .failure()
        .stderr(predicates::str::contains("reading"));
}
