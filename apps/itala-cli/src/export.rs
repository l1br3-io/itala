//! `itala export` — export one note through a built-in format or an
//! installed exporter plugin (ext-export XP-2).
//!
//! The format argument resolves against the installed exporter plugins by
//! id (`export-txt` after installing the proving plugin). The artifact is
//! the guest's bytes: stdout carries them **exactly** — the status line
//! (format, media type, destination) goes to stderr so it can never
//! corrupt the output — and `--out` writes a host file, which must stay
//! outside the vault's `.itala/` (export artifacts are not vault state).
//!
//! Exit taxonomy: 0 success; 2 usage (unknown format — the error lists
//! what *is* available, built-ins first); 1 everything else (non-vault,
//! missing note, wrong-surface plugin, engine failure, write failure).

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use itala_kernel::PluginId;
use itala_kernel::bus::EventBus;
use itala_kernel::capability::CapabilityRegistry;
use itala_kernel::vfs::DynVfs;
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::wasm::ExportInput;
use itala_plugin_host::sanitize_guest_text;
use itala_plugin_host::{ExporterRunner, WasmPluginHost};
use itala_vault::Vault;

/// Built-in export formats. None ship in M5 — this module adds plugin
/// exporters only, and the list stays so the unknown-format message (and
/// any future built-in) composes one "built-ins + installed" listing.
const BUILT_IN_FORMATS: &[&str] = &[];

/// Dispatches `itala export`.
///
/// # Errors
/// Non-vault roots, missing notes, wrong-surface plugins, engine
/// failures, and unwritable `--out` targets are runtime errors; an
/// unknown format is printed with the available formats and exits 2.
pub async fn handle_export(
    vault: &Path,
    out: Option<PathBuf>,
    format: String,
    note: String,
) -> Result<()> {
    let root = crate::plugin::canonical_existing(vault)?;
    if let Some(out) = &out {
        ensure_outside_itala(root.as_std_path(), out)?;
    }
    let vault = Vault::open(crate::open_vfs(&root)?)
        .await
        .with_context(|| format!("opening vault at {root}"))?;

    let p = VfsPath::new(&note).context("invalid note path")?;
    let n = vault
        .read_note(&p)
        .await
        .with_context(|| format!("reading note {note}"))?;
    let body = String::from_utf8_lossy(&n.body).into_owned();

    let runtime = itala_wasmtime::WasmtimeRuntime::new().context("starting the wasm engine")?;
    let host_vfs: Arc<dyn DynVfs> = Arc::from(crate::open_vfs(&root)?);
    let mut host = WasmPluginHost::new(
        EventBus::new(),
        Arc::new(CapabilityRegistry::new()),
        host_vfs,
        Arc::new(runtime),
    );
    // A vault with nothing installed has no plugins directory at all —
    // that means "no plugins", not a load failure.
    let plugins = crate::plugin::plugins_dir(root.as_std_path());
    if plugins.exists() {
        host.discover_and_load(&plugins)
            .await
            .context("loading installed plugins")?;
    }

    let runner = ExporterRunner::new(&host);
    let installed = runner.describe().await;
    let plugin_id = PluginId::new(&format);
    let known_exporter = installed.iter().any(|(id, _)| *id == plugin_id);
    if !known_exporter && host.manifest(&plugin_id).is_none() {
        // Unknown to the vault entirely: a usage error naming what *is*
        // available. An installed plugin of another surface is NOT
        // unknown — it falls through to the runner's typed mismatch.
        print_unknown_format(&format, &installed);
        std::process::exit(2);
    }

    let output = runner
        .export(
            &plugin_id,
            ExportInput {
                note: body,
                options: Vec::new(),
            },
        )
        .await
        .with_context(|| format!("exporting via {format}"))?;

    let destination = if let Some(path) = &out {
        std::fs::write(path, &output.data)
            .with_context(|| format!("writing {}", path.display()))?;
        path.display().to_string()
    } else {
        let stdout = std::io::stdout();
        let mut lock = stdout.lock();
        lock.write_all(&output.data).context("write stdout")?;
        lock.flush().context("write stdout")?;
        "stdout".to_string()
    };
    // Status on stderr always: stdout is the artifact when no --out.
    eprintln!(
        "exported {format} → {destination} ({}, .{})",
        output.media_type, output.extension
    );
    Ok(())
}

/// Prints the usage error for an unknown format, naming every available
/// format — built-ins first, then installed exporters with their
/// human-readable names — and exits 2.
fn print_unknown_format(format: &str, installed: &[(PluginId, itala_kernel::wasm::ExporterMeta)]) {
    eprintln!("error: unknown export format \"{format}\"");
    let mut available: Vec<String> = BUILT_IN_FORMATS.iter().map(ToString::to_string).collect();
    // Plugin names are guest-authored text shown to a human: flattened.
    available.extend(
        installed
            .iter()
            .map(|(id, meta)| format!("{} ({})", id.as_str(), sanitize_guest_text(&meta.name))),
    );
    if available.is_empty() {
        eprintln!("no formats available: no built-in formats and no exporter plugins installed");
    } else {
        eprintln!("available formats: {}", available.join(", "));
    }
}

/// `--out` must stay outside the vault's `.itala/` directory — export
/// artifacts are not vault state, and dropping them beside the registry
/// would make the loader's directory untidy.
fn ensure_outside_itala(root: &Path, out: &Path) -> Result<()> {
    let abs =
        std::path::absolute(out).with_context(|| format!("resolving --out {}", out.display()))?;
    if abs.starts_with(root.join(".itala")) {
        bail!(
            "--out must stay outside the vault's .itala directory \
             (export artifacts are not vault state)"
        );
    }
    Ok(())
}
