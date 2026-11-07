//! `CommandRunner` (ext-command CM-1): describe/exec over installed
//! Command plugins — registration shape with built-in-verb collision
//! rejection, argv passthrough, exit-code mapping — and the module's
//! point: the same real guest succeeding with `vault.read` granted and
//! receiving the typed denial without it.

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use itala_kernel::PluginId;
use itala_kernel::bus::EventBus;
use itala_kernel::capability::CapabilityRegistry;
use itala_kernel::test_support::{MemoryVfs, MockGuestInstance, MockWasmRuntime};
use itala_kernel::vfs::{DynVfs, into_dyn};
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::wasm::{
    CommandInput, CommandOutput, CommandSpec, ComponentBytes, ExportInput, ExportOutput,
    ExporterMeta, GuestHostServices, GuestInstance, RenderInput, RenderedBlock, RendererClaim,
    ResourceBudget, ToolInput, ToolMeta, ToolOutput, WasmError, WasmRuntime,
};
use itala_plugin_host::WasmPluginHost;
use itala_plugin_host::command::{CommandRunError, CommandRunner};
use itala_plugin_host::install::{InstallOptions, install_package};
use itala_plugin_host::package::pack_package;

/// The built-in verbs the tests collide against (`find` is one in the CLI).
const BUILTIN_VERBS: &[&str] = &["find"];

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

fn spec(id: &str, name: &str) -> CommandSpec {
    CommandSpec {
        id: id.to_string(),
        name: name.into(),
        description: format!("the {name} proving command"),
    }
}

fn output(text: &str, exit_code: u32) -> CommandOutput {
    CommandOutput {
        text: text.into(),
        exit_code,
    }
}

#[tokio::test]
async fn describe_registers_commands_sorted_by_name() {
    let zzz = MockGuestInstance::new();
    zzz.script_command(spec("zzz", "zoom"), output("", 0));
    let aaa = MockGuestInstance::new();
    aaa.script_command(spec("aaa", "early"), output("", 0));
    let runtime = ByMarker {
        entries: vec![(b"zzz-component", zzz), (b"aaa-component", aaa)],
    };
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    let mut host = WasmPluginHost::new(
        EventBus::new(),
        Arc::new(CapabilityRegistry::new()),
        vfs,
        Arc::new(runtime) as Arc<dyn WasmRuntime>,
    );
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("zzz", "command", &[]),
        b"zzz-component",
        &[1; 32],
    );
    install_signed(
        tmp.path(),
        &manifest_toml("aaa", "command", &[]),
        b"aaa-component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    let listed = CommandRunner::new(&host).describe(BUILTIN_VERBS).await;
    let names: Vec<&str> = listed.iter().map(|c| c.spec.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["early", "zoom"],
        "registered set sorted by command name"
    );
    assert_eq!(
        listed[0].plugin,
        PluginId::new("aaa"),
        "each entry carries its providing plugin"
    );
}

#[tokio::test]
async fn describe_rejects_names_colliding_with_builtin_verbs() {
    let shadow = MockGuestInstance::new();
    shadow.script_command(spec("shadow", "find"), output("", 0));
    let honest = MockGuestInstance::new();
    honest.script_command(spec("honest", "seek"), output("", 0));
    let runtime = ByMarker {
        entries: vec![(b"shadow-component", shadow), (b"honest-component", honest)],
    };
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    let mut host = WasmPluginHost::new(
        EventBus::new(),
        Arc::new(CapabilityRegistry::new()),
        vfs,
        Arc::new(runtime) as Arc<dyn WasmRuntime>,
    );
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("shadow", "command", &[]),
        b"shadow-component",
        &[1; 32],
    );
    install_signed(
        tmp.path(),
        &manifest_toml("honest", "command", &[]),
        b"honest-component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    let listed = CommandRunner::new(&host).describe(BUILTIN_VERBS).await;
    let names: Vec<&str> = listed.iter().map(|c| c.spec.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["seek"],
        "a command naming a built-in verb is not registered"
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

#[async_trait]
impl WasmRuntime for ScriptedFailures {
    async fn instantiate(
        &self,
        component: &ComponentBytes,
        services: Arc<dyn GuestHostServices>,
        budget: ResourceBudget,
    ) -> Result<Box<dyn itala_kernel::wasm::GuestInstance>, WasmError> {
        if component.as_bytes() == self.marker {
            return Err(self.error.clone());
        }
        self.inner.instantiate(component, services, budget).await
    }
}

#[tokio::test]
async fn describe_skips_non_command_and_failed_plugins() {
    let caps = Arc::new(CapabilityRegistry::new());
    let inner = MockWasmRuntime::new();
    inner
        .guest()
        .script_command(spec("cmd.one", "one"), output("", 0));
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
        &manifest_toml("cmd.one", "command", &[]),
        b"cmd-component",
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
        &manifest_toml("broken", "command", &[]),
        b"broken-component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    let listed = CommandRunner::new(&host).describe(BUILTIN_VERBS).await;
    let names: Vec<&str> = listed.iter().map(|c| c.spec.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["one"],
        "only runnable command-typed plugins register"
    );
}

#[tokio::test]
async fn exec_routes_on_declared_name_and_passes_args_verbatim() {
    let (mut host, runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("cmd-outline", "command", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();
    runtime
        .guest()
        .script_command(spec("cmd-outline", "outline"), output("ran", 0));

    let out = CommandRunner::new(&host)
        .exec(
            "outline",
            &["a b".to_string(), "c".to_string()],
            BUILTIN_VERBS,
        )
        .await
        .unwrap();
    assert_eq!(out.text, "ran");
    assert_eq!(
        runtime.guest().last_command_args(),
        Some(vec!["a b".to_string(), "c".to_string()]),
        "argv crosses the boundary verbatim, spaces intact"
    );
}

#[tokio::test]
async fn exec_unknown_name_is_typed() {
    let (mut host, _runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    host.discover_and_load(tmp.path()).await.unwrap();

    let err = CommandRunner::new(&host)
        .exec("ghost", &[], BUILTIN_VERBS)
        .await
        .unwrap_err();
    assert_eq!(
        err,
        CommandRunError::UnknownCommand {
            name: "ghost".to_string()
        }
    );
}

#[tokio::test]
async fn exec_name_shadowing_a_builtin_verb_is_typed() {
    let (mut host, runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("shadow", "command", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();
    runtime
        .guest()
        .script_command(spec("shadow", "find"), output("", 0));

    let err = CommandRunner::new(&host)
        .exec("find", &[], BUILTIN_VERBS)
        .await
        .unwrap_err();
    assert_eq!(
        err,
        CommandRunError::NameCollision {
            name: "find".to_string(),
            plugin: PluginId::new("shadow"),
        },
        "the rejection names the command and the plugin that declared it"
    );
}

/// A runtime that hands each marker component its own guest instance, so
/// per-plugin behavior is distinguishable (the plain mock shares one).
struct ByMarker<G> {
    entries: Vec<(&'static [u8], G)>,
}

#[async_trait]
impl<G> WasmRuntime for ByMarker<G>
where
    G: GuestInstance + Clone + Send + Sync + 'static,
{
    async fn instantiate(
        &self,
        component: &ComponentBytes,
        _services: Arc<dyn GuestHostServices>,
        _budget: ResourceBudget,
    ) -> Result<Box<dyn itala_kernel::wasm::GuestInstance>, WasmError> {
        let guest = self
            .entries
            .iter()
            .find(|(marker, _)| component.as_bytes() == *marker)
            .map(|(_, guest)| guest.clone())
            .ok_or(WasmError::AbiMismatch)?;
        Ok(Box::new(guest))
    }
}

/// A guest whose `describe_command` serves the scripted inner mock while
/// `run_command` fails with a fixed error — the shape the runner's
/// describe-then-run flow needs (the shared mock's one-shot `fail_next`
/// would be consumed by the describe).
#[derive(Clone)]
struct RunFails {
    inner: MockGuestInstance,
    error: WasmError,
}

#[async_trait]
impl GuestInstance for RunFails {
    async fn describe_tool(&self) -> Result<ToolMeta, WasmError> {
        self.inner.describe_tool().await
    }

    async fn run_tool(&self, input: ToolInput) -> Result<ToolOutput, WasmError> {
        self.inner.run_tool(input).await
    }

    async fn describe_exporter(&self) -> Result<ExporterMeta, WasmError> {
        self.inner.describe_exporter().await
    }

    async fn run_exporter(&self, input: ExportInput) -> Result<ExportOutput, WasmError> {
        self.inner.run_exporter(input).await
    }

    async fn describe_command(&self) -> Result<CommandSpec, WasmError> {
        self.inner.describe_command().await
    }

    async fn run_command(&self, _input: CommandInput) -> Result<CommandOutput, WasmError> {
        Err(self.error.clone())
    }

    async fn describe_renderer(&self) -> Result<RendererClaim, WasmError> {
        self.inner.describe_renderer().await
    }

    async fn run_renderer(&self, input: RenderInput) -> Result<RenderedBlock, WasmError> {
        self.inner.run_renderer(input).await
    }
}

#[tokio::test]
async fn exec_duplicate_names_resolve_to_the_lowest_plugin_id() {
    // Duplicate command names are not a spec case; this pins the module's
    // determinism rule — the lowest plugin id wins — so routing can never
    // depend on HashMap iteration order.
    let late = MockGuestInstance::new();
    late.script_command(spec("bbb", "dup"), output("from-bbb", 0));
    let early = MockGuestInstance::new();
    early.script_command(spec("aaa", "dup"), output("from-aaa", 0));
    let runtime = ByMarker {
        entries: vec![(b"bbb-component", late), (b"aaa-component", early)],
    };
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    let mut host = WasmPluginHost::new(
        EventBus::new(),
        Arc::new(CapabilityRegistry::new()),
        vfs,
        Arc::new(runtime) as Arc<dyn WasmRuntime>,
    );

    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("bbb", "command", &[]),
        b"bbb-component",
        &[1; 32],
    );
    install_signed(
        tmp.path(),
        &manifest_toml("aaa", "command", &[]),
        b"aaa-component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    let out = CommandRunner::new(&host)
        .exec("dup", &[], BUILTIN_VERBS)
        .await
        .unwrap();
    assert_eq!(
        out.text, "from-aaa",
        "lowest plugin id wins, deterministically"
    );
}

#[tokio::test]
async fn exec_flattens_control_bytes_and_keeps_the_exit_code() {
    let (mut host, runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("chatty", "command", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();
    runtime
        .guest()
        .script_command(spec("chatty", "chatty"), output("evil\x1b[31m.md\r\nok", 3));

    let out = CommandRunner::new(&host)
        .exec("chatty", &[], BUILTIN_VERBS)
        .await
        .unwrap();
    assert_eq!(
        out.text, "evil[31m.md\nok",
        "guest text arrives flattened; ESC and CR die, line structure stays"
    );
    assert_eq!(out.exit_code, 3, "the exit code passes through untouched");
}

#[tokio::test]
async fn guest_error_text_is_flattened_too() {
    // `exec` resolves the name through `describe` before running, which
    // would consume the mock's one-shot `fail_next` — so the failing
    // guest's describe stays scripted while its run fails.
    let inner = MockGuestInstance::new();
    inner.script_command(spec("failing", "failing"), output("", 0));
    let runtime = ByMarker {
        entries: vec![(
            b"component",
            RunFails {
                inner,
                error: WasmError::GuestError("bad \x1b[31minput".into()),
            },
        )],
    };
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    let mut host = WasmPluginHost::new(
        EventBus::new(),
        Arc::new(CapabilityRegistry::new()),
        vfs,
        Arc::new(runtime) as Arc<dyn WasmRuntime>,
    );
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("failing", "command", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    let err = CommandRunner::new(&host)
        .exec("failing", &[], BUILTIN_VERBS)
        .await
        .unwrap_err();
    assert_eq!(
        err,
        CommandRunError::Engine(WasmError::GuestError("bad [31minput".into())),
        "guest-authored error text is shown flattened, not raw"
    );
}

#[tokio::test]
async fn engine_failure_is_typed() {
    let inner = MockGuestInstance::new();
    inner.script_command(spec("hungry", "hungry"), output("", 0));
    let runtime = ByMarker {
        entries: vec![(
            b"component",
            RunFails {
                inner,
                error: WasmError::FuelExhausted,
            },
        )],
    };
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    let mut host = WasmPluginHost::new(
        EventBus::new(),
        Arc::new(CapabilityRegistry::new()),
        vfs,
        Arc::new(runtime) as Arc<dyn WasmRuntime>,
    );
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("hungry", "command", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    let err = CommandRunner::new(&host)
        .exec("hungry", &[], BUILTIN_VERBS)
        .await
        .unwrap_err();
    assert_eq!(err, CommandRunError::Engine(WasmError::FuelExhausted));
}

/// A `tracing` subscriber that records the `action` field of every audit
/// event, so audit emission is asserted, not assumed.
#[derive(Default)]
struct AuditLog {
    actions: std::sync::Mutex<Vec<&'static str>>,
}

struct AuditCapture {
    log: Arc<AuditLog>,
}

impl tracing::Subscriber for AuditCapture {
    fn enabled(&self, meta: &tracing::Metadata<'_>) -> bool {
        meta.target() == itala_plugin_host::audit::AUDIT_TARGET
    }

    fn new_span(&self, _attrs: &tracing::span::Attributes<'_>) -> tracing::Id {
        tracing::Id::from_u64(1)
    }

    fn record(&self, _span: &tracing::Id, _values: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _span: &tracing::Id, _follows: &tracing::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let mut visitor = ActionVisitor::default();
        event.record(&mut visitor);
        if let Some(action) = visitor.action {
            self.log.actions.lock().expect("audit log").push(action);
        }
    }

    fn enter(&self, _span: &tracing::Id) {}
    fn exit(&self, _span: &tracing::Id) {}
}

#[derive(Default)]
struct ActionVisitor {
    action: Option<&'static str>,
}

impl tracing::field::Visit for ActionVisitor {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == "action" {
            // The audit module only ever writes the three literal actions.
            self.action = match value {
                "grant" => Some("grant"),
                "use" => Some("use"),
                "deny" => Some("deny"),
                _ => None,
            };
        }
    }

    fn record_debug(&mut self, _field: &tracing::field::Field, _value: &dyn std::fmt::Debug) {}
}

/// The note the outline is rendered from: three ATX levels deep.
const DEMO_NOTE: &str = "# T\n\none\n\n## Sub\n\n### Deep\n";

/// The pinned proving component built by `just build-plugins`.
const CMD_OUTLINE_COMPONENT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../itala-wasmtime/tests/fixtures/cmd_outline.wasm"
);

/// Loads one host over the real engine with cmd-outline installed under
/// `caps` (the install-time consent) into a fresh plugins dir.
async fn real_host(vfs: &Arc<dyn DynVfs>, caps: &[&str]) -> WasmPluginHost {
    let component = std::fs::read(CMD_OUTLINE_COMPONENT).unwrap_or_else(|e| {
        panic!("cmd-outline component missing (run `just build-plugins`): {e}")
    });
    let runtime = Arc::new(itala_wasmtime::WasmtimeRuntime::new().expect("engine constructs"));
    let mut host = WasmPluginHost::new(
        EventBus::new(),
        Arc::new(CapabilityRegistry::new()),
        Arc::clone(vfs),
        runtime as Arc<dyn WasmRuntime>,
    );
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("cmd-outline", "command", caps),
        &component,
        &[9; 32],
    );
    host.discover_and_load(tmp.path())
        .await
        .expect("real host loads");
    host
}

#[tokio::test]
async fn real_cmd_outline_grant_deny_matrix() {
    // The module's point: the SAME component succeeds with `vault.read`
    // granted and receives the typed denial without it — with both
    // outcomes audited.
    let log = Arc::new(AuditLog::default());
    let _guard = tracing::subscriber::set_default(AuditCapture {
        log: Arc::clone(&log),
    });

    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    vfs.write(
        &VfsPath::new("Notes/demo.md").unwrap(),
        Bytes::from_static(DEMO_NOTE.as_bytes()),
    )
    .await
    .unwrap();

    // Granted: the outline prints from a real note read through the WIT
    // import.
    let granted = real_host(&vfs, &["vault.read"]).await;
    let out = CommandRunner::new(&granted)
        .exec("outline", &["Notes/demo.md".to_string()], BUILTIN_VERBS)
        .await
        .expect("granted outline runs");
    assert_eq!(
        out.text, "T\n  Sub\n    Deep",
        "the heading tree indents two spaces per level below # "
    );
    assert_eq!(out.exit_code, 0);

    // Denied: no `vault.read` in the install record → the guest sees the
    // typed host-error and reports it as a nonzero exit.
    let denied = real_host(&vfs, &[]).await;
    let out = CommandRunner::new(&denied)
        .exec("outline", &["Notes/demo.md".to_string()], BUILTIN_VERBS)
        .await
        .expect("the guest reports the denial as a command outcome");
    assert_eq!(out.exit_code, 1, "denied → nonzero exit");
    assert!(
        out.text.contains("denied") && out.text.contains("vault.read"),
        "the denial text names the capability, got: {}",
        out.text
    );

    // The audit trail shows the denied call alongside the granted one.
    let actions = log.actions.lock().expect("audit log").clone();
    assert_eq!(
        actions.as_slice(),
        ["grant", "use", "deny"],
        "grant at load, use on the granted read, deny on the ungranted one"
    );
}
