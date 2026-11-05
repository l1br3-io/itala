//! `ToolRunner` (ext-tool TL-1): describe/run over installed Tool plugins —
//! mock-driven shapes and typed errors, output flattening, and one
//! real-guest E2E through the built word-count component.

use std::path::Path;
use std::sync::Arc;

use itala_kernel::PluginId;
use itala_kernel::bus::EventBus;
use itala_kernel::capability::CapabilityRegistry;
use itala_kernel::manifest::PluginType;
use itala_kernel::test_support::{MemoryVfs, MockWasmRuntime};
use itala_kernel::vfs::{DynVfs, into_dyn};
use itala_kernel::wasm::{ToolInput, ToolMeta, ToolOutput, WasmError, WasmRuntime};
use itala_plugin_host::WasmPluginHost;
use itala_plugin_host::install::{InstallOptions, install_package};
use itala_plugin_host::package::pack_package;
use itala_plugin_host::tool::{ToolRunError, ToolRunner};

fn manifest_toml(id: &str, plugin_type: &str, caps: &[&str]) -> String {
    let caps = caps
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "id = \"{id}\"\nversion = \"0.1.0\"\napi_range = \">=0.1, <2.0\"\nplugin_type = \"{plugin_type}\"\ncapabilities = [{caps}]\n"
    )
}

/// Installs a signed package into `plugins_dir` — the PK-1 consent path.
fn install_signed(plugins_dir: &Path, manifest: &str, component: &[u8], key: &[u8; 32]) {
    let bytes = pack_package(manifest, component, Some(key)).unwrap();
    install_package(
        &bytes,
        "local:test.italapkg",
        plugins_dir,
        InstallOptions::default(),
    )
    .unwrap();
}

/// A host over the mock runtime with an empty in-memory vault; the shared
/// scripted guest is returned for per-test scripting.
fn mock_host() -> (WasmPluginHost, Arc<MockWasmRuntime>) {
    let caps = Arc::new(CapabilityRegistry::new());
    let runtime = Arc::new(MockWasmRuntime::new());
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    let host = WasmPluginHost::new(
        EventBus::new(),
        caps,
        vfs,
        Arc::clone(&runtime) as Arc<dyn WasmRuntime>,
    );
    (host, runtime)
}

fn meta(id: &str) -> ToolMeta {
    ToolMeta {
        id: id.to_string(),
        name: format!("{id} tool"),
        description: format!("the {id} proving tool"),
    }
}

#[tokio::test]
async fn describe_lists_installed_tools_sorted_by_id() {
    let (mut host, runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("zeta", "tool", &[]),
        b"zeta-component",
        &[1; 32],
    );
    install_signed(
        tmp.path(),
        &manifest_toml("alpha", "tool", &[]),
        b"alpha-component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    // The mock hands every plugin the same scripted guest.
    runtime.guest().script_tool(
        meta("scripted"),
        ToolOutput {
            text: String::new(),
        },
    );

    let listed = ToolRunner::new(&host).describe().await;
    let ids: Vec<&str> = listed.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, vec!["alpha", "zeta"], "tools listed sorted by id");
    assert!(
        listed.iter().all(|(_, m)| m.id == "scripted"),
        "metadata comes from the guest's describe export"
    );
}

/// A runtime that fails with a scripted error for specific component
/// bytes and delegates everything else to the mock — so one sweep can mix
/// a failing plugin into a passing one.
struct ScriptedFailures {
    marker: &'static [u8],
    error: WasmError,
    inner: MockWasmRuntime,
}

#[async_trait::async_trait]
impl WasmRuntime for ScriptedFailures {
    async fn instantiate(
        &self,
        component: &itala_kernel::wasm::ComponentBytes,
        services: Arc<dyn itala_kernel::wasm::GuestHostServices>,
        budget: itala_kernel::wasm::ResourceBudget,
    ) -> Result<Box<dyn itala_kernel::wasm::GuestInstance>, WasmError> {
        if component.as_bytes() == self.marker {
            return Err(self.error.clone());
        }
        self.inner.instantiate(component, services, budget).await
    }
}

#[tokio::test]
async fn describe_skips_non_tool_and_failed_plugins() {
    let caps = Arc::new(CapabilityRegistry::new());
    let inner = MockWasmRuntime::new();
    inner.guest().script_tool(
        meta("tool.one"),
        ToolOutput {
            text: String::new(),
        },
    );
    let runtime = Arc::new(ScriptedFailures {
        marker: b"broken-component",
        error: WasmError::ComponentInvalid("bad magic".into()),
        inner,
    });
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    let mut host = WasmPluginHost::new(EventBus::new(), caps, vfs, runtime as Arc<dyn WasmRuntime>);

    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("tool.one", "tool", &[]),
        b"tool-component",
        &[1; 32],
    );
    install_signed(
        tmp.path(),
        &manifest_toml("plain.exporter", "exporter", &[]),
        b"exporter-component",
        &[1; 32],
    );
    install_signed(
        tmp.path(),
        &manifest_toml("broken", "tool", &[]),
        b"broken-component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    let listed = ToolRunner::new(&host).describe().await;
    let ids: Vec<&str> = listed.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["tool.one"],
        "only runnable tool-typed plugins list"
    );
}

#[tokio::test]
async fn run_returns_guest_output_and_is_deterministic() {
    let (mut host, runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("counter", "tool", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();
    runtime.guest().script_tool(
        meta("counter"),
        ToolOutput {
            text: "words: 3\nchars: \t19".into(),
        },
    );

    let runner = ToolRunner::new(&host);
    let input = ToolInput {
        text: "one two three".into(),
        note_path: None,
    };
    let first = runner
        .run(&PluginId::new("counter"), input.clone())
        .await
        .unwrap();
    let second = runner.run(&PluginId::new("counter"), input).await.unwrap();
    assert_eq!(first.text, "words: 3\nchars: \t19");
    assert_eq!(first, second, "same input → byte-identical output");
}

#[tokio::test]
async fn run_flattens_control_bytes_and_ansi_from_guest_text() {
    let (mut host, runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("echo", "tool", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();
    runtime.guest().script_tool(
        meta("echo"),
        ToolOutput {
            text: "note: Notes/evil\x1b[31m.md\r\nwords: 2".into(),
        },
    );

    let out = ToolRunner::new(&host)
        .run(
            &PluginId::new("echo"),
            ToolInput {
                text: String::new(),
                note_path: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        out.text, "note: Notes/evil[31m.md\nwords: 2",
        "ESC and CR dropped, tab kept, line structure kept"
    );
}

#[tokio::test]
async fn guest_error_text_is_flattened_too() {
    let (mut host, runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("failing", "tool", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();
    runtime
        .guest()
        .fail_next(WasmError::GuestError("bad \x1b[31minput".into()));

    let err = ToolRunner::new(&host)
        .run(
            &PluginId::new("failing"),
            ToolInput {
                text: String::new(),
                note_path: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(
        err,
        ToolRunError::Engine(WasmError::GuestError("bad [31minput".into())),
        "guest-authored error text is shown flattened, not raw"
    );
}

#[tokio::test]
async fn unknown_plugin_id_is_typed() {
    let (mut host, _runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    host.discover_and_load(tmp.path()).await.unwrap();

    let err = ToolRunner::new(&host)
        .run(
            &PluginId::new("test.missing"),
            ToolInput {
                text: String::new(),
                note_path: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(
        err,
        ToolRunError::UnknownPlugin(PluginId::new("test.missing"))
    );
}

#[tokio::test]
async fn non_tool_plugin_asked_to_run_is_typed() {
    let (mut host, _runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("plain.exporter", "exporter", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    let err = ToolRunner::new(&host)
        .run(
            &PluginId::new("plain.exporter"),
            ToolInput {
                text: String::new(),
                note_path: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(
        err,
        ToolRunError::NotATool {
            id: PluginId::new("plain.exporter"),
            plugin_type: PluginType::Exporter,
        },
        "the manifest's declared surface governs routing, before any guest call"
    );
}

#[tokio::test]
async fn failed_plugin_asked_to_run_is_typed_with_its_reason() {
    let caps = Arc::new(CapabilityRegistry::new());
    let runtime = Arc::new(MockWasmRuntime::with_instantiate_error(WasmError::Trap(
        "startup boom".into(),
    )));
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    let mut host = WasmPluginHost::new(EventBus::new(), caps, vfs, runtime as Arc<dyn WasmRuntime>);

    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("doomed", "tool", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    let err = ToolRunner::new(&host)
        .run(
            &PluginId::new("doomed"),
            ToolInput {
                text: String::new(),
                note_path: None,
            },
        )
        .await
        .unwrap_err();
    match err {
        ToolRunError::NotRunnable { id, reason } => {
            assert_eq!(id, PluginId::new("doomed"));
            assert!(
                reason.contains("startup boom"),
                "carries the load reason: {reason}"
            );
        }
        other => panic!("expected NotRunnable, got {other:?}"),
    }
}

#[tokio::test]
async fn engine_failure_is_typed() {
    let (mut host, runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("hungry", "tool", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();
    runtime.guest().script_tool(
        meta("hungry"),
        ToolOutput {
            text: String::new(),
        },
    );
    runtime.guest().fail_next(WasmError::FuelExhausted);

    let err = ToolRunner::new(&host)
        .run(
            &PluginId::new("hungry"),
            ToolInput {
                text: String::new(),
                note_path: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(err, ToolRunError::Engine(WasmError::FuelExhausted));
}

/// The note body the real-guest test counts: seven whitespace tokens (the
/// `#`/`##` markers count — the input is raw canonical Markdown, never a
/// parsed structure), two ATX headings, 27 chars.
const NOTE_BODY: &str = "# T\n\none two three\n\n## Sub\n";

#[tokio::test]
async fn real_word_count_guest_runs_end_to_end_and_is_deterministic() {
    // The committed proving component (kept fresh by `just build-plugins`,
    // single-sourced in the adapter's fixtures dir) installs as a signed
    // package, activates through the port, and counts a real note body.
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../itala-wasmtime/tests/fixtures/word_count.wasm");
    let component = std::fs::read(&fixture)
        .unwrap_or_else(|e| panic!("fixture component missing (run `just build-plugins`): {e}"));

    let caps = Arc::new(CapabilityRegistry::new());
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    let runtime = Arc::new(itala_wasmtime::WasmtimeRuntime::new().expect("engine constructs"));
    let mut host = WasmPluginHost::new(EventBus::new(), caps, vfs, runtime as Arc<dyn WasmRuntime>);

    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("word-count", "tool", &[]),
        &component,
        &[9; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    let runner = ToolRunner::new(&host);
    let listed = runner.describe().await;
    assert_eq!(
        listed.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
        vec!["word-count"],
        "the proving tool lists"
    );

    let input = ToolInput {
        text: NOTE_BODY.into(),
        note_path: Some("Notes/demo.md".into()),
    };
    let first = runner
        .run(&PluginId::new("word-count"), input.clone())
        .await
        .expect("real tool run");
    assert_eq!(
        first.text, "note: Notes/demo.md\nwords: 7\nchars: 27\nheadings: 2",
        "counts over the note body with the note path echoed"
    );

    let second = runner
        .run(&PluginId::new("word-count"), input)
        .await
        .expect("second run");
    assert_eq!(first, second, "same note → byte-identical output");
}
