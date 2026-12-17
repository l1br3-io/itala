//! `itala-wasmtime` — the wasmtime adapter for the kernel's
//! [`itala_kernel::wasm::WasmRuntime`] port (ADR-0008's
//! runtime-as-port stance: this is the only crate that touches wasmtime).
//!
//! ## What this adapter guarantees
//!
//! - **No ambient authority**: the linker defines exactly one interface —
//!   `itala:plugin/host@0.2.0` — wired to the injected
//!   [`itala_kernel::wasm::GuestHostServices`] (capability
//!   enforcement + audit live host-side). A component demanding any other
//!   import fails instantiation as
//!   [`WasmError::Incompatible`](itala_kernel::wasm::WasmError). No WASI
//!   interface is ever linked.
//! - **Typed death**: fuel is re-armed for every invocation, an epoch
//!   deadline backstops wall-clock time, and a memory limiter caps linear
//!   memory. Exhaustion surfaces as `FuelExhausted` / `DeadlineExceeded` /
//!   `MemoryLimitExceeded`, never a hang or a host crash.
//! - **Deterministic failure order** (the limits suite pins each case):
//!   1. **fuel** is the first line of defense and is deterministic — every
//!      wasm instruction costs fuel, so a compute loop dies on fuel long
//!      before the wall-clock deadline;
//!   2. the **epoch deadline** is the backstop for paths fuel cannot see
//!      (e.g. a budget with effectively unlimited fuel still dies at its
//!      deadline);
//!   3. the **memory limiter** refuses linear-memory growth past the cap
//!      independently of both, raising a typed trap at the refusal.
//!
//! ## Engine details (adapter-internal decisions)
//!
//! The epoch ticker is a dedicated OS thread per runtime incrementing the
//! engine epoch every 50 ms — it must fire even if the async runtime is
//! starved, and one sleeping thread is cheaper than the failure mode it
//! prevents. wasmtime branch 36 is kept as it was when the workspace moved
//! to Rust 1.100.0; the MSRV no longer rules out 48+ (see the workspace
//! `Cargo.toml`).

#![warn(missing_docs)]
// `unsafe_code` is allowed at the crate level via `[lints]` in Cargo.toml
// solely because wasmtime's bindgen output (machine-generated, inside the
// `worlds` modules) contains `unsafe` blocks. Hand-written `unsafe` in this
// crate is forbidden by review convention — the same arrangement as the
// `plugins/*` guest crates.

use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use async_trait::async_trait;
use itala_kernel::wasm::{
    A11y, CommandInput, CommandOutput, CommandSpec, ComponentBytes, ExportInput, ExportOutput,
    ExporterMeta, GuestHostServices, GuestInstance, HostCallError, RenderInput, RenderedBlock,
    RendererClaim, ResourceBudget, ToolInput, ToolMeta, ToolOutput, WasmError, WasmRuntime,
};
use tokio::sync::Mutex;
use wasmtime::component::{Component, HasSelf, Linker};
use wasmtime::{Engine, ResourceLimiter, Store, Trap};

/// How often the ticker thread advances the engine epoch. This is the
/// deadline resolution: a 5 s deadline traps between 5.00 s and 5.05 s.
const EPOCH_TICK: Duration = Duration::from_millis(50);

/// Bindings for the four `itala:plugin` worlds. Each module carries its own
/// machine-generated copy of the host-interface bindings; only
/// [`worlds::tool`]'s `add_to_linker` is ever called — the interface identity
/// (`itala:plugin/host@0.2.0`) is shared by all four worlds, so one
/// registration satisfies any of them.
mod worlds {
    /// The `tool` world (also the host-interface registration point).
    pub mod tool {
        wasmtime::component::bindgen!({
            world: "tool",
            path: "../itala-plugin-api/wit",
            imports: { "itala:plugin/host": async },
            exports: { default: async },
        });
    }

    /// The `exporter` world.
    pub mod exporter {
        wasmtime::component::bindgen!({
            world: "exporter",
            path: "../itala-plugin-api/wit",
            imports: { "itala:plugin/host": async },
            exports: { default: async },
        });
    }

    /// The `command` world.
    pub mod command {
        wasmtime::component::bindgen!({
            world: "command",
            path: "../itala-plugin-api/wit",
            imports: { "itala:plugin/host": async },
            exports: { default: async },
        });
    }

    /// The `renderer` world.
    pub mod renderer {
        wasmtime::component::bindgen!({
            world: "renderer",
            path: "../itala-plugin-api/wit",
            imports: { "itala:plugin/host": async },
            exports: { default: async },
        });
    }
}

use worlds::tool::itala::plugin::host::{Host, HostError};

/// The wasmtime-backed [`WasmRuntime`]: one engine plus its epoch ticker.
pub struct WasmtimeRuntime {
    engine: Engine,
    ticker: Ticker,
}

impl WasmtimeRuntime {
    /// Creates the runtime: cranelift engine with fuel, epoch interruption,
    /// and async support enabled, plus the epoch ticker thread.
    ///
    /// # Errors
    /// Propagates engine-construction failures (e.g. an unsupported host).
    pub fn new() -> wasmtime::Result<Self> {
        let mut config = wasmtime::Config::new();
        config.async_support(true);
        config.consume_fuel(true);
        config.epoch_interruption(true);
        let engine = Engine::new(&config)?;
        let ticker = Ticker::spawn(engine.clone());
        Ok(Self { engine, ticker })
    }
}

impl Drop for WasmtimeRuntime {
    fn drop(&mut self) {
        self.ticker.shutdown();
    }
}

/// Dedicated epoch ticker: increments the shared engine's epoch every
/// [`EPOCH_TICK`] until shut down. See the module docs for why this is a
/// thread rather than an async task.
struct Ticker {
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Ticker {
    fn spawn(engine: Engine) -> Self {
        let shutdown = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&shutdown);
        // The engine handle is held by the thread only to keep the shared
        // epoch storage alive; `Engine` clones share that storage.
        let handle = std::thread::Builder::new()
            .name("itala-wasm-epoch".into())
            .spawn(move || {
                while !flag.load(Ordering::Relaxed) {
                    std::thread::sleep(EPOCH_TICK);
                    engine.increment_epoch();
                }
            })
            .expect("epoch ticker thread spawns");
        Self {
            shutdown,
            handle: Some(handle),
        }
    }

    fn shutdown(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Raised through the trap chain when the memory limiter refuses growth, so
/// the failure is downcastable to a typed
/// [`WasmError::MemoryLimitExceeded`].
#[derive(Debug)]
struct MemoryCapReached(usize);

impl fmt::Display for MemoryCapReached {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "guest linear memory exceeded its budget of {} bytes",
            self.0
        )
    }
}

impl std::error::Error for MemoryCapReached {}

/// Per-store memory limiter: refuses any growth past the budget cap by
/// raising [`MemoryCapReached`] as a trap.
struct MemoryLimiter {
    max: usize,
}

impl ResourceLimiter for MemoryLimiter {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > self.max {
            Err(wasmtime::Error::from(MemoryCapReached(self.max)))
        } else {
            Ok(true)
        }
    }

    fn table_growing(
        &mut self,
        _current: usize,
        _desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(true)
    }
}

/// Host-import implementation: bridges the generated `Host` trait to the
/// kernel's [`GuestHostServices`] seam, mapping denials and I/O failures to
/// the WIT `host-error` record (the guest sees the error value, not a trap).
struct HostImports {
    services: Arc<dyn GuestHostServices>,
}

impl Host for HostImports {
    fn read_vault_file(
        &mut self,
        path: String,
    ) -> impl Future<Output = Result<Vec<u8>, HostError>> + Send {
        let services = Arc::clone(&self.services);
        async move {
            match services.read_vault_file(&path).await {
                Ok(bytes) => Ok(bytes.to_vec()),
                Err(e) => Err(to_host_error(e)),
            }
        }
    }

    fn write_vault_file(
        &mut self,
        path: String,
        data: Vec<u8>,
    ) -> impl Future<Output = Result<(), HostError>> + Send {
        let services = Arc::clone(&self.services);
        async move {
            match services.write_vault_file(&path, &data).await {
                Ok(()) => Ok(()),
                Err(e) => Err(to_host_error(e)),
            }
        }
    }
}

/// Maps a kernel [`HostCallError`] onto the WIT `host-error` record.
fn to_host_error(e: HostCallError) -> HostError {
    match e {
        HostCallError::Denied(reason) => HostError {
            denied: Some(reason),
            io: None,
        },
        HostCallError::Io(reason) => HostError {
            denied: None,
            io: Some(reason),
        },
        // HostCallError is non_exhaustive; future variants surface as
        // host-side I/O text so the guest still sees a typed error record.
        other => HostError {
            denied: None,
            io: Some(other.to_string()),
        },
    }
}

/// Everything one store carries: the host imports and the memory limiter.
struct StoreData {
    host: HostImports,
    limiter: MemoryLimiter,
}

/// Which of the four worlds a component actually implements.
enum Bound {
    /// The component bound as the `tool` world.
    Tool(worlds::tool::Tool),
    /// The component bound as the `exporter` world.
    Exporter(worlds::exporter::Exporter),
    /// The component bound as the `command` world.
    Command(worlds::command::Command),
    /// The component bound as the `renderer` world.
    Renderer(worlds::renderer::Renderer),
}

/// One instantiated guest: store (behind an async mutex — wasmtime stores
/// are `Send` but not `Sync`, and calls hold the store across `.await`),
/// the bound world, and the per-invocation budget.
struct WasmtimeGuest {
    store: Mutex<Store<StoreData>>,
    bound: Bound,
    budget: ResourceBudget,
    deadline_ticks: u64,
}

impl WasmtimeGuest {
    /// Re-arms the per-invocation budgets: fresh fuel, a fresh epoch
    /// deadline. Every surface call starts from a full budget, so one
    /// expensive call never starves the next.
    fn arm(&self, store: &mut Store<StoreData>) -> Result<(), WasmError> {
        store
            .set_fuel(self.budget.fuel)
            .map_err(|e| WasmError::Trap(e.to_string()))?;
        store.set_epoch_deadline(self.deadline_ticks);
        store.epoch_deadline_trap();
        Ok(())
    }
}

/// Converts an engine error from a guest call into the typed taxonomy.
fn classify(err: &wasmtime::Error) -> WasmError {
    if let Some(cap) = err.downcast_ref::<MemoryCapReached>() {
        return WasmError::MemoryLimitExceeded(cap.0);
    }
    if let Some(trap) = err.downcast_ref::<Trap>() {
        return match trap {
            Trap::OutOfFuel => WasmError::FuelExhausted,
            Trap::Interrupt => WasmError::DeadlineExceeded,
            other => WasmError::Trap(other.to_string()),
        };
    }
    WasmError::Trap(err.to_string())
}

/// Deadlines rounded up to whole ticks, so a store never traps early.
fn deadline_ticks(deadline: Duration) -> u64 {
    u64::try_from(deadline.as_millis().div_ceil(EPOCH_TICK.as_millis()))
        .expect("deadline fits in u64 ticks")
}

/// Splits instantiation failures: `unknown import` means the component
/// speaks a contract we do not provide (only `itala:plugin/host@0.2.0` is
/// defined), anything else means this world's exports did not match.
fn incompatible_reason(err: &wasmtime::Error) -> Option<String> {
    let message = err.to_string();
    // The component linker's phrasing for an unresolved import (pinned
    // wasmtime 36): "component imports instance `itala:plugin/host@0.1.0`,
    // but a matching implementation was not found in the linker".
    message
        .contains("matching implementation was not found in the linker")
        .then_some(message)
}

#[async_trait]
impl WasmRuntime for WasmtimeRuntime {
    async fn instantiate(
        &self,
        component: &ComponentBytes,
        services: Arc<dyn GuestHostServices>,
        budget: ResourceBudget,
    ) -> Result<Box<dyn GuestInstance>, WasmError> {
        let component = Component::new(&self.engine, component.as_bytes())
            .map_err(|e| WasmError::ComponentInvalid(e.to_string()))?;

        // Deny-by-default linker: the only defined interface is
        // itala:plugin/host@0.2.0. Anything else the component demands is
        // rejected at instantiation as Incompatible.
        let mut linker: Linker<StoreData> = Linker::new(&self.engine);
        worlds::tool::Tool::add_to_linker::<StoreData, HasSelf<HostImports>>(
            &mut linker,
            |data: &mut StoreData| &mut data.host,
        )
        .map_err(|e| WasmError::Trap(e.to_string()))?;

        let mut store = Store::new(
            &self.engine,
            StoreData {
                host: HostImports { services },
                limiter: MemoryLimiter {
                    max: budget.max_memory_bytes,
                },
            },
        );
        store.limiter(|data: &mut StoreData| &mut data.limiter);
        store
            .set_fuel(budget.fuel)
            .map_err(|e| WasmError::Trap(e.to_string()))?;
        store.set_epoch_deadline(deadline_ticks(budget.deadline));
        store.epoch_deadline_trap();

        let ticks = deadline_ticks(budget.deadline);
        let finish = |bound, store: Store<StoreData>| {
            Box::new(WasmtimeGuest {
                store: Mutex::new(store),
                bound,
                budget,
                deadline_ticks: ticks,
            }) as Box<dyn GuestInstance>
        };

        // Try the four worlds in a fixed order; the first whose exports
        // type-check binds. Import-resolution failures (a component speaking
        // a different contract version) abort immediately as Incompatible.
        match worlds::tool::Tool::instantiate_async(&mut store, &component, &linker).await {
            Ok(tool) => return Ok(finish(Bound::Tool(tool), store)),
            Err(e) => {
                if let Some(message) = incompatible_reason(&e) {
                    return Err(WasmError::Incompatible(message));
                }
            }
        }
        match worlds::exporter::Exporter::instantiate_async(&mut store, &component, &linker).await {
            Ok(exporter) => return Ok(finish(Bound::Exporter(exporter), store)),
            Err(e) => {
                if let Some(message) = incompatible_reason(&e) {
                    return Err(WasmError::Incompatible(message));
                }
            }
        }
        match worlds::command::Command::instantiate_async(&mut store, &component, &linker).await {
            Ok(command) => return Ok(finish(Bound::Command(command), store)),
            Err(e) => {
                if let Some(message) = incompatible_reason(&e) {
                    return Err(WasmError::Incompatible(message));
                }
            }
        }
        match worlds::renderer::Renderer::instantiate_async(&mut store, &component, &linker).await {
            Ok(renderer) => return Ok(finish(Bound::Renderer(renderer), store)),
            Err(e) => {
                if let Some(message) = incompatible_reason(&e) {
                    return Err(WasmError::Incompatible(message));
                }
            }
        }
        // A valid component whose exports match none of the four worlds.
        Err(WasmError::AbiMismatch)
    }
}

#[async_trait]
impl GuestInstance for WasmtimeGuest {
    async fn describe_tool(&self) -> Result<ToolMeta, WasmError> {
        let Bound::Tool(tool) = &self.bound else {
            return Err(WasmError::AbiMismatch);
        };
        let result = {
            let mut guard = self.store.lock().await;
            let store = &mut *guard;
            self.arm(store)?;
            let r = tool.call_describe(store).await;
            drop(guard);
            r
        };
        result.map(ToolMeta::from).map_err(|e| classify(&e))
    }

    async fn run_tool(&self, input: ToolInput) -> Result<ToolOutput, WasmError> {
        let Bound::Tool(tool) = &self.bound else {
            return Err(WasmError::AbiMismatch);
        };
        let result = {
            let mut guard = self.store.lock().await;
            let store = &mut *guard;
            self.arm(store)?;
            let guest_input = worlds::tool::ToolInput::from(input);
            let r = tool.call_run(store, &guest_input).await;
            drop(guard);
            r
        };
        match result {
            Ok(Ok(output)) => Ok(ToolOutput::from(output)),
            Ok(Err(guest_authored)) => Err(WasmError::GuestError(guest_authored)),
            Err(e) => Err(classify(&e)),
        }
    }

    async fn describe_exporter(&self) -> Result<ExporterMeta, WasmError> {
        let Bound::Exporter(exporter) = &self.bound else {
            return Err(WasmError::AbiMismatch);
        };
        let result = {
            let mut guard = self.store.lock().await;
            let store = &mut *guard;
            self.arm(store)?;
            let r = exporter.call_describe(store).await;
            drop(guard);
            r
        };
        result.map(ExporterMeta::from).map_err(|e| classify(&e))
    }

    async fn run_exporter(&self, input: ExportInput) -> Result<ExportOutput, WasmError> {
        let Bound::Exporter(exporter) = &self.bound else {
            return Err(WasmError::AbiMismatch);
        };
        let result = {
            let mut guard = self.store.lock().await;
            let store = &mut *guard;
            self.arm(store)?;
            let guest_input = worlds::exporter::ExportInput::from(input);
            let r = exporter.call_run(store, &guest_input).await;
            drop(guard);
            r
        };
        match result {
            Ok(Ok(output)) => Ok(ExportOutput::from(output)),
            Ok(Err(guest_authored)) => Err(WasmError::GuestError(guest_authored)),
            Err(e) => Err(classify(&e)),
        }
    }

    async fn describe_command(&self) -> Result<CommandSpec, WasmError> {
        let Bound::Command(command) = &self.bound else {
            return Err(WasmError::AbiMismatch);
        };
        let result = {
            let mut guard = self.store.lock().await;
            let store = &mut *guard;
            self.arm(store)?;
            let r = command.call_describe(store).await;
            drop(guard);
            r
        };
        result.map(CommandSpec::from).map_err(|e| classify(&e))
    }

    async fn run_command(&self, input: CommandInput) -> Result<CommandOutput, WasmError> {
        let Bound::Command(command) = &self.bound else {
            return Err(WasmError::AbiMismatch);
        };
        let result = {
            let mut guard = self.store.lock().await;
            let store = &mut *guard;
            self.arm(store)?;
            let guest_input = worlds::command::CommandInput::from(input);
            let r = command.call_run(store, &guest_input).await;
            drop(guard);
            r
        };
        match result {
            Ok(Ok(output)) => Ok(CommandOutput::from(output)),
            Ok(Err(guest_authored)) => Err(WasmError::GuestError(guest_authored)),
            Err(e) => Err(classify(&e)),
        }
    }

    async fn describe_renderer(&self) -> Result<RendererClaim, WasmError> {
        let Bound::Renderer(renderer) = &self.bound else {
            return Err(WasmError::AbiMismatch);
        };
        let result = {
            let mut guard = self.store.lock().await;
            let store = &mut *guard;
            self.arm(store)?;
            let r = renderer.call_describe(store).await;
            drop(guard);
            r
        };
        result.map(RendererClaim::from).map_err(|e| classify(&e))
    }

    async fn run_renderer(&self, input: RenderInput) -> Result<RenderedBlock, WasmError> {
        let Bound::Renderer(renderer) = &self.bound else {
            return Err(WasmError::AbiMismatch);
        };
        let result = {
            let mut guard = self.store.lock().await;
            let store = &mut *guard;
            self.arm(store)?;
            let guest_input = worlds::renderer::RenderInput::from(input);
            let r = renderer.call_run(store, &guest_input).await;
            drop(guard);
            r
        };
        match result {
            Ok(Ok(output)) => Ok(RenderedBlock::from(output)),
            Ok(Err(guest_authored)) => Err(WasmError::GuestError(guest_authored)),
            Err(e) => Err(classify(&e)),
        }
    }
}

// --- kernel payload records <-> bindgen records ---------------------------

impl From<ToolInput> for worlds::tool::ToolInput {
    fn from(value: ToolInput) -> Self {
        Self {
            text: value.text,
            note_path: value.note_path,
        }
    }
}

impl From<worlds::tool::ToolMeta> for ToolMeta {
    fn from(value: worlds::tool::ToolMeta) -> Self {
        Self {
            id: value.id,
            name: value.name,
            description: value.description,
        }
    }
}

impl From<worlds::tool::ToolOutput> for ToolOutput {
    fn from(value: worlds::tool::ToolOutput) -> Self {
        Self { text: value.text }
    }
}

impl From<worlds::exporter::ExporterMeta> for ExporterMeta {
    fn from(value: worlds::exporter::ExporterMeta) -> Self {
        Self {
            id: value.id,
            name: value.name,
            description: value.description,
        }
    }
}

impl From<ExportInput> for worlds::exporter::ExportInput {
    fn from(value: ExportInput) -> Self {
        Self {
            note: value.note,
            options: value
                .options
                .into_iter()
                .map(|o| worlds::exporter::ExportOption {
                    key: o.key,
                    value: o.value,
                })
                .collect(),
        }
    }
}

impl From<worlds::exporter::ExportOutput> for ExportOutput {
    fn from(value: worlds::exporter::ExportOutput) -> Self {
        Self {
            data: value.data,
            media_type: value.media_type,
            extension: value.extension,
        }
    }
}

impl From<worlds::command::CommandSpec> for CommandSpec {
    fn from(value: worlds::command::CommandSpec) -> Self {
        Self {
            id: value.id,
            name: value.name,
            description: value.description,
        }
    }
}

impl From<CommandInput> for worlds::command::CommandInput {
    fn from(value: CommandInput) -> Self {
        Self { args: value.args }
    }
}

impl From<worlds::command::CommandOutput> for CommandOutput {
    fn from(value: worlds::command::CommandOutput) -> Self {
        Self {
            text: value.text,
            exit_code: value.exit_code,
        }
    }
}

impl From<worlds::renderer::RendererClaim> for RendererClaim {
    fn from(value: worlds::renderer::RendererClaim) -> Self {
        Self {
            info_tag: value.info_tag,
        }
    }
}

impl From<RenderInput> for worlds::renderer::RenderInput {
    fn from(value: RenderInput) -> Self {
        Self { block: value.block }
    }
}

impl From<worlds::renderer::RenderedBlock> for RenderedBlock {
    fn from(value: worlds::renderer::RenderedBlock) -> Self {
        Self {
            text: value.text,
            a11y: A11y {
                role: value.a11y.role,
                label: value.a11y.label,
            },
        }
    }
}

// Compile-time auto-trait assertion.
const _: () = {
    const fn check<T: Send + Sync + Unpin>() {}
    const R: fn() = check::<WasmtimeRuntime>;
    const _: [(); 0] = [(); {
        let _ = R;
        0
    }];
};
