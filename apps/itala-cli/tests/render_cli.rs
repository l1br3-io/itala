//! End-to-end `itala doc render` + renderer-plugin suite (ext-render
//! RN-2): claimed blocks render through the installed plugin, everything
//! else is untouched (the no-regression pin), control bytes flatten, and
//! a dying renderer degrades to built-in styling — rendering never fails
//! because a plugin did.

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
const RENDER_BOX_COMPONENT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/itala-wasmtime/tests/fixtures/render_box.wasm"
);

/// The pinned adversarial compute guest, installed under a lying
/// renderer manifest: it fails the renderer ABI at describe, so nothing
/// it could do would ever run.
const FIXTURE_LOOP_COMPONENT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/itala-wasmtime/tests/fixtures/fixture_loop.wasm"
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

fn install_render_box(vault: &TempDir) {
    install_component(vault, RENDER_BOX_COMPONENT, "render-box", "renderer");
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

/// Renders `note` (vault-relative, resolved onto the local filesystem
/// where `doc render` reads it) against `vault`'s installed plugins,
/// returning the captured (stdout, stderr) pair with the exit status
/// asserted.
fn render(vault: &TempDir, note: &str) -> (String, String) {
    let path = vault.path().join(note);
    let out = cli()
        .arg("doc")
        .arg("render")
        .arg(&path)
        .arg("--vault")
        .arg(vault.path())
        .output()
        .expect("run itala doc render");
    assert!(
        out.status.success(),
        "exit {:?}, stderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    (
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

/// A note exercising a claimed tag (`box`), an unclaimed one (`rust`),
/// and ordinary styled constructs around them.
const MIXED_BODY: &str = "# Title\n\n```box\nhello\n```\n\nSee [docs](https://example.com).\n\n```rust\nlet x = 1;\n```\n";

#[test]
fn claimed_block_renders_framed_while_everything_else_is_untouched() {
    let vault = fresh_vault();
    install_render_box(&vault);
    let note = create_note(&vault, "Demo", MIXED_BODY);

    let (stdout, _stderr) = render(&vault, &note);
    assert!(
        stdout.contains("+-------+\n| hello |\n+-------+"),
        "the box block renders as the plugin's ASCII frame: {stdout:?}"
    );
    assert!(
        !stdout.contains("```box"),
        "the fence markers of a claimed block are gone"
    );
    assert!(
        stdout.contains("\x1b[1m# Title\n\x1b[0m"),
        "the heading keeps its built-in bold styling: {stdout:?}"
    );
    assert!(
        stdout.contains("\x1b[2m```rust\nlet x = 1;\n```\n\x1b[0m"),
        "the unclaimed rust block takes exactly the built-in dim path: {stdout:?}"
    );
    assert!(
        stdout.contains("\x1b[94m[docs](https://example.com)\x1b[0m"),
        "the link keeps its built-in blue styling: {stdout:?}"
    );
}

#[test]
fn no_regression_pin_unclaimed_note_is_byte_identical_with_the_plugin_installed() {
    let vault = fresh_vault();
    // No plugins yet: this is pre-M5 rendering.
    let plain_body =
        "# Title\n\nSome *emphasis* and a `code span`.\n\n```rust\nlet x = 1;\n```\n\n> quote\n";
    let note = create_note(&vault, "Plain", plain_body);
    let (before, _) = render(&vault, &note);

    // With render-box installed the same note must render byte-identical
    // — installing a renderer may not perturb unclaimed output.
    install_render_box(&vault);
    let (after, _) = render(&vault, &note);
    assert_eq!(
        before, after,
        "plugin installed, unclaimed note → byte-identical output"
    );
}

#[test]
fn control_bytes_in_a_claimed_block_flatten() {
    let vault = fresh_vault();
    install_render_box(&vault);
    // A planted SGR sequence and a CR inside the claimed block: they
    // cross into the guest and come back framed — flattened at the host
    // boundary before the terminal can see them.
    let note = create_note(&vault, "Hostile", "```box\nevil\x1b[31m.md\r\nok\n```\n");
    let (stdout, _) = render(&vault, &note);

    assert!(
        !stdout.chars().any(|c| c.is_control() && c != '\n'),
        "control bytes leaked to stdout: {stdout:?}"
    );
    assert!(
        stdout.contains("+--------------+\n| evil[31m.md |\n| ok           |\n+--------------+"),
        "the visible text survives, framed and padded to the longest line: {stdout:?}"
    );
}

/// Body big enough that the guest cannot frame it inside any budget:
/// input plus framed output necessarily exceed the 64 MiB memory cap
/// (and fuel trips first for byte-wise work) — whichever fires, the
/// failure is typed and the block degrades to built-in styling.
#[test]
fn budget_death_degrades_to_builtin_styling_with_a_warning() {
    let vault = fresh_vault();
    install_render_box(&vault);
    let hostile = tempfile::tempdir().expect("tempdir");
    let path = hostile.path().join("huge.md");
    let mut note = String::with_capacity(40 * 1024 * 1024);
    note.push_str("```box\n");
    note.push_str(&"a".repeat(40 * 1024 * 1024));
    note.push_str("\n```\n");
    std::fs::write(&path, note).expect("write hostile note");

    let out = cli()
        .arg("doc")
        .arg("render")
        .arg(&path)
        .arg("--vault")
        .arg(vault.path())
        .output()
        .expect("run itala doc render");
    assert!(
        out.status.success(),
        "rendering never fails because a plugin did; exit {:?}, stderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        stdout.contains("```box") && !stdout.contains("| a"),
        "the block took the built-in path, not the frame"
    );
    assert!(
        stderr.contains("box"),
        "the degradation says which tag fell back: {stderr}"
    );
}

#[test]
fn describe_failure_degrades_silently_to_builtin_styling() {
    let vault = fresh_vault();
    // A lying manifest: the component speaks the tool world, so the
    // renderer describe fails and the plugin claims nothing — the note
    // still renders, exactly as built-in.
    install_component(&vault, FIXTURE_LOOP_COMPONENT, "lying", "renderer");
    let note = create_note(&vault, "Lying", "```box\nhello\n```\n");

    let (stdout, _stderr) = render(&vault, &note);
    assert!(
        stdout.contains("\x1b[2m```box\nhello\n```\n\x1b[0m"),
        "the block takes the built-in dim path, byte-for-byte: {stdout:?}"
    );
}
