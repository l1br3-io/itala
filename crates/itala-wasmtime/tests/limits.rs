//! Resource limits: adversarial guests must die **typed**, within budget,
//! with the runtime reusable afterward — the tests that make ADR-0005's
//! sandbox claims checkable.
//!
//! Failure ordering (documented adapter contract): fuel is the
//! deterministic first line of defense for compute loops; the epoch
//! deadline is the wall-clock backstop for paths fuel cannot see; the
//! memory limiter refuses growth past the cap regardless of fuel.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::Bytes;
use itala_kernel::PluginId;
use itala_kernel::capability::Capability;
use itala_kernel::wasm::{
    ComponentBytes, DEFAULT_DEADLINE, DEFAULT_FUEL, DEFAULT_MAX_MEMORY_BYTES, GuestHostServices,
    GuestInstance, HostCallError, ResourceBudget, ToolInput, WasmError, WasmRuntime,
};
use itala_wasmtime::WasmtimeRuntime;

/// No vault, no grants — the adversarial guests never touch host services.
struct NoVault(PluginId);

impl NoVault {
    fn new() -> Self {
        Self(PluginId::new("itala.fixture.adversarial"))
    }
}

#[async_trait]
impl GuestHostServices for NoVault {
    fn plugin_id(&self) -> &PluginId {
        &self.0
    }

    fn has_capability(&self, _capability: &Capability) -> bool {
        false
    }

    async fn read_vault_file(&self, _path: &str) -> Result<Bytes, HostCallError> {
        Err(HostCallError::Denied(
            "no capabilities in limits tests".into(),
        ))
    }

    async fn write_vault_file(&self, _path: &str, _data: &[u8]) -> Result<(), HostCallError> {
        Err(HostCallError::Denied(
            "no capabilities in limits tests".into(),
        ))
    }
}

fn fixture(name: &str) -> ComponentBytes {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|e| panic!("fixture {name} missing (run `just build-plugins`): {e}"));
    ComponentBytes::new(bytes)
}

fn runtime() -> WasmtimeRuntime {
    WasmtimeRuntime::new().expect("engine constructs")
}

async fn instantiate(
    rt: &WasmtimeRuntime,
    name: &str,
    budget: ResourceBudget,
) -> Box<dyn GuestInstance> {
    rt.instantiate(&fixture(name), Arc::new(NoVault::new()), budget)
        .await
        .unwrap_or_else(|e| panic!("{name} instantiates: {e:?}"))
}

/// A benign run on a freshly instantiated fixture-hello proves the engine
/// (and host process) survived whatever the adversarial guest did.
async fn engine_still_works(rt: &WasmtimeRuntime) {
    let guest = instantiate(rt, "fixture_hello.wasm", ResourceBudget::default()).await;
    let out = guest
        .run_tool(ToolInput {
            text: "still alive".into(),
            note_path: None,
        })
        .await
        .expect("benign guest runs after adversarial failure");
    assert_eq!(out.text, "<loose text>: 2 words, 11 chars");
}

#[tokio::test]
async fn unbounded_loop_dies_on_fuel_well_within_the_deadline() {
    let rt = runtime();
    let guest = instantiate(&rt, "fixture_loop.wasm", ResourceBudget::default()).await;
    let started = Instant::now();
    let err = guest
        .run_tool(ToolInput {
            text: "spin".into(),
            note_path: None,
        })
        .await
        .expect_err("unbounded loop must die");
    let elapsed = started.elapsed();
    assert_eq!(err, WasmError::FuelExhausted, "fuel trips first");
    assert!(
        elapsed < DEFAULT_DEADLINE,
        "fuel death must be well within the {DEFAULT_DEADLINE:?} deadline, took {elapsed:?}"
    );
    engine_still_works(&rt).await;
}

#[tokio::test]
async fn deadline_backstop_trips_when_fuel_cannot() {
    let rt = runtime();
    // Fuel effectively unlimited, deadline short: only the epoch ticker
    // can end this run.
    let budget = ResourceBudget::new(
        u64::MAX,
        DEFAULT_MAX_MEMORY_BYTES,
        Duration::from_millis(250),
    );
    let guest = instantiate(&rt, "fixture_loop.wasm", budget).await;
    let started = Instant::now();
    let err = guest
        .run_tool(ToolInput {
            text: "spin".into(),
            note_path: None,
        })
        .await
        .expect_err("deadline must end the run");
    let elapsed = started.elapsed();
    assert_eq!(err, WasmError::DeadlineExceeded, "backstop trips typed");
    assert!(
        elapsed < DEFAULT_DEADLINE,
        "backstop death within the default ceiling, took {elapsed:?}"
    );
    engine_still_works(&rt).await;
}

#[tokio::test]
async fn memory_balloon_dies_typed_at_the_cap() {
    let rt = runtime();
    let guest = instantiate(&rt, "fixture_hog.wasm", ResourceBudget::default()).await;
    let err = guest
        .run_tool(ToolInput {
            text: String::new(),
            note_path: None,
        })
        .await
        .expect_err("memory balloon must die");
    assert_eq!(
        err,
        WasmError::MemoryLimitExceeded(DEFAULT_MAX_MEMORY_BYTES),
        "the cap that tripped is the budget's"
    );
    engine_still_works(&rt).await;
}

#[tokio::test]
async fn panicking_guest_dies_as_typed_trap() {
    let rt = runtime();
    let guest = instantiate(&rt, "fixture_loop.wasm", ResourceBudget::default()).await;
    let err = guest
        .run_tool(ToolInput {
            text: "trap".into(),
            note_path: None,
        })
        .await
        .expect_err("panicking guest must die");
    let WasmError::Trap(message) = err else {
        panic!("expected Trap");
    };
    assert!(
        message.contains("unreachable"),
        "panic lowers to an unreachable trap, got: {message}"
    );
    engine_still_works(&rt).await;
}

#[test]
fn default_fuel_is_bounded_enough_for_the_loop_tests() {
    // The fuel-first claim above only holds while the default fuel
    // overwhelms a tight loop's per-iteration cost; pin the constant so a
    // change is deliberate (ask-first per the ranking-constants rule).
    assert_eq!(DEFAULT_FUEL, 100_000_000);
}
