//! Renderer-surface dispatch (ext-render): tag claims and block rendering
//! over loaded `Renderer` plugins through the kernel payload records.
//!
//! [`RendererRunner`] follows the [`CommandRunner`](crate::command)
//! template with routing where commands are addressed by name: a renderer
//! is addressed by the **fence info tag it claims**, and the host — not
//! the guest — decides which blocks it sees. Routing derives the block's
//! tag word from the info string (its first whitespace-delimited word,
//! verbatim) and matches claims **exact first, then prefix**: an exact
//! claim (`box` for ` ```box `) always beats a prefix claim (`bo`), and
//! among prefixes the longest claim wins with the lowest plugin id
//! breaking ties — routing never depends on iteration order.
//!
//! The accessibility contract is enforced here: a guest that returns
//! empty accessibility metadata (no role or no label) fails typed with
//! [`RenderRunError::MissingA11y`] — never a default, never silently
//! dropped. Every guest-authored string that can reach a terminal
//! (`text`, `role`, `label`) crosses [`crate::sanitize_guest_text`].
//!
//! Block selection is host-side by spec: callers pass the fence info
//! string and the verbatim block body; no guest ever sees a whole note,
//! and the render path stays read-only.

use std::sync::Arc;

use itala_kernel::PluginId;
use itala_kernel::manifest::{PluginManifest, PluginType};
use itala_kernel::wasm::{GuestInstance, RenderInput, RenderedBlock, RendererClaim, WasmError};
use thiserror::Error as ThisError;

use crate::sanitize_guest_text;
use crate::wasm::WasmPluginHost;

/// One registered renderer: its claimed info tag plus the plugin that
/// provides it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredRenderer {
    /// The plugin whose guest declared this claim.
    pub plugin: PluginId,
    /// The fence info tag the renderer handles.
    pub claim: RendererClaim,
}

/// Why a render failed or did not dispatch. Every mode is typed so
/// callers match on cause, never on message scraping.
#[derive(Debug, Clone, PartialEq, Eq, ThisError)]
#[non_exhaustive]
pub enum RenderRunError {
    /// No runnable renderer-typed plugin claims this info tag — the
    /// block takes the caller's built-in path. Not a plugin failure.
    #[error("no renderer claims the info tag {info_tag:?}")]
    NoRenderer {
        /// The unmatched info tag (its tag word).
        info_tag: String,
    },
    /// The guest returned no accessibility metadata (empty role or
    /// label) — the a11y requirement is contract, so the output is
    /// rejected rather than defaulted.
    #[error("renderer {plugin} returned no accessibility metadata")]
    MissingA11y {
        /// The plugin whose output was rejected.
        plugin: PluginId,
    },
    /// The guest call itself failed: budgets, traps, ABI mismatch, or the
    /// guest's own reported error (text already flattened).
    #[error(transparent)]
    Engine(#[from] WasmError),
}

/// Dispatches the renderer surface over one loaded plugin host.
pub struct RendererRunner<'a> {
    host: &'a WasmPluginHost,
}

impl<'a> RendererRunner<'a> {
    /// Builds a runner over `host`.
    #[must_use]
    pub const fn new(host: &'a WasmPluginHost) -> Self {
        Self { host }
    }

    /// The registered claim set: every active plugin whose manifest
    /// declares `renderer`, described live through its `describe` export
    /// and sorted by claim then plugin id. A component claiming the
    /// empty tag is rejected here — an empty claim would prefix-match
    /// every tag in existence, so it is an invalid registration, skipped
    /// and logged. A component failing the renderer ABI is likewise
    /// skipped; listings stay best-effort and deterministic.
    pub async fn describe(&self) -> Vec<RegisteredRenderer> {
        let mut renderers = Vec::new();
        for (id, claim, _guest) in self.described_candidates().await {
            if claim.info_tag.is_empty() {
                tracing::warn!(
                    plugin = %id,
                    "renderer claim is empty; rejecting registration"
                );
            } else {
                renderers.push(RegisteredRenderer { plugin: id, claim });
            }
        }
        renderers.sort_by(|a, b| {
            a.claim
                .info_tag
                .cmp(&b.claim.info_tag)
                .then_with(|| a.plugin.as_str().cmp(b.plugin.as_str()))
        });
        renderers
    }

    /// Renders one code block through the renderer whose claim matches
    /// `info` (the fence's info string; its first word is the tag), under
    /// the budget the host instantiated its guest with.
    ///
    /// Unclaimed tags are [`RenderRunError::NoRenderer`] and never touch
    /// a guest. Claimed tags dispatch with the verbatim `block` body and
    /// return the rendered replacement — text and accessibility metadata
    /// both flattened — or a typed failure.
    ///
    /// # Errors
    /// [`RenderRunError::NoRenderer`] when no claim matches;
    /// [`RenderRunError::MissingA11y`] when the guest returns no
    /// accessibility metadata; [`RenderRunError::Engine`] for engine
    /// failures (budgets, traps, ABI mismatch) and guest-reported errors.
    pub async fn render(&self, info: &str, block: &str) -> Result<RenderedBlock, RenderRunError> {
        let tag = tag_word(info);
        let Some((_rank, id, guest)) = self.route(tag).await else {
            return Err(RenderRunError::NoRenderer {
                info_tag: tag.to_string(),
            });
        };
        let output = guest
            .run_renderer(RenderInput {
                block: block.to_string(),
            })
            .await
            .map_err(map_engine_error)?;
        if output.a11y.role.is_empty() || output.a11y.label.is_empty() {
            return Err(RenderRunError::MissingA11y { plugin: id });
        }
        Ok(RenderedBlock {
            text: sanitize_guest_text(&output.text),
            a11y: itala_kernel::wasm::A11y {
                role: sanitize_guest_text(&output.a11y.role),
                label: sanitize_guest_text(&output.a11y.label),
            },
        })
    }

    /// The best claimant for `tag` with its routing rank: exact matches
    /// first, then longer prefix claims, ties by lowest plugin id —
    /// `(0, ..)` beats `(1, ..)` beats `(2, ..)`.
    async fn route(&self, tag: &str) -> Option<(u32, PluginId, Arc<dyn GuestInstance>)> {
        let mut best: Option<(u32, PluginId, Arc<dyn GuestInstance>)> = None;
        for (id, claim, guest) in self.described_candidates().await {
            let Some(rank) = claim_rank(&claim.info_tag, tag) else {
                continue;
            };
            if best.as_ref().is_some_and(|(b, _, _)| *b <= rank) {
                continue;
            }
            best = Some((rank, id, guest));
        }
        best
    }

    /// Every runnable renderer-typed plugin described live, sorted by
    /// plugin id (the deterministic tie order). Non-renderer surfaces,
    /// inactive plugins, and ABI failures are skipped — they claim
    /// nothing.
    async fn described_candidates(&self) -> Vec<(PluginId, RendererClaim, Arc<dyn GuestInstance>)> {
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
            if !is_renderer(manifest) {
                continue;
            }
            let Some(guest) = self.host.guest(&id) else {
                continue;
            };
            match guest.describe_renderer().await {
                Ok(claim) => candidates.push((id, claim, guest)),
                Err(e) => {
                    tracing::warn!(plugin = %id, error = %e, "renderer describe failed; skipping");
                }
            }
        }
        candidates
    }
}

/// The info string's tag word: its first whitespace-delimited word,
/// verbatim (case-sensitive). `""` when the info string is empty or all
/// whitespace — and an empty tag can match no valid claim.
fn tag_word(info: &str) -> &str {
    info.split_whitespace().next().unwrap_or_default()
}

/// How well `claim` matches `tag`: the claim's byte distance from exact
/// — `Some(0)` for an exact claim, a positive distance for a prefix
/// claim (a longer, more specific claim sits closer to exact), `None`
/// for no match. Empty claims match nothing (they are rejected at
/// registration; this guard keeps `route` total anyway).
fn claim_rank(claim: &str, tag: &str) -> Option<u32> {
    if claim.is_empty() || !tag.starts_with(claim) {
        return None;
    }
    u32::try_from(tag.len() - claim.len()).ok()
}

/// Whether the manifest declares the renderer surface.
fn is_renderer(manifest: &PluginManifest) -> bool {
    manifest.plugin_type == PluginType::Renderer
}

/// Guest-authored error text is flattened before it can reach a terminal;
/// every other engine failure is host-authored and passes through typed.
fn map_engine_error(e: WasmError) -> RenderRunError {
    match e {
        WasmError::GuestError(text) => {
            RenderRunError::Engine(WasmError::GuestError(sanitize_guest_text(&text)))
        }
        other => RenderRunError::Engine(other),
    }
}

const _: () = {
    const fn check<T: Send + Sync + Unpin>() {}
    const E: fn() = check::<RenderRunError>;
    const _: [(); 0] = [(); {
        let _ = E;
        0
    }];
};
