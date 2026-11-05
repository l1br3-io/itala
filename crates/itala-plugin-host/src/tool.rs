//! Tool-surface dispatch (ext-tool): describe and run over loaded `Tool`
//! plugins through the kernel payload records.
//!
//! [`ToolRunner`] is the template for the other three surfaces: it routes
//! on the **manifest's** declared `plugin_type` (a lying component that
//! fails the tool ABI surfaces as a typed [`ToolRunError::Engine`]), runs
//! under the budget the host instantiated the guest with, and flattens
//! every guest-authored string — output and error text — through
//! [`sanitize_guest_text`](crate::sanitize_guest_text) so no consumer can
//! forget that plugin text is untrusted.

use itala_kernel::PluginId;
use itala_kernel::manifest::{PluginManifest, PluginType};
use itala_kernel::wasm::{ToolInput, ToolMeta, ToolOutput, WasmError};
use thiserror::Error as ThisError;

use crate::lifecycle::PluginStatus;
use crate::output::sanitize_guest_text;
use crate::wasm::WasmPluginHost;

/// Why a tool describe or run failed. Every mode is typed so callers (and
/// the CLI's exit taxonomy) match on cause, never on message scraping.
#[derive(Debug, Clone, PartialEq, Eq, ThisError)]
#[non_exhaustive]
pub enum ToolRunError {
    /// No loaded plugin carries this id.
    #[error("no loaded plugin with id {0}")]
    UnknownPlugin(PluginId),
    /// The plugin exists but its manifest declares a non-tool surface.
    #[error("plugin {id} is not a tool (declares {plugin_type:?})")]
    NotATool {
        /// The plugin that was asked to run as a tool.
        id: PluginId,
        /// The surface its manifest actually declares.
        plugin_type: PluginType,
    },
    /// Tool-typed but not runnable — instantiation failed or it is not
    /// active; carries the load-time reason.
    #[error("plugin {id} is not runnable: {reason}")]
    NotRunnable {
        /// The plugin that was asked to run.
        id: PluginId,
        /// Why it cannot run (its recorded load failure).
        reason: String,
    },
    /// The guest call itself failed: budgets, traps, ABI mismatch, or the
    /// guest's own reported error (text already flattened).
    #[error(transparent)]
    Engine(#[from] WasmError),
}

/// Dispatches the tool surface over one loaded plugin host.
pub struct ToolRunner<'a> {
    host: &'a WasmPluginHost,
}

impl<'a> ToolRunner<'a> {
    /// Builds a runner over `host`.
    #[must_use]
    pub const fn new(host: &'a WasmPluginHost) -> Self {
        Self { host }
    }

    /// Lists the installed tool plugins: every active plugin whose manifest
    /// declares `tool`, described live through its `describe` export,
    /// sorted by id. A component that fails the tool ABI is skipped (logged)
    /// — listings stay best-effort and deterministic.
    pub async fn describe(&self) -> Vec<(PluginId, ToolMeta)> {
        let mut tools = Vec::new();
        for (id, status) in self.host.list() {
            if !status.is_active() {
                continue;
            }
            let Some(manifest) = self.host.manifest(&id) else {
                continue;
            };
            if !is_tool(manifest) {
                continue;
            }
            let Some(guest) = self.host.guest(&id) else {
                continue;
            };
            match guest.describe_tool().await {
                Ok(meta) => tools.push((id, meta)),
                Err(e) => {
                    tracing::warn!(plugin = %id, error = %e, "tool describe failed; skipping");
                }
            }
        }
        tools.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        tools
    }

    /// Runs the tool `id` over `input`, under the budget the host
    /// instantiated its guest with and the grants its install record
    /// consented to (both applied upstream of this call).
    ///
    /// # Errors
    /// [`ToolRunError::UnknownPlugin`] when no loaded plugin carries the
    /// id; [`ToolRunError::NotATool`] when the manifest declares another
    /// surface; [`ToolRunError::NotRunnable`] when the plugin failed to
    /// load; [`ToolRunError::Engine`] for engine failures (budgets, traps,
    /// ABI mismatch) and guest-reported errors.
    pub async fn run(&self, id: &PluginId, input: ToolInput) -> Result<ToolOutput, ToolRunError> {
        let Some(manifest) = self.host.manifest(id) else {
            return Err(ToolRunError::UnknownPlugin(id.clone()));
        };
        if !is_tool(manifest) {
            return Err(ToolRunError::NotATool {
                id: id.clone(),
                plugin_type: manifest.plugin_type,
            });
        }
        let Some(guest) = self.host.guest(id) else {
            return Err(ToolRunError::NotRunnable {
                id: id.clone(),
                reason: self.status_reason(id),
            });
        };
        let output = guest.run_tool(input).await.map_err(map_engine_error)?;
        Ok(ToolOutput {
            text: sanitize_guest_text(&output.text),
        })
    }

    /// The recorded reason a known plugin is not runnable.
    fn status_reason(&self, id: &PluginId) -> String {
        self.host
            .list()
            .into_iter()
            .find(|(pid, _)| pid == id)
            .map_or_else(
                || "inactive".to_string(),
                |(_, status)| match status {
                    PluginStatus::Failed(reason) => reason,
                    other => format!("{other:?}"),
                },
            )
    }
}

/// Whether the manifest declares the tool surface.
fn is_tool(manifest: &PluginManifest) -> bool {
    manifest.plugin_type == PluginType::Tool
}

/// Guest-authored error text is flattened before it can reach a terminal;
/// every other engine failure is host-authored and passes through typed.
fn map_engine_error(e: WasmError) -> ToolRunError {
    match e {
        WasmError::GuestError(text) => {
            ToolRunError::Engine(WasmError::GuestError(sanitize_guest_text(&text)))
        }
        other => ToolRunError::Engine(other),
    }
}

const _: () = {
    const fn check<T: Send + Sync + Unpin>() {}
    const E: fn() = check::<ToolRunError>;
    const _: [(); 0] = [(); {
        let _ = E;
        0
    }];
};
