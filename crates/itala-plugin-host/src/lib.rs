//! Discovery, loading, lifecycle, capability policy/audit, and panic
//! containment for Itala plugins.
//!
//! The host scans directories for `plugin.toml` manifests, verifies API-range
//! compatibility, drives the `initialize → activate → deactivate` lifecycle,
//! applies the capability policy/audit check to privileged calls routed
//! through `PluginContext`, and contains ordinary lifecycle-task panics.
//! Native M0 plugins are trusted in-process components: the capability checks
//! here are policy and audit, **not** a security sandbox, and panic
//! containment is resilience to ordinary bugs rather than isolation of
//! malicious code. WASM at M5 will make both guarantees enforceable for
//! third-party code (see
//! [ADR-0005](../../../docs/adrs/0005-plugin-trust-and-rollout.md)).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod audit;
pub mod command;
pub mod enforcement;
pub mod exporter;
pub mod host;
pub mod index;
pub mod install;
pub mod lifecycle;
pub mod loader;
pub mod output;
pub mod package;
pub mod registry;
pub mod renderer;
pub mod tool;
pub mod wasm;

pub use command::{CommandRunError, CommandRunner, RegisteredCommand};
pub use enforcement::HostContext;
pub use exporter::{ExportRunError, ExporterRunner};
pub use host::{PluginFactory, PluginHost};
pub use index::{
    Catalog, CatalogPackage, FetchedPackage, IndexError, VerifiedCatalog, fetch_catalog,
    fetch_package, pack_catalog, verify_catalog,
};
pub use install::{
    InstallError, InstallOptions, InstallRecord, InstallRegistry, install_package, uninstall,
};
pub use lifecycle::PluginStatus;
pub use loader::DiscoveredPlugin;
pub use output::sanitize_guest_text;
pub use package::{OpenedPackage, PackageError, PackageTrust, open_package, pack_package};
pub use registry::LoadedPlugin;
pub use renderer::{RegisteredRenderer, RenderRunError, RendererRunner};
pub use tool::{ToolRunError, ToolRunner};
pub use wasm::{COMPONENT_FILE, GuestServices, WasmPlugin, WasmPluginHost};
