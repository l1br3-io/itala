//! Adapter conformance: the real engine against real guest components.
//!
//! Guests come from `tests/fixtures/` (pinned bytes, kept fresh by
//! `just build-plugins`); services are an in-memory vault whose audit
//! trail the denial tests assert. These tests are the contract between
//! this adapter and ADR-0005's claims: authority flows only through host
//! imports, denials cross as error values (never traps), and misbehavior
//! dies typed.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bytes::Bytes;
use itala_kernel::PluginId;
use itala_kernel::capability::Capability;
use itala_kernel::wasm::{
    ComponentBytes, GuestHostServices, HostCallError, ResourceBudget, ToolInput, WasmError,
    WasmRuntime,
};
use itala_wasmtime::WasmtimeRuntime;

/// In-memory vault + audit trail behind the host-import seam.
struct FakeVault {
    id: PluginId,
    grant_read: bool,
    files: BTreeMap<String, Vec<u8>>,
    reads: Mutex<Vec<String>>,
    denials: Mutex<Vec<String>>,
}

impl FakeVault {
    /// A vault that grants `vault.read` and holds one note.
    fn granted() -> Self {
        Self {
            id: PluginId::new("itala.fixture.hello"),
            grant_read: true,
            files: BTreeMap::from([(
                "notes/demo.md".to_string(),
                b"one two three four five".to_vec(),
            )]),
            reads: Mutex::new(Vec::new()),
            denials: Mutex::new(Vec::new()),
        }
    }

    /// Same vault, but `vault.read` was never granted.
    fn denied() -> Self {
        Self {
            grant_read: false,
            ..Self::granted()
        }
    }

    fn reads(&self) -> Vec<String> {
        self.reads.lock().expect("reads lock").clone()
    }

    fn denials(&self) -> Vec<String> {
        self.denials.lock().expect("denials lock").clone()
    }
}

#[async_trait]
impl GuestHostServices for FakeVault {
    fn plugin_id(&self) -> &PluginId {
        &self.id
    }

    fn has_capability(&self, capability: &Capability) -> bool {
        capability.as_str() == "vault.read" && self.grant_read
    }

    async fn read_vault_file(&self, path: &str) -> Result<Bytes, HostCallError> {
        if !self.has_capability(&Capability::vault_read()) {
            self.denials
                .lock()
                .expect("denials lock")
                .push(path.to_string());
            return Err(HostCallError::Denied("vault.read not granted".into()));
        }
        self.reads
            .lock()
            .expect("reads lock")
            .push(path.to_string());
        self.files
            .get(path)
            .cloned()
            .map(Bytes::from)
            .ok_or_else(|| HostCallError::Io(format!("no such note: {path}")))
    }

    async fn write_vault_file(&self, _path: &str, _data: &[u8]) -> Result<(), HostCallError> {
        Err(HostCallError::Io("read-only fixture vault".into()))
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

fn loose_input() -> ToolInput {
    ToolInput {
        text: "hello itala".into(),
        note_path: None,
    }
}

#[tokio::test]
async fn describe_round_trips_through_the_port() {
    let rt = runtime();
    let guest = rt
        .instantiate(
            &fixture("fixture_hello.wasm"),
            Arc::new(FakeVault::denied()),
            ResourceBudget::default(),
        )
        .await
        .expect("fixture-hello instantiates");
    let meta = guest.describe_tool().await.expect("describe succeeds");
    assert_eq!(meta.id, "itala.fixture.hello");
    assert_eq!(meta.name, "Hello");
    assert_eq!(meta.description, "Fixture tool: echoes input stats.");
}

#[tokio::test]
async fn run_without_note_reports_loose_text_stats() {
    let rt = runtime();
    let guest = rt
        .instantiate(
            &fixture("fixture_hello.wasm"),
            Arc::new(FakeVault::denied()),
            ResourceBudget::default(),
        )
        .await
        .expect("fixture-hello instantiates");
    let out = guest
        .run_tool(loose_input())
        .await
        .expect("loose-text run succeeds");
    assert_eq!(out.text, "<loose text>: 2 words, 11 chars");
}

#[tokio::test]
async fn run_is_byte_identical_across_two_invocations() {
    let rt = runtime();
    let guest = rt
        .instantiate(
            &fixture("fixture_hello.wasm"),
            Arc::new(FakeVault::granted()),
            ResourceBudget::default(),
        )
        .await
        .expect("fixture-hello instantiates");
    let input = ToolInput {
        text: "determinism".into(),
        note_path: Some("notes/demo.md".into()),
    };
    let first = guest.run_tool(input.clone()).await.expect("first run");
    let second = guest.run_tool(input).await.expect("second run");
    assert_eq!(first, second, "same input must produce identical output");
}

#[tokio::test]
async fn granted_host_read_flows_to_guest_and_is_audited() {
    let rt = runtime();
    let vault = Arc::new(FakeVault::granted());
    let guest = rt
        .instantiate(
            &fixture("fixture_hello.wasm"),
            Arc::clone(&vault) as Arc<dyn GuestHostServices>,
            ResourceBudget::default(),
        )
        .await
        .expect("fixture-hello instantiates");
    let out = guest
        .run_tool(ToolInput {
            text: String::new(),
            note_path: Some("notes/demo.md".into()),
        })
        .await
        .expect("granted read succeeds");
    assert_eq!(out.text, "notes/demo.md: 5 words");
    assert_eq!(vault.reads(), vec!["notes/demo.md".to_string()]);
    assert_eq!(vault.denials(), [] as [String; 0]);
}

#[tokio::test]
async fn denied_host_read_surfaces_as_wit_error_not_trap() {
    let rt = runtime();
    let vault = Arc::new(FakeVault::denied());
    let guest = rt
        .instantiate(
            &fixture("fixture_hello.wasm"),
            Arc::clone(&vault) as Arc<dyn GuestHostServices>,
            ResourceBudget::default(),
        )
        .await
        .expect("fixture-hello instantiates");
    let err = guest
        .run_tool(ToolInput {
            text: String::new(),
            note_path: Some("notes/demo.md".into()),
        })
        .await
        .expect_err("denied read must fail");
    // The guest received the WIT host-error record and relayed it as its
    // own error value — the engine did not trap.
    let WasmError::GuestError(message) = err else {
        panic!("expected GuestError, got {err:?}");
    };
    assert!(message.contains("host read failed"), "got: {message}");
    // The host audited the denial.
    assert_eq!(vault.denials(), vec!["notes/demo.md".to_string()]);
    assert_eq!(vault.reads(), [] as [String; 0]);
}

#[tokio::test]
async fn garbage_bytes_are_typed_component_invalid() {
    let rt = runtime();
    let err = rt
        .instantiate(
            &ComponentBytes::new(Bytes::from_static(b"definitely not wasm")),
            Arc::new(FakeVault::denied()),
            ResourceBudget::default(),
        )
        .await
        .err()
        .expect("garbage must fail");
    assert!(matches!(err, WasmError::ComponentInvalid(_)), "got {err:?}");
}

#[tokio::test]
async fn stale_contract_version_is_typed_incompatible() {
    let rt = runtime();
    let err = rt
        .instantiate(
            &fixture("fixture_stale.wasm"),
            Arc::new(FakeVault::denied()),
            ResourceBudget::default(),
        )
        .await
        .err()
        .expect("stale contract must fail");
    let WasmError::Incompatible(message) = err else {
        panic!("expected Incompatible, got {err:?}");
    };
    assert!(
        message.contains("itala:plugin/host@0.1.0"),
        "the diagnostics must name the stale interface, got: {message}"
    );
}
