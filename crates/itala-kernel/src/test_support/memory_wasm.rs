//! [`MockWasmRuntime`] — a deterministic, budget-aware stand-in for a real
//! engine adapter, for host-wiring tests that must not compile WASM.
//!
//! The mock records the budgets it was handed, can script an instantiate
//! failure for any [`WasmError`] variant, and hands back a
//! [`MockGuestInstance`] whose per-surface outputs and queued call
//! failures are fully scripted — so lifecycle wiring can be pinned without
//! an engine.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use crate::wasm::{
    CommandInput, CommandOutput, CommandSpec, ComponentBytes, ExportInput, ExportOutput,
    ExporterMeta, GuestHostServices, GuestInstance, RenderInput, RenderedBlock, RendererClaim,
    ResourceBudget, ToolInput, ToolMeta, ToolOutput, WasmError, WasmRuntime,
};

/// Shared, scripted state behind every [`MockGuestInstance`] handle.
#[derive(Default)]
struct MockState {
    tool: Option<(ToolMeta, ToolOutput)>,
    exporter: Option<(ExporterMeta, ExportOutput)>,
    command: Option<(CommandSpec, CommandOutput)>,
    renderer: Option<(RendererClaim, RenderedBlock)>,
    queued_errors: VecDeque<WasmError>,
    last_command_input: Option<CommandInput>,
    calls: usize,
}

/// A scripted [`GuestInstance`]: canned per-surface outputs, a queue of
/// forced failures, and everything shared across clones.
#[derive(Clone, Default)]
pub struct MockGuestInstance {
    state: Arc<Mutex<MockState>>,
}

impl MockGuestInstance {
    /// An empty mock: every call fails [`WasmError::AbiMismatch`] until a
    /// surface is scripted.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Scripts the `tool` surface: `describe_tool` returns `meta`,
    /// `run_tool` returns `output`.
    ///
    /// # Panics
    /// Panics if the internal lock is poisoned (another task panicked while
    /// holding it).
    pub fn script_tool(&self, meta: ToolMeta, output: ToolOutput) {
        self.state.lock().expect("mock state lock").tool = Some((meta, output));
    }

    /// Scripts the `exporter` surface: `describe_exporter` returns `meta`,
    /// `run_exporter` returns `output`.
    ///
    /// # Panics
    /// Panics if the internal lock is poisoned (see [`Self::script_tool`]).
    pub fn script_exporter(&self, meta: ExporterMeta, output: ExportOutput) {
        self.state.lock().expect("mock state lock").exporter = Some((meta, output));
    }

    /// Scripts the `command` surface: `describe_command` returns `spec`,
    /// `run_command` returns `output`.
    ///
    /// # Panics
    /// Panics if the internal lock is poisoned (see [`Self::script_tool`]).
    pub fn script_command(&self, spec: CommandSpec, output: CommandOutput) {
        self.state.lock().expect("mock state lock").command = Some((spec, output));
    }

    /// Scripts the `renderer` surface: `describe_renderer` returns `claim`,
    /// `run_renderer` returns `output`.
    ///
    /// # Panics
    /// Panics if the internal lock is poisoned (see [`Self::script_tool`]).
    pub fn script_renderer(&self, claim: RendererClaim, output: RenderedBlock) {
        self.state.lock().expect("mock state lock").renderer = Some((claim, output));
    }

    /// Queues `error` for the next guest call of any kind (then clears).
    ///
    /// # Panics
    /// Panics if the internal lock is poisoned (see [`Self::script_tool`]).
    pub fn fail_next(&self, error: WasmError) {
        self.state
            .lock()
            .expect("mock state lock")
            .queued_errors
            .push_back(error);
    }

    /// How many guest calls have been served.
    ///
    /// # Panics
    /// Panics if the internal lock is poisoned (see [`Self::script_tool`]).
    #[must_use]
    pub fn call_count(&self) -> usize {
        self.state.lock().expect("mock state lock").calls
    }

    /// The arguments the most recent `run_command` was handed, so callers
    /// can pin argv passthrough without a real guest.
    ///
    /// # Panics
    /// Panics if the internal lock is poisoned (see [`Self::script_tool`]).
    #[must_use]
    pub fn last_command_args(&self) -> Option<Vec<String>> {
        self.state
            .lock()
            .expect("mock state lock")
            .last_command_input
            .as_ref()
            .map(|input| input.args.clone())
    }

    /// Serves one guest call: counts it, applies a queued forced failure if
    /// present, otherwise yields what `pick` scripts for the surface.
    fn serve<T>(&self, pick: impl FnOnce(&MockState) -> Option<T>) -> Result<T, WasmError> {
        let mut state = self.state.lock().expect("mock state lock");
        state.calls += 1;
        let forced = state.queued_errors.pop_front();
        let scripted = pick(&state);
        drop(state);
        if let Some(error) = forced {
            return Err(error);
        }
        scripted.ok_or(WasmError::AbiMismatch)
    }
}

#[async_trait]
impl GuestInstance for MockGuestInstance {
    async fn describe_tool(&self) -> Result<ToolMeta, WasmError> {
        self.serve(|s| s.tool.as_ref().map(|(m, _)| m.clone()))
    }

    async fn run_tool(&self, _input: ToolInput) -> Result<ToolOutput, WasmError> {
        self.serve(|s| s.tool.as_ref().map(|(_, o)| o.clone()))
    }

    async fn describe_exporter(&self) -> Result<ExporterMeta, WasmError> {
        self.serve(|s| s.exporter.as_ref().map(|(m, _)| m.clone()))
    }

    async fn run_exporter(&self, _input: ExportInput) -> Result<ExportOutput, WasmError> {
        self.serve(|s| s.exporter.as_ref().map(|(_, o)| o.clone()))
    }

    async fn describe_command(&self) -> Result<CommandSpec, WasmError> {
        self.serve(|s| s.command.as_ref().map(|(spec, _)| spec.clone()))
    }

    async fn run_command(&self, input: CommandInput) -> Result<CommandOutput, WasmError> {
        self.state
            .lock()
            .expect("mock state lock")
            .last_command_input = Some(input);
        self.serve(|s| s.command.as_ref().map(|(_, o)| o.clone()))
    }

    async fn describe_renderer(&self) -> Result<RendererClaim, WasmError> {
        self.serve(|s| s.renderer.as_ref().map(|(c, _)| c.clone()))
    }

    async fn run_renderer(&self, _input: RenderInput) -> Result<RenderedBlock, WasmError> {
        self.serve(|s| s.renderer.as_ref().map(|(_, o)| o.clone()))
    }
}

/// A scripted [`WasmRuntime`]: optionally fails every instantiate with a
/// fixed error; otherwise hands back its shared [`MockGuestInstance`] and
/// records the budgets it was given.
#[derive(Default)]
pub struct MockWasmRuntime {
    instantiate_error: Mutex<Option<WasmError>>,
    budgets: Mutex<Vec<ResourceBudget>>,
    guest: MockGuestInstance,
}

impl MockWasmRuntime {
    /// A passing mock: instantiate succeeds and returns a scripted guest.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A mock whose every instantiate call fails with `error`.
    #[must_use]
    pub fn with_instantiate_error(error: WasmError) -> Self {
        Self {
            instantiate_error: Mutex::new(Some(error)),
            budgets: Mutex::new(Vec::new()),
            guest: MockGuestInstance::new(),
        }
    }

    /// The most recent budget handed to [`WasmRuntime::instantiate`].
    ///
    /// # Panics
    /// Panics if the internal lock is poisoned (another task panicked while
    /// holding it).
    #[must_use]
    pub fn last_budget(&self) -> Option<ResourceBudget> {
        self.budgets.lock().expect("budgets lock").last().copied()
    }

    /// The scripted guest every successful instantiate returns (shared
    /// handle — script it before or after instantiating).
    #[must_use]
    pub const fn guest(&self) -> &MockGuestInstance {
        &self.guest
    }
}

#[async_trait]
impl WasmRuntime for MockWasmRuntime {
    async fn instantiate(
        &self,
        _component: &ComponentBytes,
        _services: Arc<dyn GuestHostServices>,
        budget: ResourceBudget,
    ) -> Result<Box<dyn GuestInstance>, WasmError> {
        self.budgets.lock().expect("budgets lock").push(budget);
        let scripted = self
            .instantiate_error
            .lock()
            .expect("instantiate error lock")
            .clone();
        if let Some(error) = scripted {
            return Err(error);
        }
        Ok(Box::new(self.guest.clone()))
    }
}

const _: () = {
    const fn check<T: Send + Sync + Unpin>() {}
    const R: fn() = check::<MockWasmRuntime>;
    const G: fn() = check::<MockGuestInstance>;
    const _: [(); 0] = [(); {
        let _ = (R, G);
        0
    }];
};

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn default_scripted_guest_mismatches_every_surface() {
        let guest = MockGuestInstance::new();
        assert_eq!(
            guest.describe_tool().await.unwrap_err(),
            WasmError::AbiMismatch
        );
    }
}
