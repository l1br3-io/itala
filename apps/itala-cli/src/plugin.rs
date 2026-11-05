//! `itala plugin` — local plugin management (ext-pkg PK-2).
//!
//! `install` shows exactly what will be installed — id, version, type,
//! the publisher fingerprint (trust-on-first-use identity), and the
//! requested capabilities — then asks for consent unless `--yes`.
//! Unsigned packages are refused unless `--allow-unsigned` (first installs
//! only; a recorded publisher can never be silently replaced).

use std::io::BufRead;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use clap::Subcommand;
use itala_kernel::PluginId;
use itala_plugin_host::install::{self, InstallOptions};
use itala_plugin_host::package::{self, PackageTrust};

/// The plugin-management subcommands.
#[derive(Debug, Subcommand)]
pub enum PluginAction {
    /// Install a plugin from a local `.italapkg` file.
    Install {
        /// Path to the `.italapkg` file.
        package: PathBuf,
        /// Vault root directory. Default: current directory.
        #[arg(long, default_value = ".")]
        vault: PathBuf,
        /// Skip the capability consent prompt.
        #[arg(long)]
        yes: bool,
        /// Allow an unsigned package (first installs only).
        #[arg(long)]
        allow_unsigned: bool,
    },
    /// Remove an installed plugin (directory + record + grants).
    Uninstall {
        /// Plugin id, as shown by `plugin list`.
        id: String,
        /// Vault root directory. Default: current directory.
        #[arg(long, default_value = ".")]
        vault: PathBuf,
    },
    /// List installed plugins.
    List {
        /// Vault root directory. Default: current directory.
        #[arg(long, default_value = ".")]
        vault: PathBuf,
    },
}

/// Dispatches the plugin command family.
///
/// # Errors
/// Typed package/install failures surface with user-facing messages
/// (the unsigned refusal names `--allow-unsigned`); tampered packages
/// fail before anything is written.
pub fn handle_plugin(action: PluginAction) -> Result<()> {
    match action {
        PluginAction::Install {
            package,
            vault,
            yes,
            allow_unsigned,
        } => install(&package, &vault, yes, allow_unsigned),
        PluginAction::Uninstall { id, vault } => uninstall(&id, &vault),
        PluginAction::List { vault } => list(&vault),
    }
}

fn plugins_dir(vault: &Path) -> PathBuf {
    vault.join(".itala").join("plugins")
}

fn install(package_path: &Path, vault: &Path, yes: bool, allow_unsigned: bool) -> Result<()> {
    let bytes = std::fs::read(package_path)
        .with_context(|| format!("reading {}", package_path.display()))?;
    let opened = package::open_package(&bytes).context("opening package")?;

    // Show exactly what is about to be installed, then get consent.
    let manifest = &opened.manifest;
    match &opened.trust {
        PackageTrust::Verified {
            publisher_fingerprint,
        } => {
            println!("publisher fingerprint: {publisher_fingerprint}");
        }
        PackageTrust::Unsigned => {
            println!("WARNING: this package is UNSIGNED — its origin cannot be verified");
        }
    }
    let caps = if manifest.capabilities.is_empty() {
        "none".to_string()
    } else {
        manifest
            .capabilities
            .iter()
            .map(|c| c.as_str().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    println!(
        "plugin {} {} ({}) requests capabilities: {caps}",
        manifest.id.as_str(),
        manifest.version,
        plugin_type_str(manifest.plugin_type),
    );
    if !yes {
        print!("install? [y/N] ");
        std::io::stdout().flush().ok();
        let mut answer = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut answer)
            .context("reading consent")?;
        if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
            bail!("aborted — nothing was installed");
        }
    }
    let source = format!("local:{}", file_name_of(package_path));
    let record = install::install_package(
        &bytes,
        &source,
        &plugins_dir(vault),
        InstallOptions { allow_unsigned },
    )?;
    println!(
        "installed {} {} — grants: {}",
        record.id.as_str(),
        record.version,
        if record.grants.is_empty() {
            "none".to_string()
        } else {
            record
                .grants
                .iter()
                .map(|c| c.as_str().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        }
    );
    Ok(())
}

fn uninstall(id: &str, vault: &Path) -> Result<()> {
    install::uninstall(&PluginId::new(id), &plugins_dir(vault))?;
    println!("uninstalled {id}");
    Ok(())
}

fn list(vault: &Path) -> Result<()> {
    let records = install::installed(&plugins_dir(vault))?;
    if records.is_empty() {
        println!("no plugins installed");
        return Ok(());
    }
    for record in records {
        let mut grants: Vec<&str> = record
            .grants
            .iter()
            .map(itala_kernel::Capability::as_str)
            .collect();
        grants.sort_unstable();
        println!(
            "{}  {}  {}  {}",
            record.id.as_str(),
            record.version,
            plugin_type_str(record.plugin_type),
            if grants.is_empty() {
                "-".to_string()
            } else {
                grants.join(",")
            }
        );
    }
    Ok(())
}

/// The `snake_case` plugin-type string (its serde form).
fn plugin_type_str(t: itala_kernel::manifest::PluginType) -> String {
    serde_json::to_value(t)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .ok_or_else(|| anyhow!("plugin type serialization"))
        .expect("PluginType serializes to a string")
}

fn file_name_of(path: &Path) -> &str {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("package")
}
