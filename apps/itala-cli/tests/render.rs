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

/// Note content is untrusted (synced or imported vaults): terminal
/// control sequences planted in a note must never reach stdout. The
/// renderer's own SGR styling survives; everything copied out of the
/// note is sanitized.
#[test]
fn render_strips_terminal_escape_sequences_from_note_content() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("hostile.md");
    std::fs::write(
        &path,
        // OSC 52 clipboard-write attempt, a forged SGR color, and a C1
        // control, mixed into otherwise ordinary body text.
        "safe \u{1b}]52;c;aGVsbG8=\u{1b}\\ trailer \u{1b}[31mfake\u{1b}[0m end\u{9b}.\n",
    )
    .expect("write fixture");

    let output = cli()
        .arg("doc")
        .arg("render")
        .arg(&path)
        .output()
        .expect("run itala doc render");
    assert!(
        output.status.success(),
        "exit {:?}, stderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        !stdout.chars().any(|c| c.is_control() && c != '\n'),
        "control characters leaked to stdout: {stdout:?}"
    );
    // The visible text survives sanitization.
    for expected in ["safe", "trailer", "fake", "end"] {
        assert!(
            stdout.contains(expected),
            "missing {expected:?} in {stdout:?}"
        );
    }
}

/// A frontmatter-only note renders nothing: "frontmatter never renders"
/// holds even when the body is empty — the childless Document root must
/// clamp its own span below the body floor like every gap does, instead
/// of emitting the whole document (the YAML block included).
#[test]
fn render_frontmatter_only_note_is_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("fm-only.md");
    std::fs::write(&path, "---\ntitle: Only Frontmatter\n---\n").expect("write fixture");

    let output = cli()
        .arg("doc")
        .arg("render")
        .arg(&path)
        .output()
        .expect("run itala doc render");
    assert!(
        output.status.success(),
        "exit {:?}, stderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(stdout, "", "a frontmatter-only note must render nothing");
}
