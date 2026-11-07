//! Command-surface dispatch (ext-command): registration and exec over
//! loaded `Command` plugins through the kernel payload records.
//!
//! [`CommandRunner`] follows the [`ToolRunner`](crate::tool) template with
//! one routing difference: commands are addressed by their **declared
//! name** (the `command-spec` field the WIT contract says the CLI routes
//! on), not by plugin id. Registration — [`CommandRunner::describe`] —
//! rejects names that collide with built-in CLI verbs the caller supplies,
//! so a plugin command can never shadow `itala <verb>` (the boundary the
//! spec sets while dynamic top-level registration stays an open question).
//!
//! Every guest-authored string crosses [`crate::sanitize_guest_text`];
//! the `exit_code` passes through untouched — a command's process-style
//! status is its own report, not text the host interprets.

use std::sync::Arc;

use itala_kernel::PluginId;
use itala_kernel::manifest::{PluginManifest, PluginType};
use itala_kernel::wasm::{CommandInput, CommandOutput, CommandSpec, GuestInstance, WasmError};
use thiserror::Error as ThisError;

use crate::sanitize_guest_text;
use crate::wasm::WasmPluginHost;

/// One registered command: its declared spec plus the plugin that
/// provides it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredCommand {
    /// The plugin whose guest declared this command.
    pub plugin: PluginId,
    /// The declared identity; the CLI routes on `spec.name`.
    pub spec: CommandSpec,
}

/// Why a command registration or exec failed. Every mode is typed so
/// callers (and the CLI's exit taxonomy) match on cause, never on message
/// scraping.
#[derive(Debug, Clone, PartialEq, Eq, ThisError)]
#[non_exhaustive]
pub enum CommandRunError {
    /// No runnable command-typed plugin declares this name.
    #[error("no installed command named {name}")]
    UnknownCommand {
        /// The requested command name.
        name: String,
    },
    /// A plugin declares this name, but it collides with a built-in CLI
    /// verb, so registration rejected it — plugin commands may not shadow
    /// built-ins.
    #[error(
        "command name {name:?} collides with a built-in verb; registration rejected plugin {plugin}"
    )]
    NameCollision {
        /// The rejected command name.
        name: String,
        /// The plugin that declared it.
        plugin: PluginId,
    },
    /// The guest call itself failed: budgets, traps, ABI mismatch, or the
    /// guest's own reported error (text already flattened).
    #[error(transparent)]
    Engine(#[from] WasmError),
}

/// Dispatches the command surface over one loaded plugin host.
pub struct CommandRunner<'a> {
    host: &'a WasmPluginHost,
}

impl<'a> CommandRunner<'a> {
    /// Builds a runner over `host`.
    #[must_use]
    pub const fn new(host: &'a WasmPluginHost) -> Self {
        Self { host }
    }

    /// The registered command set: every active plugin whose manifest
    /// declares `command`, described live through its `describe` export
    /// and sorted by name (the usage-listing order). A command whose
    /// declared name collides with a `builtin_verb` is rejected here —
    /// skipped and logged, never listed as available. A component that
    /// fails the command ABI is likewise skipped; listings stay
    /// best-effort and deterministic.
    pub async fn describe(&self, builtin_verbs: &[&str]) -> Vec<RegisteredCommand> {
        let mut commands = Vec::new();
        for (id, spec, _guest) in self.described_candidates().await {
            if builtin_verbs.contains(&spec.name.as_str()) {
                tracing::warn!(
                    plugin = %id,
                    name = %spec.name,
                    "command name collides with a built-in verb; rejecting registration"
                );
            } else {
                commands.push(RegisteredCommand { plugin: id, spec });
            }
        }
        commands.sort_by(|a, b| {
            a.spec
                .name
                .cmp(&b.spec.name)
                .then_with(|| a.plugin.as_str().cmp(b.plugin.as_str()))
        });
        commands
    }

    /// Runs the command named `name` with `args` verbatim, under the
    /// budget the host instantiated its guest with and the grants its
    /// install record consented to (both applied upstream of this call).
    ///
    /// Duplicate declared names resolve to the lowest plugin id, so
    /// routing never depends on iteration order.
    ///
    /// # Errors
    /// [`CommandRunError::UnknownCommand`] when no runnable command
    /// declares the name; [`CommandRunError::NameCollision`] when one
    /// does but the name is a built-in verb (rejected at registration);
    /// [`CommandRunError::Engine`] for engine failures (budgets, traps,
    /// ABI mismatch) and guest-reported errors.
    pub async fn exec(
        &self,
        name: &str,
        args: &[String],
        builtin_verbs: &[&str],
    ) -> Result<CommandOutput, CommandRunError> {
        let Some((id, _spec, guest)) = self
            .described_candidates()
            .await
            .into_iter()
            .find(|(_, spec, _)| spec.name == name)
        else {
            return Err(CommandRunError::UnknownCommand {
                name: name.to_string(),
            });
        };
        if builtin_verbs.contains(&name) {
            return Err(CommandRunError::NameCollision {
                name: name.to_string(),
                plugin: id,
            });
        }
        let output = guest
            .run_command(CommandInput {
                args: args.to_vec(),
            })
            .await
            .map_err(map_engine_error)?;
        Ok(CommandOutput {
            text: sanitize_guest_text(&output.text),
            exit_code: output.exit_code,
        })
    }

    /// Every runnable command-typed plugin described live, sorted by
    /// plugin id (the deterministic duplicate-name order). Non-command
    /// surfaces, inactive plugins, and ABI failures are skipped — they
    /// declare no routable name.
    async fn described_candidates(&self) -> Vec<(PluginId, CommandSpec, Arc<dyn GuestInstance>)> {
        let mut candidates = Vec::new();
        let mut loaded: Vec<_> = self.host.list();
        loaded.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        for (id, status) in loaded {
            if !status.is_active() {
                continue;
            }
            let Some(manifest) = self.host.manifest(&id) else {
                continue;
            };
            if !is_command(manifest) {
                continue;
            }
            let Some(guest) = self.host.guest(&id) else {
                continue;
            };
            match guest.describe_command().await {
                Ok(spec) => candidates.push((id, spec, guest)),
                Err(e) => {
                    tracing::warn!(plugin = %id, error = %e, "command describe failed; skipping");
                }
            }
        }
        candidates
    }
}

/// Whether the manifest declares the command surface.
fn is_command(manifest: &PluginManifest) -> bool {
    manifest.plugin_type == PluginType::Command
}

/// Guest-authored error text is flattened before it can reach a terminal;
/// every other engine failure is host-authored and passes through typed.
fn map_engine_error(e: WasmError) -> CommandRunError {
    match e {
        WasmError::GuestError(text) => {
            CommandRunError::Engine(WasmError::GuestError(sanitize_guest_text(&text)))
        }
        other => CommandRunError::Engine(other),
    }
}

const _: () = {
    const fn check<T: Send + Sync + Unpin>() {}
    const E: fn() = check::<CommandRunError>;
    const _: [(); 0] = [(); {
        let _ = E;
        0
    }];
};
