//! `ExporterRunner` (ext-export XP-1): describe/export over installed
//! Exporter plugins — mock-driven shapes and typed errors, byte-passthrough
//! (the artifact is never post-processed), metadata flattening, and one
//! real-guest E2E through the built export-txt component.

use std::path::Path;
use std::sync::Arc;

use itala_kernel::PluginId;
use itala_kernel::bus::EventBus;
use itala_kernel::capability::CapabilityRegistry;
use itala_kernel::manifest::PluginType;
use itala_kernel::test_support::{MemoryVfs, MockWasmRuntime};
use itala_kernel::vfs::{DynVfs, into_dyn};
use itala_kernel::wasm::{ExportInput, ExportOutput, ExporterMeta, WasmError, WasmRuntime};
use itala_plugin_host::WasmPluginHost;
use itala_plugin_host::exporter::{ExportRunError, ExporterRunner};
use itala_plugin_host::install::{InstallOptions, install_package};
use itala_plugin_host::package::pack_package;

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

fn meta(id: &str) -> ExporterMeta {
    ExporterMeta {
        id: id.to_string(),
        name: format!("{id} exporter"),
        description: format!("the {id} proving exporter"),
    }
}

fn bytes_output() -> ExportOutput {
    ExportOutput {
        data: b"\x1b[31mraw \tbytes \rkept\x00".to_vec(),
        media_type: "text/plain".into(),
        extension: "txt".into(),
    }
}

#[tokio::test]
async fn describe_lists_installed_exporters_sorted_by_id() {
    let (mut host, runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("zeta", "exporter", &[]),
        b"zeta-component",
        &[1; 32],
    );
    install_signed(
        tmp.path(),
        &manifest_toml("alpha", "exporter", &[]),
        b"alpha-component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    // The mock hands every plugin the same scripted guest.
    runtime
        .guest()
        .script_exporter(meta("scripted"), bytes_output());

    let listed = ExporterRunner::new(&host).describe().await;
    let ids: Vec<&str> = listed.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, vec!["alpha", "zeta"], "exporters listed sorted by id");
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
async fn describe_skips_non_exporter_and_failed_plugins() {
    let caps = Arc::new(CapabilityRegistry::new());
    let inner = MockWasmRuntime::new();
    inner
        .guest()
        .script_exporter(meta("fmt.one"), bytes_output());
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
        &manifest_toml("fmt.one", "exporter", &[]),
        b"exporter-component",
        &[1; 32],
    );
    install_signed(
        tmp.path(),
        &manifest_toml("plain.tool", "tool", &[]),
        b"tool-component",
        &[1; 32],
    );
    install_signed(
        tmp.path(),
        &manifest_toml("broken", "exporter", &[]),
        b"broken-component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    let listed = ExporterRunner::new(&host).describe().await;
    let ids: Vec<&str> = listed.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["fmt.one"],
        "only runnable exporter-typed plugins list"
    );
}

#[tokio::test]
async fn export_passes_bytes_through_untouched_and_is_deterministic() {
    let (mut host, runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("fmt", "exporter", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();
    runtime.guest().script_exporter(meta("fmt"), bytes_output());

    let runner = ExporterRunner::new(&host);
    let input = ExportInput {
        note: "# T\n\nbody\n".into(),
        options: Vec::new(),
    };
    let first = runner
        .export(&PluginId::new("fmt"), input.clone())
        .await
        .unwrap();
    let second = runner.export(&PluginId::new("fmt"), input).await.unwrap();
    assert_eq!(
        first.data, b"\x1b[31mraw \tbytes \rkept\x00",
        "the artifact bytes are the artifact: ESC, tab, CR, NUL all pass through"
    );
    assert_eq!(first, second, "same note → byte-identical output");
}

#[tokio::test]
async fn guest_metadata_is_flattened_but_bytes_are_not() {
    let (mut host, runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("fmt", "exporter", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();
    runtime.guest().script_exporter(
        meta("fmt"),
        ExportOutput {
            data: b"\x1bkeep\x1b".to_vec(),
            media_type: "text/\x1b[31mplain".into(),
            extension: "tx\rt".into(),
        },
    );

    let out = ExporterRunner::new(&host)
        .export(
            &PluginId::new("fmt"),
            ExportInput {
                note: String::new(),
                options: Vec::new(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        out.media_type, "text/[31mplain",
        "metadata is status-line text: flattened"
    );
    assert_eq!(
        out.extension, "txt",
        "metadata is status-line text: flattened"
    );
    assert_eq!(out.data, b"\x1bkeep\x1b", "the bytes stay raw");
}

#[tokio::test]
async fn guest_error_text_is_flattened() {
    let (mut host, runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("failing", "exporter", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();
    runtime
        .guest()
        .fail_next(WasmError::GuestError("bad \x1b[31minput".into()));

    let err = ExporterRunner::new(&host)
        .export(
            &PluginId::new("failing"),
            ExportInput {
                note: String::new(),
                options: Vec::new(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(
        err,
        ExportRunError::Engine(WasmError::GuestError("bad [31minput".into())),
        "guest-authored error text is shown flattened, not raw"
    );
}

#[tokio::test]
async fn unknown_plugin_id_is_typed() {
    let (mut host, _runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    host.discover_and_load(tmp.path()).await.unwrap();

    let err = ExporterRunner::new(&host)
        .export(
            &PluginId::new("test.missing"),
            ExportInput {
                note: String::new(),
                options: Vec::new(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(
        err,
        ExportRunError::UnknownPlugin(PluginId::new("test.missing"))
    );
}

#[tokio::test]
async fn non_exporter_plugin_asked_to_export_is_typed() {
    let (mut host, _runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("plain.tool", "tool", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    let err = ExporterRunner::new(&host)
        .export(
            &PluginId::new("plain.tool"),
            ExportInput {
                note: String::new(),
                options: Vec::new(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(
        err,
        ExportRunError::NotAnExporter {
            id: PluginId::new("plain.tool"),
            plugin_type: PluginType::Tool,
        },
        "the manifest's declared surface governs routing, before any guest call"
    );
}

#[tokio::test]
async fn failed_plugin_asked_to_export_is_typed_with_its_reason() {
    let caps = Arc::new(CapabilityRegistry::new());
    let runtime = Arc::new(MockWasmRuntime::with_instantiate_error(WasmError::Trap(
        "startup boom".into(),
    )));
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    let mut host = WasmPluginHost::new(EventBus::new(), caps, vfs, runtime as Arc<dyn WasmRuntime>);

    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("doomed", "exporter", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    let err = ExporterRunner::new(&host)
        .export(
            &PluginId::new("doomed"),
            ExportInput {
                note: String::new(),
                options: Vec::new(),
            },
        )
        .await
        .unwrap_err();
    match err {
        ExportRunError::NotRunnable { id, reason } => {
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
        &manifest_toml("hungry", "exporter", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();
    runtime
        .guest()
        .script_exporter(meta("hungry"), bytes_output());
    runtime.guest().fail_next(WasmError::FuelExhausted);

    let err = ExporterRunner::new(&host)
        .export(
            &PluginId::new("hungry"),
            ExportInput {
                note: String::new(),
                options: Vec::new(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(err, ExportRunError::Engine(WasmError::FuelExhausted));
}

/// The note body the real-guest test exports: ATX headings, prose, an
/// inline link, a wiki link with alias, and a fenced block with an info
/// string.
const NOTE_BODY: &str = "# Title\n\nSee [the docs](https://example.com/docs) and [[notes/other|Other]].\n\n## Sub\n\n```rust\nlet x = 1;\n```\n\ndone.\n";

/// What export-txt makes of [`NOTE_BODY`]: heading markers and both link
/// syntaxes gone, fence marker lines collapsed to empty lines (their
/// newline stays, keeping the note's line structure); prose, code body,
/// and line structure kept.
const EXPECTED_TEXT: &str = "Title\n\nSee the docs and Other.\n\nSub\n\n\nlet x = 1;\n\n\ndone.\n";

#[tokio::test]
async fn real_export_txt_guest_exports_end_to_end_and_is_deterministic() {
    // The committed proving component (kept fresh by `just build-plugins`,
    // single-sourced in the adapter's fixtures dir) installs as a signed
    // package, activates through the port, and exports a real note body.
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../itala-wasmtime/tests/fixtures/export_txt.wasm");
    let component = std::fs::read(&fixture)
        .unwrap_or_else(|e| panic!("fixture component missing (run `just build-plugins`): {e}"));

    let caps = Arc::new(CapabilityRegistry::new());
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    let runtime = Arc::new(itala_wasmtime::WasmtimeRuntime::new().expect("engine constructs"));
    let mut host = WasmPluginHost::new(EventBus::new(), caps, vfs, runtime as Arc<dyn WasmRuntime>);

    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("export-txt", "exporter", &[]),
        &component,
        &[9; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    let runner = ExporterRunner::new(&host);
    let listed = runner.describe().await;
    assert_eq!(
        listed.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
        vec!["export-txt"],
        "the proving exporter lists"
    );

    let input = ExportInput {
        note: NOTE_BODY.into(),
        options: Vec::new(),
    };
    let first = runner
        .export(&PluginId::new("export-txt"), input.clone())
        .await
        .expect("real export run");
    assert_eq!(first.media_type, "text/plain");
    assert_eq!(first.extension, "txt");
    assert_eq!(
        first.data,
        EXPECTED_TEXT.as_bytes(),
        "markdown stripped to plain text, prose and line structure kept"
    );

    let second = runner
        .export(&PluginId::new("export-txt"), input)
        .await
        .expect("second run");
    assert_eq!(first, second, "same note → byte-identical output");
}

#[tokio::test]
async fn lying_manifest_fails_the_exporter_abi_typed() {
    // The word-count component under an exporter manifest: the manifest
    // routes it into ExporterRunner, the real engine answers with the
    // typed AbiMismatch — never a panic, never partial bytes.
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
        &manifest_toml("liar", "exporter", &[]),
        &component,
        &[9; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    let err = ExporterRunner::new(&host)
        .export(
            &PluginId::new("liar"),
            ExportInput {
                note: String::new(),
                options: Vec::new(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(
        err,
        ExportRunError::Engine(WasmError::AbiMismatch),
        "a component that fails the exporter ABI is a typed failure"
    );
}
