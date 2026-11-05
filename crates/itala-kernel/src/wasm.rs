//! The [`WasmRuntime`] port: the kernel's engine-agnostic seam for running
//! WASM component guests (M5, ADR-0005).
//!
//! Per ADR-0008's runtime-as-port stance the kernel defines only the
//! contract — trait, payload records, budget, and error taxonomy — while
//! concrete engines live in adapter crates (e.g. `itala-wasmtime`) that
//! depend on the kernel, never the reverse. This mirrors the
//! [`Vfs`](crate::vfs::Vfs)/[`GraphStore`](crate::graph::GraphStore)
//! precedent.
//!
//! ## Authority model
//!
//! Guests hold **no ambient authority**: every privileged operation crosses
//! the [`GuestHostServices`] seam, which the host implements with capability
//! enforcement and audit. The adapter wires that seam to the guest's
//! `itala:plugin/host` imports and nothing else — linking any WASI interface
//! would break the no-authority claim (see the WIT contract at
//! `crates/itala-plugin-api/wit/plugin.wit`).
//!
//! ## Payload records
//!
//! The records below mirror the WIT types one-to-one and are kernel-owned so
//! the adapter → kernel dependency arrow holds; `itala-plugin-api`'s
//! surface projections convert to and from them losslessly. Misbehavior dies
//! typed: budgets are enforced per invocation and surface as
//! [`WasmError::FuelExhausted`] / [`WasmError::DeadlineExceeded`] /
//! [`WasmError::MemoryLimitExceeded`] — never a hang, never a process death.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use thiserror::Error as ThisError;

use crate::PluginId;
use crate::capability::Capability;

/// Default fuel for one component invocation.
///
/// A budget constant, not config (ranking-constants convention) — ask first
/// before changing. Roughly 100 M interpreter-fuel units: enough for real
/// text work, small enough that an unbounded loop dies in well under the
/// deadline.
pub const DEFAULT_FUEL: u64 = 100_000_000;

/// Default per-instance linear-memory cap: 64 MiB.
///
/// A budget constant, not config — ask first before changing.
pub const DEFAULT_MAX_MEMORY_BYTES: usize = 64 * 1024 * 1024;

/// Default wall-clock deadline for one component invocation: 5 seconds.
///
/// A budget constant, not config — ask first before changing. The deadline
/// is the backstop; fuel is expected to trip first for compute loops.
pub const DEFAULT_DEADLINE: Duration = Duration::from_secs(5);

/// Budget for one component invocation.
///
/// Constants are code, not config (ranking-constants convention) — ask first
/// before changing the defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceBudget {
    /// Interpreter fuel the guest may consume.
    pub fuel: u64,
    /// Cap on the guest's linear memory, in bytes.
    pub max_memory_bytes: usize,
    /// Wall-clock backstop for the whole invocation.
    pub deadline: Duration,
}

impl ResourceBudget {
    /// Builds a budget from explicit limits.
    #[must_use]
    pub const fn new(fuel: u64, max_memory_bytes: usize, deadline: Duration) -> Self {
        Self {
            fuel,
            max_memory_bytes,
            deadline,
        }
    }
}

impl Default for ResourceBudget {
    fn default() -> Self {
        Self {
            fuel: DEFAULT_FUEL,
            max_memory_bytes: DEFAULT_MAX_MEMORY_BYTES,
            deadline: DEFAULT_DEADLINE,
        }
    }
}

/// Raw bytes of a WASM *component* (not a core module).
///
/// A newtype so the adapter signature says what it means; validation that
/// the bytes actually are a component is the adapter's job and surfaces as
/// [`WasmError::ComponentInvalid`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentBytes(Bytes);

impl ComponentBytes {
    /// Wraps raw bytes.
    #[must_use]
    pub fn new(bytes: impl Into<Bytes>) -> Self {
        Self(bytes.into())
    }

    /// The raw component bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl From<Bytes> for ComponentBytes {
    fn from(bytes: Bytes) -> Self {
        Self(bytes)
    }
}

impl From<Vec<u8>> for ComponentBytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self(Bytes::from(bytes))
    }
}

/// Why a guest's privileged host call failed, mirroring the WIT
/// `host-error` record.
///
/// `denied` carries the capability-reason text, `io` the host I/O error
/// text; the guest sees the distinction, the host records both in the audit
/// trail.
#[derive(Debug, Clone, PartialEq, Eq, ThisError)]
#[non_exhaustive]
pub enum HostCallError {
    /// The plugin lacks the capability the call requires.
    #[error("denied: {0}")]
    Denied(String),
    /// The host's own I/O failed while serving the call.
    #[error("io: {0}")]
    Io(String),
}

/// How a guest invocation failed. Every failure mode is typed so callers
/// (and tests) can match on cause, never on error-string scraping.
#[derive(Debug, Clone, PartialEq, Eq, ThisError)]
#[non_exhaustive]
pub enum WasmError {
    /// The guest consumed its entire fuel budget.
    #[error("guest exhausted its fuel budget")]
    FuelExhausted,
    /// The guest exceeded its wall-clock deadline.
    #[error("guest exceeded its time deadline")]
    DeadlineExceeded,
    /// The guest tried to grow memory past the budget cap.
    #[error("guest exceeded its memory budget of {0} bytes")]
    MemoryLimitExceeded(usize),
    /// The guest trapped (unreachable, panic/abort, …).
    #[error("guest trapped: {0}")]
    Trap(String),
    /// The guest's `run` returned its own error string (a contract-level
    /// outcome, not misbehavior): the host shows it to the user without
    /// interpreting it.
    #[error("guest reported: {0}")]
    GuestError(String),
    /// The component does not implement the requested surface's world.
    #[error("component does not implement the requested surface")]
    AbiMismatch,
    /// The component speaks an incompatible `itala:plugin` contract
    /// version (its imports do not resolve against the host's); carries
    /// the engine's diagnostics.
    #[error("component speaks an incompatible itala:plugin contract version: {0}")]
    Incompatible(String),
    /// The bytes are not a valid WASM component.
    #[error("invalid component: {0}")]
    ComponentInvalid(String),
}

/// Privileged services a guest may reach through host imports — the only
/// authority a guest has.
///
/// Implementations live host-side (plugin-host wraps the VFS with
/// capability enforcement and audit); the adapter consumes only this trait,
/// so policy stays out of the engine and the dependency DAG is preserved.
#[async_trait]
pub trait GuestHostServices: Send + Sync {
    /// The plugin whose grants govern this instance.
    fn plugin_id(&self) -> &PluginId;

    /// Returns `true` if the plugin holds the given capability.
    fn has_capability(&self, capability: &Capability) -> bool;

    /// Reads the vault file at `path` (vault-root-relative).
    ///
    /// # Errors
    /// [`HostCallError::Denied`] when the plugin lacks `vault.read`;
    /// [`HostCallError::Io`] when the read itself fails.
    async fn read_vault_file(&self, path: &str) -> Result<Bytes, HostCallError>;

    /// Writes `data` to the vault file at `path` (vault-root-relative).
    ///
    /// # Errors
    /// [`HostCallError::Denied`] when the plugin lacks `vault.write`;
    /// [`HostCallError::Io`] when the write itself fails.
    async fn write_vault_file(&self, path: &str, data: &[u8]) -> Result<(), HostCallError>;
}

/// One instantiated component guest, exposing the four M5 surfaces as typed
/// methods over the kernel payload records.
///
/// A component implements exactly one world; calls for a surface it does
/// not implement fail with [`WasmError::AbiMismatch`] rather than panicking,
/// so the host can route on manifest `plugin_type` and treat a lying
/// manifest as a typed failure.
#[async_trait]
pub trait GuestInstance: Send + Sync {
    /// Static identity of the guest's `tool` world.
    ///
    /// # Errors
    /// [`WasmError::AbiMismatch`] when the component is not a tool.
    async fn describe_tool(&self) -> Result<ToolMeta, WasmError>;

    /// Runs one tool invocation.
    ///
    /// # Errors
    /// [`WasmError::AbiMismatch`] when the component is not a tool;
    /// budget/trap failures per [`WasmError`].
    async fn run_tool(&self, input: ToolInput) -> Result<ToolOutput, WasmError>;

    /// Static identity of the guest's `exporter` world.
    ///
    /// # Errors
    /// [`WasmError::AbiMismatch`] when the component is not an exporter.
    async fn describe_exporter(&self) -> Result<ExporterMeta, WasmError>;

    /// Runs one export.
    ///
    /// # Errors
    /// [`WasmError::AbiMismatch`] when the component is not an exporter;
    /// budget/trap failures per [`WasmError`].
    async fn run_exporter(&self, input: ExportInput) -> Result<ExportOutput, WasmError>;

    /// Declared shape of the guest's `command` world.
    ///
    /// # Errors
    /// [`WasmError::AbiMismatch`] when the component is not a command.
    async fn describe_command(&self) -> Result<CommandSpec, WasmError>;

    /// Runs one command invocation.
    ///
    /// # Errors
    /// [`WasmError::AbiMismatch`] when the component is not a command;
    /// budget/trap failures per [`WasmError`].
    async fn run_command(&self, input: CommandInput) -> Result<CommandOutput, WasmError>;

    /// The fence info tag the guest's `renderer` world claims.
    ///
    /// # Errors
    /// [`WasmError::AbiMismatch`] when the component is not a renderer.
    async fn describe_renderer(&self) -> Result<RendererClaim, WasmError>;

    /// Renders one block.
    ///
    /// # Errors
    /// [`WasmError::AbiMismatch`] when the component is not a renderer;
    /// budget/trap failures per [`WasmError`].
    async fn run_renderer(&self, input: RenderInput) -> Result<RenderedBlock, WasmError>;
}

/// The port an engine adapter implements: instantiate a component under a
/// budget, wiring the guest's host imports to `services`.
#[async_trait]
pub trait WasmRuntime: Send + Sync {
    /// Compiles and instantiates `component` with the given budget.
    ///
    /// # Errors
    /// [`WasmError::ComponentInvalid`] for bytes that are not a component;
    /// [`WasmError::Incompatible`] for components speaking a different
    /// contract version; budget/trap failures per [`WasmError`].
    async fn instantiate(
        &self,
        component: &ComponentBytes,
        services: Arc<dyn GuestHostServices>,
        budget: ResourceBudget,
    ) -> Result<Box<dyn GuestInstance>, WasmError>;
}

// ---------------------------------------------------------------------------
// Payload records — one per WIT record in itala:plugin@0.2.0.
// ---------------------------------------------------------------------------

/// `tool-meta`: static identity of a tool guest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolMeta {
    /// Stable plugin identifier.
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// One-line description.
    pub description: String,
}

/// `tool-input`: the text to transform plus its originating note path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolInput {
    /// The text to transform.
    pub text: String,
    /// Vault path of the note the text came from, when invoked from one.
    pub note_path: Option<String>,
}

/// `tool-output`: the transformed text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    /// The transformed text.
    pub text: String,
}

/// `exporter-meta`: static identity of an exporter guest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExporterMeta {
    /// Stable plugin identifier.
    pub id: String,
    /// Human-readable name of the output format.
    pub name: String,
    /// One-line description.
    pub description: String,
}

/// `export-option`: one caller-supplied exporter option.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportOption {
    /// Option name.
    pub key: String,
    /// Option value.
    pub value: String,
}

/// `export-input`: the note's markdown source plus caller options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportInput {
    /// The note's markdown source.
    pub note: String,
    /// Caller-supplied options.
    pub options: Vec<ExportOption>,
}

/// `export-output`: rendered bytes and how to name and type them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportOutput {
    /// The rendered bytes.
    pub data: Vec<u8>,
    /// Media type of `data` (e.g. `"text/html"`).
    pub media_type: String,
    /// Filename extension for `data` (e.g. `"html"`).
    pub extension: String,
}

/// `command-spec`: declared shape of a command guest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    /// Stable plugin identifier.
    pub id: String,
    /// The command name the CLI routes on.
    pub name: String,
    /// One-line description, shown in help.
    pub description: String,
}

/// `command-input`: command-line arguments, verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandInput {
    /// Command-line arguments.
    pub args: Vec<String>,
}

/// `command-output`: output text and a process-style exit code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    /// The command's output text.
    pub text: String,
    /// Process-style exit code; 0 means success.
    pub exit_code: u32,
}

/// `renderer-claim`: the fence info tag a renderer claims.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RendererClaim {
    /// The code-fence info tag this renderer handles.
    pub info_tag: String,
}

/// `render-input`: the verbatim block text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderInput {
    /// The verbatim block text (fence body, markers excluded).
    pub block: String,
}

/// `a11y`: accessibility metadata for a rendered block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A11y {
    /// Accessibility role of the replacement (e.g. `"img"`).
    pub role: String,
    /// Accessible label describing the rendered content.
    pub label: String,
}

/// `rendered-block`: a rendered replacement for one block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedBlock {
    /// The rendered replacement text.
    pub text: String,
    /// Accessibility metadata; required, never defaulted.
    pub a11y: A11y,
}

// Compile-time auto-trait assertion.
const _: () = {
    const fn check<T: Send + Sync + Unpin>() {}
    const B: fn() = check::<ResourceBudget>;
    const C: fn() = check::<ComponentBytes>;
    const _: [(); 0] = [(); {
        let _ = (B, C);
        0
    }];
};
