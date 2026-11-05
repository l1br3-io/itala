//! WASM plugin lifecycle wiring: activation through the port, failure
//! isolation across the sweep, audit of privileged calls — all
//! mock-driven except the one real-guest integration test at the bottom.

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use itala_kernel::PluginId;
use itala_kernel::bus::EventBus;
use itala_kernel::capability::{Capability, CapabilityRegistry};
use itala_kernel::events::KernelEvent;
use itala_kernel::test_support::{MemoryVfs, MockWasmRuntime};
use itala_kernel::vfs::{DynVfs, into_dyn};
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::wasm::{
    ComponentBytes, GuestHostServices, HostCallError, ResourceBudget, WasmError, WasmRuntime,
};
use itala_plugin_host::WasmPluginHost;
use itala_plugin_host::install::{InstallOptions, install_package};
use itala_plugin_host::package::pack_package;

fn manifest_toml(id: &str, api_range: &str, capabilities: &[&str]) -> String {
    let caps = capabilities
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "id = \"test.{id}\"\nversion = \"0.1.0\"\napi_range = \"{api_range}\"\nplugin_type = \"tool\"\ncapabilities = [{caps}]\n"
    )
}

/// Installs a fake plugin directory: manifest plus a `plugin.wasm` whose
/// bytes are the marker (the mock runtimes key on them).
fn install(dir: &Path, id: &str, api_range: &str, caps: &[&str], marker: &[u8]) {
    let pdir = dir.join(id);
    std::fs::create_dir_all(&pdir).unwrap();
    std::fs::write(pdir.join("plugin.toml"), manifest_toml(id, api_range, caps)).unwrap();
    std::fs::write(pdir.join("plugin.wasm"), marker).unwrap();
}

/// Installs a signed package into `plugins_dir` — the consent path.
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

fn host_for(
    bus: &EventBus,
    caps: &Arc<CapabilityRegistry>,
    runtime: Arc<dyn WasmRuntime>,
) -> WasmPluginHost {
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    WasmPluginHost::new(bus.clone(), Arc::clone(caps), vfs, runtime)
}

/// A runtime that fails with a scripted error for specific component
/// bytes and delegates everything else to the mock — so one sweep can mix
/// failing and succeeding plugins.
struct ScriptedFailures {
    failures: Vec<(&'static [u8], WasmError)>,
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
        if let Some((_, error)) = self
            .failures
            .iter()
            .find(|(marker, _)| component.as_bytes() == *marker)
        {
            return Err(error.clone());
        }
        self.inner.instantiate(component, services, budget).await
    }
}

#[tokio::test]
async fn wasm_plugin_activates_through_the_port_with_grants_and_event() {
    let bus = EventBus::new();
    let mut subscriber = bus.subscribe();
    let caps = Arc::new(CapabilityRegistry::new());
    let runtime = Arc::new(MockWasmRuntime::new());
    let mut host = host_for(&bus, &caps, Arc::clone(&runtime) as Arc<dyn WasmRuntime>);

    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("hello", ">=0.1, <2.0", &["vault.read"]),
        b"component-bytes",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();

    let id = PluginId::new("test.hello");
    let listed = host.list();
    assert_eq!(listed.len(), 1, "exactly one plugin listed");
    assert_eq!(listed[0].0, id, "the fixture plugin activates");
    assert!(listed[0].1.is_active());
    assert_eq!(
        subscriber.recv().await.unwrap(),
        KernelEvent::PluginLoaded { id: id.clone() },
        "activation publishes PluginLoaded"
    );
    assert!(
        caps.has(&id, &Capability::vault_read()),
        "manifest capabilities are granted at load"
    );
    assert!(host.guest(&id).is_some(), "the guest handle is exposed");
    assert_eq!(
        runtime.last_budget(),
        Some(ResourceBudget::default()),
        "the host passes its budget through the port"
    );
}

#[tokio::test]
async fn incompatible_manifest_does_not_abort_discovery() {
    let bus = EventBus::new();
    let caps = Arc::new(CapabilityRegistry::new());
    let mut host = host_for(
        &bus,
        &caps,
        Arc::new(MockWasmRuntime::new()) as Arc<dyn WasmRuntime>,
    );

    let tmp = tempfile::tempdir().unwrap();
    install(tmp.path(), "stale", ">=9.0", &[], b"stale-bytes");
    install(tmp.path(), "good", ">=0.1, <2.0", &[], b"good-bytes");
    host.discover_and_load(tmp.path()).await.unwrap();

    let listed: Vec<PluginId> = host.list().into_iter().map(|(id, _)| id).collect();
    assert_eq!(listed, vec![PluginId::new("test.good")]);
    assert!(host.manifest(&PluginId::new("test.stale")).is_none());
}

#[tokio::test]
async fn corrupt_and_trapped_plugins_fail_without_aborting_the_sweep() {
    let bus = EventBus::new();
    let caps = Arc::new(CapabilityRegistry::new());
    let runtime = Arc::new(ScriptedFailures {
        failures: vec![
            (
                b"corrupt-bytes".as_slice(),
                WasmError::ComponentInvalid("bad magic".into()),
            ),
            (
                b"trapped-bytes".as_slice(),
                WasmError::Trap("unreachable".into()),
            ),
        ],
        inner: MockWasmRuntime::new(),
    });
    let mut host = host_for(&bus, &caps, runtime as Arc<dyn WasmRuntime>);

    let tmp = tempfile::tempdir().unwrap();
    install(tmp.path(), "corrupt", ">=0.1, <2.0", &[], b"corrupt-bytes");
    install(tmp.path(), "trapped", ">=0.1, <2.0", &[], b"trapped-bytes");
    install(tmp.path(), "good", ">=0.1, <2.0", &[], b"good-bytes");
    host.discover_and_load(tmp.path()).await.unwrap();

    let status = |host: &WasmPluginHost, id: &str| {
        host.list()
            .into_iter()
            .find(|(pid, _)| pid.as_str() == format!("test.{id}"))
            .map_or_else(|| panic!("plugin {id} was not loaded"), |(_, s)| s)
    };
    let corrupt = status(&host, "corrupt");
    assert!(
        corrupt.is_failed(),
        "corrupt component is Failed: {corrupt:?}"
    );
    let trapped = status(&host, "trapped");
    assert!(
        trapped.is_failed(),
        "trapped startup is Failed: {trapped:?}"
    );
    assert!(
        status(&host, "good").is_active(),
        "the sweep continued past both failures"
    );
    assert!(host.guest(&PluginId::new("test.corrupt")).is_none());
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

#[tokio::test]
async fn audit_records_privileged_calls_granted_and_denied() {
    // current-thread runtime: the thread-local default subscriber set here
    // observes every await resumption in this test.
    let log = Arc::new(AuditLog::default());
    let _guard = tracing::subscriber::set_default(AuditCapture {
        log: Arc::clone(&log),
    });

    let caps = Arc::new(CapabilityRegistry::new());
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    vfs.write(&VfsPath::new("note.md").unwrap(), Bytes::from_static(b"hi"))
        .await
        .unwrap();

    let granted = PluginId::new("test.granted");
    caps.grant(granted.clone(), Capability::vault_read());
    let denied = PluginId::new("test.denied");

    let granted_services =
        itala_plugin_host::GuestServices::new(granted, Arc::clone(&caps), Arc::clone(&vfs));
    let bytes = granted_services
        .read_vault_file("note.md")
        .await
        .expect("granted read succeeds");
    assert_eq!(bytes, Bytes::from_static(b"hi"));

    let denied_services = itala_plugin_host::GuestServices::new(denied, caps, vfs);
    let err = denied_services
        .read_vault_file("note.md")
        .await
        .expect_err("denied read fails");
    assert!(matches!(err, HostCallError::Denied(_)), "got {err:?}");

    let actions = log.actions.lock().expect("audit log").clone();
    assert_eq!(
        actions.as_slice(),
        ["use", "deny"],
        "the granted call audits as use, the denied one as deny"
    );
}

#[tokio::test]
async fn real_guest_activates_and_reads_the_vault_end_to_end() {
    // The one real-engine integration: the committed fixture component
    // (kept fresh by `just build-plugins`, single-sourced in the adapter's
    // fixtures dir) activates through the port and reads the vault under
    // its grant.
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../itala-wasmtime/tests/fixtures/fixture_hello.wasm");
    let component =
        ComponentBytes::from(std::fs::read(&fixture).unwrap_or_else(|e| {
            panic!("fixture component missing (run `just build-plugins`): {e}")
        }));

    let bus = EventBus::new();
    let caps = Arc::new(CapabilityRegistry::new());
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    vfs.write(
        &VfsPath::new("notes/demo.md").unwrap(),
        Bytes::from_static(b"one two three four five"),
    )
    .await
    .unwrap();

    let runtime = Arc::new(itala_wasmtime::WasmtimeRuntime::new().expect("engine constructs"));
    let mut host = WasmPluginHost::new(
        bus.clone(),
        Arc::clone(&caps),
        Arc::clone(&vfs),
        runtime as Arc<dyn WasmRuntime>,
    );

    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("hello", ">=0.1, <2.0", &["vault.read"]),
        component.as_bytes(),
        &[7; 32],
    );

    host.discover_and_load(tmp.path()).await.unwrap();

    let guest = host
        .guest(&PluginId::new("test.hello"))
        .expect("real fixture activated");
    let out = guest
        .run_tool(itala_kernel::wasm::ToolInput {
            text: String::new(),
            note_path: Some("notes/demo.md".into()),
        })
        .await
        .expect("real tool run");
    assert_eq!(out.text, "notes/demo.md: 5 words");
}

#[tokio::test]
async fn grants_come_from_the_install_record_not_the_on_disk_manifest() {
    let bus = EventBus::new();
    let caps = Arc::new(CapabilityRegistry::new());
    let mut host = host_for(
        &bus,
        &caps,
        Arc::new(MockWasmRuntime::new()) as Arc<dyn WasmRuntime>,
    );

    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("hello", ">=0.1, <2.0", &["vault.read"]),
        b"component-bytes",
        &[1; 32],
    );

    // Tamper with the installed manifest's requested capabilities after
    // the fact: the durable consent record, not the manifest, governs.
    let manifest_path = tmp.path().join("test.hello").join("plugin.toml");
    let tampered = std::fs::read_to_string(&manifest_path).unwrap().replace(
        "capabilities = [\"vault.read\"]",
        "capabilities = [\"vault.read\", \"vault.write\"]",
    );
    std::fs::write(&manifest_path, tampered).unwrap();

    // A hand-dropped plugin with no install record at all.
    install(
        tmp.path(),
        "drifter",
        ">=0.1, <2.0",
        &["vault.read"],
        b"drift-bytes",
    );

    host.discover_and_load(tmp.path()).await.unwrap();

    let recorded = PluginId::new("test.hello");
    assert!(caps.has(&recorded, &Capability::vault_read()));
    assert!(
        !caps.has(&recorded, &Capability::vault_write()),
        "editing the manifest after install must not grant anything"
    );
    let drifter = PluginId::new("test.drifter");
    assert!(
        !caps.has(&drifter, &Capability::vault_read()),
        "a plugin without an install record gets no grants"
    );
    // Both still loaded (grant shape is policy, not loadability).
    assert!(host.guest(&recorded).is_some());
    assert!(host.guest(&drifter).is_some());
}
