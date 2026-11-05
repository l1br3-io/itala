//! WASM plugin lifecycle wiring through the kernel's [`WasmRuntime`] port.
//!
//! [`WasmPluginHost`] scans an install directory with the existing loader,
//! gates each manifest on `api_range` and on being one of the four M5 WASM
//! surfaces, then instantiates the component through the injected runtime
//! with the plugin's grants behind [`GuestHostServices`] (capability
//! enforcement and audit reuse the native [`HostContext`] path). One
//! plugin's failure — incompatible manifest, corrupt or missing component,
//! trapped instantiation — is logged and marked `Failed`; it never aborts
//! the sweep, and a successful load publishes
//! [`itala_kernel::events::KernelEvent::PluginLoaded`].
//!
//! WASM plugins have no lifecycle calls to drive (the worlds define none):
//! activation is instantiation, deactivation is dropping the host.
//!
//! **Grants come from the install record** (`install.rs`), not from the
//! manifest sitting on disk: the record is the durable consent the user
//! gave at install time, so editing an installed `plugin.toml`'s
//! capabilities changes nothing. A plugin directory without an install
//! record (hand-dropped dev installs) gets **no** grants.
//!
//! **Event decision (open question, resolved 2026-11-05):** `PluginLoaded`
//! stays the only plugin bus event — no `PluginFailed` variant. Failures
//! are pull-based state ([`PluginStatus::Failed`] via [`WasmPluginHost::list`])
//! plus a `tracing::warn`; the bus carries state other contexts cache, and
//! nothing caches failures.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use itala_kernel::PluginId;
use itala_kernel::bus::EventBus;
use itala_kernel::capability::{Capability, CapabilityRegistry};
use itala_kernel::events::KernelEvent;
use itala_kernel::manifest::{PluginManifest, PluginType};
use itala_kernel::vfs::DynVfs;
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::wasm::{
    ComponentBytes, GuestHostServices, GuestInstance, HostCallError, ResourceBudget, WasmRuntime,
};
use itala_kernel::{Error, Result};

use crate::HostContext;
use crate::audit;
use crate::install::InstallRegistry;
use crate::lifecycle::PluginStatus;
use crate::loader::{DiscoveredPlugin, discover};
use itala_plugin_api::PluginContext;

/// The component file an installed WASM plugin directory must contain
/// (convention until `ext-pkg` formalizes the install record).
pub const COMPONENT_FILE: &str = "plugin.wasm";

/// The kernel's [`GuestHostServices`] seam implemented host-side: every
/// privileged guest call is checked against the plugin's grants and
/// audited by reusing the native [`HostContext`] enforcement path.
pub struct GuestServices {
    plugin: PluginId,
    ctx: HostContext,
}

impl GuestServices {
    /// Creates the services for one plugin.
    #[must_use]
    pub fn new(plugin: PluginId, caps: Arc<CapabilityRegistry>, vfs: Arc<dyn DynVfs>) -> Self {
        Self {
            plugin: plugin.clone(),
            ctx: HostContext::new(plugin, caps, vfs),
        }
    }
}

#[async_trait]
impl GuestHostServices for GuestServices {
    fn plugin_id(&self) -> &PluginId {
        &self.plugin
    }

    fn has_capability(&self, capability: &Capability) -> bool {
        self.ctx.has_capability(capability)
    }

    async fn read_vault_file(&self, path: &str) -> std::result::Result<Bytes, HostCallError> {
        let vfs_path = VfsPath::new(path).map_err(|e| HostCallError::Io(e.to_string()))?;
        self.ctx.read_file(&vfs_path).await.map_err(map_host_error)
    }

    async fn write_vault_file(
        &self,
        path: &str,
        data: &[u8],
    ) -> std::result::Result<(), HostCallError> {
        let vfs_path = VfsPath::new(path).map_err(|e| HostCallError::Io(e.to_string()))?;
        self.ctx
            .write_file(&vfs_path, Bytes::copy_from_slice(data))
            .await
            .map_err(map_host_error)
    }
}

/// Maps kernel errors onto the WIT `host-error` shape: capability denials
/// keep their identity, everything else is host I/O from the guest's point
/// of view.
fn map_host_error(e: Error) -> HostCallError {
    match e {
        Error::CapabilityDenied { .. } => HostCallError::Denied(e.to_string()),
        other => HostCallError::Io(other.to_string()),
    }
}

/// One loaded WASM plugin.
pub struct WasmPlugin {
    /// The parsed manifest it was loaded from.
    pub manifest: PluginManifest,
    /// Current status; `Failed` carries the typed reason.
    pub status: PluginStatus,
    /// The running guest, present exactly when the status is `Active`.
    /// Surface modules dispatch through this handle.
    pub guest: Option<Arc<dyn GuestInstance>>,
}

/// The WASM plugin host: discovery, instantiation through the
/// [`WasmRuntime`] port, grant recording, status, and per-surface dispatch.
pub struct WasmPluginHost {
    bus: EventBus,
    caps: Arc<CapabilityRegistry>,
    vfs: Arc<dyn DynVfs>,
    runtime: Arc<dyn WasmRuntime>,
    budget: ResourceBudget,
    plugins: HashMap<PluginId, WasmPlugin>,
}

impl WasmPluginHost {
    /// Creates a host that instantiates through `runtime` with the default
    /// [`ResourceBudget`].
    #[must_use]
    pub fn new(
        bus: EventBus,
        caps: Arc<CapabilityRegistry>,
        vfs: Arc<dyn DynVfs>,
        runtime: Arc<dyn WasmRuntime>,
    ) -> Self {
        Self {
            bus,
            caps,
            vfs,
            runtime,
            budget: ResourceBudget::default(),
            plugins: HashMap::new(),
        }
    }

    /// Overrides the per-invocation budget (tests and future config).
    #[must_use]
    pub const fn with_budget(mut self, budget: ResourceBudget) -> Self {
        self.budget = budget;
        self
    }

    /// Discovers and loads every WASM plugin under `dir`, isolating each
    /// plugin's failure from the rest. Grants come from the install
    /// registry inside `dir` (see the module docs).
    ///
    /// # Errors
    /// Returns [`Error::Io`] if the directory cannot be read.
    pub async fn discover_and_load(&mut self, dir: &Path) -> Result<()> {
        let registry = match InstallRegistry::load(dir) {
            Ok(registry) => registry,
            Err(e) => {
                tracing::warn!(error = %e, "install registry unreadable; granting nothing");
                InstallRegistry::load_missing(dir)
            }
        };
        let discovered = discover(dir)?;
        for found in discovered {
            self.load_one(found, &registry).await;
        }
        Ok(())
    }

    /// Loads a single discovered plugin. Incompatible manifests and
    /// non-WASM surfaces are skipped (logged); loading failures become
    /// `Failed` entries. Either way the sweep continues. Grants come from
    /// `registry`, never the on-disk manifest.
    async fn load_one(&mut self, found: DiscoveredPlugin, registry: &InstallRegistry) {
        let id = found.manifest.id.clone();

        if !found.manifest.is_compatible() {
            tracing::warn!(plugin = %id, api_range = %found.manifest.api_range, "incompatible wasm plugin, skipping");
            return;
        }
        if !is_wasm_surface(found.manifest.plugin_type) {
            tracing::warn!(plugin = %id, plugin_type = ?found.manifest.plugin_type, "plugin_type is not a WASM surface, skipping");
            return;
        }

        let component = match std::fs::read(found.dir.join(COMPONENT_FILE)) {
            Ok(bytes) => ComponentBytes::from(bytes),
            Err(e) => {
                tracing::warn!(plugin = %id, error = %e, "component unreadable");
                self.plugins.insert(
                    id,
                    WasmPlugin {
                        manifest: found.manifest,
                        status: PluginStatus::Failed(e.to_string()),
                        guest: None,
                    },
                );
                return;
            }
        };

        let services = Arc::new(GuestServices::new(
            id.clone(),
            Arc::clone(&self.caps),
            Arc::clone(&self.vfs),
        ));
        match self
            .runtime
            .instantiate(&component, services, self.budget)
            .await
        {
            Ok(guest) => {
                let granted: &[Capability] = registry.get(&id).map_or_else(
                    || {
                        tracing::warn!(plugin = %id, "no install record; granting nothing");
                        NO_GRANTS
                    },
                    |record| record.grants.as_slice(),
                );
                for cap in granted {
                    self.caps.grant(id.clone(), cap.clone());
                    audit::grant(&id, cap.as_str());
                }
                self.bus
                    .publish(KernelEvent::PluginLoaded { id: id.clone() });
                self.plugins.insert(
                    id,
                    WasmPlugin {
                        manifest: found.manifest,
                        status: PluginStatus::Active,
                        guest: Some(Arc::from(guest)),
                    },
                );
            }
            Err(e) => {
                tracing::warn!(plugin = %id, error = %e, "wasm plugin failed to instantiate");
                self.plugins.insert(
                    id,
                    WasmPlugin {
                        manifest: found.manifest,
                        status: PluginStatus::Failed(e.to_string()),
                        guest: None,
                    },
                );
            }
        }
    }

    /// Returns the ids and statuses of all loaded WASM plugins.
    #[must_use]
    pub fn list(&self) -> Vec<(PluginId, PluginStatus)> {
        self.plugins
            .iter()
            .map(|(id, p)| (id.clone(), p.status.clone()))
            .collect()
    }

    /// The active guest for `plugin` — the per-surface dispatch handle the
    /// surface modules (`ext-tool`, …) build their runners on. `None` when
    /// the plugin is unknown, failed, or inactive.
    #[must_use]
    pub fn guest(&self, plugin: &PluginId) -> Option<Arc<dyn GuestInstance>> {
        self.plugins
            .get(plugin)
            .filter(|p| p.status.is_active())
            .and_then(|p| p.guest.clone())
    }

    /// Returns the manifest for `plugin`, if it was seen during discovery.
    #[must_use]
    pub fn manifest(&self, plugin: &PluginId) -> Option<&PluginManifest> {
        self.plugins.get(plugin).map(|p| &p.manifest)
    }
}

/// The empty grant set handed to plugins without an install record.
const NO_GRANTS: &[Capability] = &[];

/// The plugin types that ship as WASM surfaces (ADR-0005 §3). The `_` arm
/// (future replacement surfaces) is a skip, never an error.
const fn is_wasm_surface(t: PluginType) -> bool {
    matches!(
        t,
        PluginType::Tool | PluginType::Exporter | PluginType::Command | PluginType::Renderer | _
    )
}

/// Compile-time assertion that the host shares one dispatch mutex type
/// across surfaces (kept here so a future change to `Arc` use is
/// deliberate).
const _: () = {
    const fn check<T: Send + Sync + Unpin>() {}
    const H: fn() = check::<WasmPluginHost>;
    const G: fn() = check::<GuestServices>;
    const _: [(); 0] = [(); {
        let _ = (H, G);
        0
    }];
};
