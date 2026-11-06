//! Exporter-surface dispatch (ext-export): describe and export over
//! loaded `Exporter` plugins through the kernel payload records.
//!
//! [`ExporterRunner`] follows the [`ToolRunner`](crate::tool) template and
//! routes on the **manifest's** declared `plugin_type` (a lying component
//! that fails the exporter ABI surfaces as a typed
//! [`ExportRunError::Engine`](WasmError::AbiMismatch)), running under the
//! budget the host instantiated the guest with.
//!
//! One boundary is different from the tool surface, by spec: exporter
//! output is **bytes**, and the bytes are the artifact — the host never
//! post-processes `data`. Only the metadata strings that reach
//! human-facing status lines (`media_type`, `extension`) and guest error
//! text are flattened through [`crate::sanitize_guest_text`], so no
//! consumer can forget that plugin text is untrusted.

use itala_kernel::PluginId;
use itala_kernel::manifest::{PluginManifest, PluginType};
use itala_kernel::wasm::{ExportInput, ExportOutput, ExporterMeta, WasmError};
use thiserror::Error as ThisError;

use crate::lifecycle::PluginStatus;
use crate::output::sanitize_guest_text;
use crate::wasm::WasmPluginHost;

/// Why an exporter describe or export failed. Every mode is typed so
/// callers (and the CLI's exit taxonomy) match on cause, never on message
/// scraping.
#[derive(Debug, Clone, PartialEq, Eq, ThisError)]
#[non_exhaustive]
pub enum ExportRunError {
    /// No loaded plugin carries this id.
    #[error("no loaded plugin with id {0}")]
    UnknownPlugin(PluginId),
    /// The plugin exists but its manifest declares a non-exporter surface.
    #[error("plugin {id} is not an exporter (declares {plugin_type:?})")]
    NotAnExporter {
        /// The plugin that was asked to run as an exporter.
        id: PluginId,
        /// The surface its manifest actually declares.
        plugin_type: PluginType,
    },
    /// Exporter-typed but not runnable — instantiation failed or it is not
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

/// Dispatches the exporter surface over one loaded plugin host.
pub struct ExporterRunner<'a> {
    host: &'a WasmPluginHost,
}

impl<'a> ExporterRunner<'a> {
    /// Builds a runner over `host`.
    #[must_use]
    pub const fn new(host: &'a WasmPluginHost) -> Self {
        Self { host }
    }

    /// Lists the installed exporter plugins: every active plugin whose
    /// manifest declares `exporter`, described live through its
    /// `describe` export, sorted by id. A component that fails the
    /// exporter ABI is skipped (logged) — listings stay best-effort and
    /// deterministic.
    pub async fn describe(&self) -> Vec<(PluginId, ExporterMeta)> {
        let mut exporters = Vec::new();
        for (id, status) in self.host.list() {
            if !status.is_active() {
                continue;
            }
            let Some(manifest) = self.host.manifest(&id) else {
                continue;
            };
            if !is_exporter(manifest) {
                continue;
            }
            let Some(guest) = self.host.guest(&id) else {
                continue;
            };
            match guest.describe_exporter().await {
                Ok(meta) => exporters.push((id, meta)),
                Err(e) => {
                    tracing::warn!(plugin = %id, error = %e, "exporter describe failed; skipping");
                }
            }
        }
        exporters.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        exporters
    }

    /// Exports `input` through the exporter `id`, under the budget the
    /// host instantiated its guest with and the grants its install record
    /// consented to (both applied upstream of this call).
    ///
    /// The returned `data` bytes pass through untouched — they are the
    /// artifact. Only the status-line metadata (`media_type`,
    /// `extension`) is flattened.
    ///
    /// # Errors
    /// [`ExportRunError::UnknownPlugin`] when no loaded plugin carries
    /// the id; [`ExportRunError::NotAnExporter`] when the manifest
    /// declares another surface; [`ExportRunError::NotRunnable`] when the
    /// plugin failed to load; [`ExportRunError::Engine`] for engine
    /// failures (budgets, traps, ABI mismatch) and guest-reported errors.
    pub async fn export(
        &self,
        id: &PluginId,
        input: ExportInput,
    ) -> Result<ExportOutput, ExportRunError> {
        let Some(manifest) = self.host.manifest(id) else {
            return Err(ExportRunError::UnknownPlugin(id.clone()));
        };
        if !is_exporter(manifest) {
            return Err(ExportRunError::NotAnExporter {
                id: id.clone(),
                plugin_type: manifest.plugin_type,
            });
        }
        let Some(guest) = self.host.guest(id) else {
            return Err(ExportRunError::NotRunnable {
                id: id.clone(),
                reason: self.status_reason(id),
            });
        };
        let output = guest.run_exporter(input).await.map_err(map_engine_error)?;
        Ok(ExportOutput {
            data: output.data,
            media_type: sanitize_guest_text(&output.media_type),
            extension: sanitize_guest_text(&output.extension),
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

/// Whether the manifest declares the exporter surface.
fn is_exporter(manifest: &PluginManifest) -> bool {
    manifest.plugin_type == PluginType::Exporter
}

/// Guest-authored error text is flattened before it can reach a terminal;
/// every other engine failure is host-authored and passes through typed.
fn map_engine_error(e: WasmError) -> ExportRunError {
    match e {
        WasmError::GuestError(text) => {
            ExportRunError::Engine(WasmError::GuestError(sanitize_guest_text(&text)))
        }
        other => ExportRunError::Engine(other),
    }
}

const _: () = {
    const fn check<T: Send + Sync + Unpin>() {}
    const E: fn() = check::<ExportRunError>;
    const _: [(); 0] = [(); {
        let _ = E;
        0
    }];
};
