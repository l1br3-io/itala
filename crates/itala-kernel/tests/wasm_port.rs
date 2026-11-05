//! Port-level tests for the wasm runtime seam, driven by [`MockWasmRuntime`]
//! (no engine involved — the adapter's conformance suite exercises the real
//! engine against real guests).

use std::sync::Arc;

use bytes::Bytes;
use itala_kernel::PluginId;
use itala_kernel::capability::Capability;
use itala_kernel::test_support::{MockGuestInstance, MockWasmRuntime};
use itala_kernel::wasm::{
    ComponentBytes, DEFAULT_DEADLINE, DEFAULT_FUEL, DEFAULT_MAX_MEMORY_BYTES, GuestHostServices,
    GuestInstance, HostCallError, ResourceBudget, WasmError, WasmRuntime,
};
use itala_kernel::wasm::{ToolInput, ToolMeta, ToolOutput};

/// Minimal `GuestHostServices` stand-in: identity + canned answers.
struct FakeServices {
    id: PluginId,
}

impl FakeServices {
    fn new(id: &str) -> Self {
        Self {
            id: PluginId::new(id),
        }
    }
}

#[async_trait::async_trait]
impl GuestHostServices for FakeServices {
    fn plugin_id(&self) -> &PluginId {
        &self.id
    }

    fn has_capability(&self, _capability: &Capability) -> bool {
        false
    }

    async fn read_vault_file(&self, _path: &str) -> Result<Bytes, HostCallError> {
        Err(HostCallError::Io("no vault in fake".into()))
    }

    async fn write_vault_file(&self, _path: &str, _data: &[u8]) -> Result<(), HostCallError> {
        Err(HostCallError::Io("no vault in fake".into()))
    }
}

const fn budget() -> ResourceBudget {
    ResourceBudget::new(1_000, 2_048, std::time::Duration::from_millis(250))
}

fn component() -> ComponentBytes {
    ComponentBytes::new(Bytes::from_static(b"\0asm"))
}

#[test]
fn default_budget_pins_the_documented_constants() {
    let b = ResourceBudget::default();
    assert_eq!(b.fuel, DEFAULT_FUEL);
    assert_eq!(b.max_memory_bytes, DEFAULT_MAX_MEMORY_BYTES);
    assert_eq!(b.deadline, DEFAULT_DEADLINE);
    // The constants themselves, so a change is a deliberate diff:
    assert_eq!(DEFAULT_FUEL, 100_000_000);
    assert_eq!(DEFAULT_MAX_MEMORY_BYTES, 64 * 1024 * 1024);
    assert_eq!(DEFAULT_DEADLINE, std::time::Duration::from_secs(5));
}

#[tokio::test]
async fn instantiate_records_the_budget_it_was_given() {
    let runtime = MockWasmRuntime::new();
    let sent = budget();
    runtime
        .instantiate(&component(), Arc::new(FakeServices::new("p")), sent)
        .await
        .unwrap();
    assert_eq!(runtime.last_budget(), Some(sent));
}

#[tokio::test]
async fn instantiate_failure_scripts_surface_every_error_variant() {
    let variants = vec![
        WasmError::FuelExhausted,
        WasmError::DeadlineExceeded,
        WasmError::MemoryLimitExceeded(64 * 1024 * 1024),
        WasmError::Trap("unreachable".into()),
        WasmError::GuestError("bad input".into()),
        WasmError::AbiMismatch,
        WasmError::Incompatible("stale contract".into()),
        WasmError::ComponentInvalid("bad magic".into()),
    ];
    for want in variants {
        let runtime = MockWasmRuntime::with_instantiate_error(want.clone());
        let got = runtime
            .instantiate(&component(), Arc::new(FakeServices::new("p")), budget())
            .await
            .err()
            .expect("instantiate must fail");
        assert_eq!(got, want);
    }
}

#[tokio::test]
async fn guest_returns_scripted_outputs_and_mismatches_other_surfaces() {
    let guest = MockGuestInstance::new();
    guest.script_tool(
        ToolMeta {
            id: "itala.fixture.hello".into(),
            name: "Hello".into(),
            description: "echoes stats".into(),
        },
        ToolOutput {
            text: "notes/x.md: 2 words".into(),
        },
    );

    let meta = guest.describe_tool().await.unwrap();
    assert_eq!(meta.id, "itala.fixture.hello");

    let out = guest
        .run_tool(ToolInput {
            text: "hi there".into(),
            note_path: Some("notes/x.md".into()),
        })
        .await
        .unwrap();
    assert_eq!(out.text, "notes/x.md: 2 words");

    // The component only speaks `tool`; every other surface is a typed
    // mismatch, not a panic.
    assert_eq!(
        guest.describe_exporter().await.unwrap_err(),
        WasmError::AbiMismatch
    );
    assert_eq!(
        guest.describe_command().await.unwrap_err(),
        WasmError::AbiMismatch
    );
    assert_eq!(
        guest.describe_renderer().await.unwrap_err(),
        WasmError::AbiMismatch
    );
}

#[tokio::test]
async fn guest_queued_failures_surface_every_error_variant() {
    let variants = vec![
        WasmError::FuelExhausted,
        WasmError::DeadlineExceeded,
        WasmError::MemoryLimitExceeded(1024),
        WasmError::Trap("boom".into()),
        WasmError::GuestError("nope".into()),
        WasmError::AbiMismatch,
        WasmError::Incompatible("stale contract".into()),
        WasmError::ComponentInvalid("garbage".into()),
    ];
    for want in variants {
        let guest = MockGuestInstance::new();
        guest.script_tool(
            ToolMeta {
                id: "p".into(),
                name: "P".into(),
                description: "d".into(),
            },
            ToolOutput {
                text: String::new(),
            },
        );
        guest.fail_next(want.clone());
        assert_eq!(guest.describe_tool().await.unwrap_err(), want);
    }
}
