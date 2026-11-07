//! `RendererRunner` (ext-render RN-1): tag claims and block rendering over
//! installed Renderer plugins — exact-over-prefix routing, disjoint-tag
//! coexistence, mandatory-a11y enforcement, guest-text flattening — and
//! the module's point: the real render-box guest round-trips a block to
//! its framed text deterministically.

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use itala_kernel::PluginId;
use itala_kernel::bus::EventBus;
use itala_kernel::capability::CapabilityRegistry;
use itala_kernel::test_support::{MemoryVfs, MockGuestInstance};
use itala_kernel::vfs::{DynVfs, into_dyn};
use itala_kernel::wasm::{
    A11y, CommandInput, CommandOutput, CommandSpec, ComponentBytes, ExportInput, ExportOutput,
    ExporterMeta, GuestHostServices, GuestInstance, RenderInput, RenderedBlock, RendererClaim,
    ResourceBudget, ToolInput, ToolMeta, ToolOutput, WasmError, WasmRuntime,
};
use itala_plugin_host::WasmPluginHost;
use itala_plugin_host::install::{InstallOptions, install_package};
use itala_plugin_host::package::pack_package;
use itala_plugin_host::renderer::{RenderRunError, RendererRunner};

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
fn mock_host() -> (WasmPluginHost, Arc<MockRuntime>) {
    let runtime = Arc::new(MockRuntime::new());
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    let host = WasmPluginHost::new(
        EventBus::new(),
        Arc::new(CapabilityRegistry::new()),
        vfs,
        Arc::clone(&runtime) as Arc<dyn WasmRuntime>,
    );
    (host, runtime)
}

fn claim(tag: &str) -> RendererClaim {
    RendererClaim {
        info_tag: tag.to_string(),
    }
}

fn rendered(text: &str, role: &str, label: &str) -> RenderedBlock {
    RenderedBlock {
        text: text.to_string(),
        a11y: A11y {
            role: role.to_string(),
            label: label.to_string(),
        },
    }
}

/// A runtime that hands each marker component its own guest instance, so
/// per-plugin behavior is distinguishable (the plain mock shares one).
struct ByMarker {
    entries: Vec<(&'static [u8], MockGuestInstance)>,
}

#[async_trait]
impl WasmRuntime for ByMarker {
    async fn instantiate(
        &self,
        component: &ComponentBytes,
        _services: Arc<dyn GuestHostServices>,
        _budget: ResourceBudget,
    ) -> Result<Box<dyn GuestInstance>, WasmError> {
        let guest = self
            .entries
            .iter()
            .find(|(marker, _)| component.as_bytes() == *marker)
            .map(|(_, guest)| guest.clone())
            .ok_or(WasmError::AbiMismatch)?;
        Ok(Box::new(guest))
    }
}

/// A mock runtime serving per-marker guests plus a shared guest for
/// anything unmarked (the single-plugin tests).
struct MockRuntime {
    by_marker: ByMarker,
    shared: MockGuestInstance,
}

impl MockRuntime {
    fn new() -> Self {
        Self {
            by_marker: ByMarker {
                entries: Vec::new(),
            },
            shared: MockGuestInstance::new(),
        }
    }

    /// The guest every unmarked component receives.
    const fn guest(&self) -> &MockGuestInstance {
        &self.shared
    }
}

#[async_trait]
impl WasmRuntime for MockRuntime {
    async fn instantiate(
        &self,
        component: &ComponentBytes,
        _services: Arc<dyn GuestHostServices>,
        _budget: ResourceBudget,
    ) -> Result<Box<dyn GuestInstance>, WasmError> {
        match self
            .by_marker
            .entries
            .iter()
            .find(|(marker, _)| component.as_bytes() == *marker)
        {
            Some((_, guest)) => Ok(Box::new(guest.clone())),
            None => Ok(Box::new(self.shared.clone())),
        }
    }
}

/// A guest whose `describe_renderer` serves the scripted inner mock while
/// `run_renderer` fails with a fixed error — the describe-then-run flow
/// would otherwise consume the mock's one-shot `fail_next` at describe.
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

    async fn run_command(&self, input: CommandInput) -> Result<CommandOutput, WasmError> {
        self.inner.run_command(input).await
    }

    async fn describe_renderer(&self) -> Result<RendererClaim, WasmError> {
        self.inner.describe_renderer().await
    }

    async fn run_renderer(&self, _input: RenderInput) -> Result<RenderedBlock, WasmError> {
        Err(self.error.clone())
    }
}

/// A runtime serving [`RunFails`] guests for marked components and the
/// shared mock for everything else.
struct FailingByMarker {
    entries: Vec<(&'static [u8], RunFails)>,
    shared: MockGuestInstance,
}

#[async_trait]
impl WasmRuntime for FailingByMarker {
    async fn instantiate(
        &self,
        component: &ComponentBytes,
        _services: Arc<dyn GuestHostServices>,
        _budget: ResourceBudget,
    ) -> Result<Box<dyn GuestInstance>, WasmError> {
        match self
            .entries
            .iter()
            .find(|(marker, _)| component.as_bytes() == *marker)
        {
            Some((_, guest)) => Ok(Box::new(guest.clone())),
            None => Ok(Box::new(self.shared.clone())),
        }
    }
}

/// Installs one renderer-typed plugin per `(id, marker)` pair and loads
/// them all into a host over `runtime`.
async fn host_with(
    runtime: Arc<dyn WasmRuntime>,
    plugins: &[(&str, &'static [u8])],
) -> WasmPluginHost {
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    let mut host = WasmPluginHost::new(
        EventBus::new(),
        Arc::new(CapabilityRegistry::new()),
        vfs,
        runtime,
    );
    let tmp = tempfile::tempdir().unwrap();
    for (id, marker) in plugins {
        install_signed(
            tmp.path(),
            &manifest_toml(id, "renderer", &[]),
            marker,
            &[1; 32],
        );
    }
    host.discover_and_load(tmp.path()).await.unwrap();
    host
}

#[tokio::test]
async fn describe_lists_claims_sorted_and_skips_other_surfaces() {
    let exact = MockGuestInstance::new();
    exact.script_renderer(claim("zzz"), rendered("", "img", "z"));
    let tool_guest = MockGuestInstance::new();
    tool_guest.script_tool(
        ToolMeta {
            id: "tool".into(),
            name: "Tool".into(),
            description: String::new(),
        },
        ToolOutput {
            text: String::new(),
        },
    );
    let runtime = MockRuntime {
        by_marker: ByMarker {
            entries: vec![(b"zzz-component", exact), (b"tool-component", tool_guest)],
        },
        shared: MockGuestInstance::new(),
    };
    let host = host_with(
        Arc::new(runtime),
        &[
            ("tool.one", b"tool-component"),
            ("rend.zzz", b"zzz-component"),
        ],
    )
    .await;

    let listed = RendererRunner::new(&host).describe().await;
    assert_eq!(
        listed,
        vec![itala_plugin_host::renderer::RegisteredRenderer {
            plugin: PluginId::new("rend.zzz"),
            claim: claim("zzz"),
        }],
        "only renderer-typed plugins register, each with its live claim"
    );
}

#[tokio::test]
async fn describe_rejects_the_empty_claim() {
    // An empty claim would prefix-match every tag in existence — it is an
    // invalid registration, not a claim on bare fences.
    let empty = MockGuestInstance::new();
    empty.script_renderer(claim(""), rendered("", "img", "e"));
    let honest = MockGuestInstance::new();
    honest.script_renderer(claim("box"), rendered("", "img", "b"));
    let runtime = MockRuntime {
        by_marker: ByMarker {
            entries: vec![(b"empty-component", empty), (b"box-component", honest)],
        },
        shared: MockGuestInstance::new(),
    };
    let host = host_with(
        Arc::new(runtime),
        &[
            ("rend.empty", b"empty-component"),
            ("rend.box", b"box-component"),
        ],
    )
    .await;

    let listed = RendererRunner::new(&host).describe().await;
    assert_eq!(
        listed.len(),
        1,
        "the empty claim is rejected, the honest one registers"
    );
    assert_eq!(listed[0].claim, claim("box"));
}

#[tokio::test]
async fn exact_claim_beats_prefix_claim() {
    let exact = MockGuestInstance::new();
    exact.script_renderer(claim("box"), rendered("from-exact", "img", "exact"));
    let prefix = MockGuestInstance::new();
    prefix.script_renderer(claim("bo"), rendered("from-prefix", "img", "prefix"));
    let runtime = MockRuntime {
        by_marker: ByMarker {
            entries: vec![(b"exact-component", exact), (b"prefix-component", prefix)],
        },
        shared: MockGuestInstance::new(),
    };
    let host = host_with(
        Arc::new(runtime),
        &[
            ("rend.exact", b"exact-component"),
            ("rend.pre", b"prefix-component"),
        ],
    )
    .await;

    let out = RendererRunner::new(&host).render("box", "b").await.unwrap();
    assert_eq!(out.text, "from-exact", "the exact claim wins routing");
}

#[tokio::test]
async fn prefix_claim_matches_when_no_exact_claim_exists() {
    let prefix = MockGuestInstance::new();
    prefix.script_renderer(claim("bo"), rendered("from-prefix", "img", "prefix"));
    let runtime = MockRuntime {
        by_marker: ByMarker {
            entries: vec![(b"prefix-component", prefix)],
        },
        shared: MockGuestInstance::new(),
    };
    let host = host_with(Arc::new(runtime), &[("rend.pre", b"prefix-component")]).await;

    // The full info string is offered; routing derives the tag word.
    let out = RendererRunner::new(&host)
        .render("box width=3", "b")
        .await
        .unwrap();
    assert_eq!(out.text, "from-prefix");
}

#[tokio::test]
async fn disjoint_claims_coexist() {
    let boxr = MockGuestInstance::new();
    boxr.script_renderer(claim("box"), rendered("boxed", "img", "box"));
    let mer = MockGuestInstance::new();
    mer.script_renderer(claim("mermaid"), rendered("drawn", "img", "mermaid"));
    let runtime = MockRuntime {
        by_marker: ByMarker {
            entries: vec![(b"box-component", boxr), (b"mer-component", mer)],
        },
        shared: MockGuestInstance::new(),
    };
    let host = host_with(
        Arc::new(runtime),
        &[
            ("rend.box", b"box-component"),
            ("rend.mer", b"mer-component"),
        ],
    )
    .await;

    let runner = RendererRunner::new(&host);
    assert_eq!(runner.render("box", "b").await.unwrap().text, "boxed");
    assert_eq!(runner.render("mermaid", "m").await.unwrap().text, "drawn");
}

#[tokio::test]
async fn equal_length_prefix_claims_resolve_to_the_lowest_plugin_id() {
    // The determinism rule mirrors the command surface's duplicate-name
    // rule: routing can never depend on iteration order.
    let late = MockGuestInstance::new();
    late.script_renderer(claim("bo"), rendered("from-bbb", "img", "b"));
    let early = MockGuestInstance::new();
    early.script_renderer(claim("bo"), rendered("from-aaa", "img", "a"));
    let runtime = MockRuntime {
        by_marker: ByMarker {
            entries: vec![(b"bbb-component", late), (b"aaa-component", early)],
        },
        shared: MockGuestInstance::new(),
    };
    let host = host_with(
        Arc::new(runtime),
        &[
            ("rend.bbb", b"bbb-component"),
            ("rend.aaa", b"aaa-component"),
        ],
    )
    .await;

    let out = RendererRunner::new(&host).render("box", "b").await.unwrap();
    assert_eq!(out.text, "from-aaa", "lowest plugin id wins the prefix tie");
}

#[tokio::test]
async fn unclaimed_tag_never_dispatches() {
    let (mut host, runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("rend.box", "renderer", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();
    runtime
        .guest()
        .script_renderer(claim("box"), rendered("boxed", "img", "box"));

    // Had the block dispatched, the scripted guest would have answered
    // `Ok("boxed")`; the typed NoRenderer is the proof it never ran.
    let err = RendererRunner::new(&host)
        .render("rust", "fn main() {}")
        .await;
    assert_eq!(
        err,
        Err(RenderRunError::NoRenderer {
            info_tag: "rust".to_string()
        }),
        "an unclaimed tag is a typed non-dispatch"
    );
}

#[tokio::test]
async fn missing_a11y_metadata_is_a_typed_rejection() {
    let no_role = MockGuestInstance::new();
    no_role.script_renderer(claim("box"), rendered("text", "", "labeled"));
    let no_label = MockGuestInstance::new();
    no_label.script_renderer(claim("dia"), rendered("text", "img", ""));
    let runtime = MockRuntime {
        by_marker: ByMarker {
            entries: vec![(b"role-component", no_role), (b"label-component", no_label)],
        },
        shared: MockGuestInstance::new(),
    };
    let host = host_with(
        Arc::new(runtime),
        &[
            ("rend.norole", b"role-component"),
            ("rend.nolabel", b"label-component"),
        ],
    )
    .await;

    let runner = RendererRunner::new(&host);
    assert_eq!(
        runner.render("box", "b").await.unwrap_err(),
        RenderRunError::MissingA11y {
            plugin: PluginId::new("rend.norole")
        },
        "an empty role is missing metadata, never a default"
    );
    assert_eq!(
        runner.render("dia", "d").await.unwrap_err(),
        RenderRunError::MissingA11y {
            plugin: PluginId::new("rend.nolabel")
        },
        "an empty label is missing metadata, never a default"
    );
}

#[tokio::test]
async fn rendered_text_and_a11y_strings_are_flattened() {
    let (mut host, runtime) = mock_host();
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("rend.chatty", "renderer", &[]),
        b"component",
        &[1; 32],
    );
    host.discover_and_load(tmp.path()).await.unwrap();
    runtime.guest().script_renderer(
        claim("box"),
        RenderedBlock {
            text: "evil\x1b[31mframe\r\nok".into(),
            a11y: A11y {
                role: "figure\x1b]52".into(),
                label: "le\rbel\x07".into(),
            },
        },
    );

    let out = RendererRunner::new(&host).render("box", "b").await.unwrap();
    assert_eq!(out.text, "evil[31mframe\nok", "ESC and CR die in the text");
    assert_eq!(out.a11y.role, "figure]52", "the role is flattened too");
    assert_eq!(out.a11y.label, "lebel", "and the label");
}

#[tokio::test]
async fn guest_error_text_is_flattened() {
    let inner = MockGuestInstance::new();
    inner.script_renderer(claim("box"), rendered("", "img", "b"));
    let runtime = FailingByMarker {
        entries: vec![(
            b"component",
            RunFails {
                inner,
                error: WasmError::GuestError("bad \x1b[31minput".into()),
            },
        )],
        shared: MockGuestInstance::new(),
    };
    let host = host_with(Arc::new(runtime), &[("rend.bad", b"component")]).await;

    let err = RendererRunner::new(&host)
        .render("box", "b")
        .await
        .unwrap_err();
    assert_eq!(
        err,
        RenderRunError::Engine(WasmError::GuestError("bad [31minput".into())),
        "guest-authored error text is shown flattened, not raw"
    );
}

#[tokio::test]
async fn budget_death_is_typed() {
    let inner = MockGuestInstance::new();
    inner.script_renderer(claim("box"), rendered("", "img", "b"));
    let runtime = FailingByMarker {
        entries: vec![(
            b"component",
            RunFails {
                inner,
                error: WasmError::FuelExhausted,
            },
        )],
        shared: MockGuestInstance::new(),
    };
    let host = host_with(Arc::new(runtime), &[("rend.hungry", b"component")]).await;

    let err = RendererRunner::new(&host)
        .render("box", "b")
        .await
        .unwrap_err();
    assert_eq!(err, RenderRunError::Engine(WasmError::FuelExhausted));
}

/// The pinned proving component built by `just build-plugins`.
const RENDER_BOX_COMPONENT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../itala-wasmtime/tests/fixtures/render_box.wasm"
);

/// Loads one host over the real engine with render-box installed (no
/// grants — the proving plugin holds zero capabilities) into a fresh
/// plugins dir.
async fn real_host() -> WasmPluginHost {
    let component = std::fs::read(RENDER_BOX_COMPONENT)
        .unwrap_or_else(|e| panic!("render-box component missing (run `just build-plugins`): {e}"));
    let runtime = Arc::new(itala_wasmtime::WasmtimeRuntime::new().expect("engine constructs"));
    let vfs: Arc<dyn DynVfs> = Arc::from(into_dyn(MemoryVfs::new()));
    let mut host = WasmPluginHost::new(
        EventBus::new(),
        Arc::new(CapabilityRegistry::new()),
        vfs,
        runtime as Arc<dyn WasmRuntime>,
    );
    let tmp = tempfile::tempdir().unwrap();
    install_signed(
        tmp.path(),
        &manifest_toml("render-box", "renderer", &[]),
        &component,
        &[9; 32],
    );
    host.discover_and_load(tmp.path())
        .await
        .expect("real host loads");
    host
}

#[tokio::test]
async fn real_render_box_round_trips_blocks_deterministically() {
    let host = real_host().await;
    let runner = RendererRunner::new(&host);

    let listed = runner.describe().await;
    assert_eq!(
        listed.as_slice(),
        [itala_plugin_host::renderer::RegisteredRenderer {
            plugin: PluginId::new("render-box"),
            claim: claim("box"),
        }],
        "render-box claims exactly the box tag"
    );

    let block = "hello\nworld";
    let first = runner.render("box", block).await.expect("block renders");
    assert_eq!(
        first.text, "+-------+\n| hello |\n| world |\n+-------+",
        "each line framed, padded to the longest line"
    );
    assert_eq!(first.a11y.role, "figure");
    assert!(
        first.a11y.label.contains("hello"),
        "the label describes the content: {}",
        first.a11y.label
    );

    let second = runner
        .render("box", block)
        .await
        .expect("block renders again");
    assert_eq!(
        first, second,
        "same block → byte-identical rendered output across runs"
    );
}

#[tokio::test]
async fn real_render_box_flattens_control_bytes_from_the_block() {
    // The block's planted terminal sequence crosses into the guest and
    // comes back framed — flattened at the host boundary before any
    // terminal can see it.
    let host = real_host().await;
    let out = RendererRunner::new(&host)
        .render("box", "evil\x1b[31m.md\r\nok")
        .await
        .expect("hostile block renders");
    assert!(
        !out.text.chars().any(|c| c.is_control() && c != '\n'),
        "control bytes leaked through the round-trip: {:?}",
        out.text
    );
    assert!(
        out.text.contains("evil[31m.md"),
        "the visible text survives"
    );
    assert!(out.text.contains("ok"), "and the second line");
}
