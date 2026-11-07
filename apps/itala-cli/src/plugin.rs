//! `itala plugin` — local plugin management (ext-pkg PK-2), tool
//! execution (ext-tool TL-2), and command execution (ext-command CM-2).
//!
//! `install` shows exactly what will be installed — id, version, type,
//! the publisher fingerprint (trust-on-first-use identity), and the
//! requested capabilities — then asks for consent unless `--yes`.
//! Unsigned packages are refused unless `--allow-unsigned` (first installs
//! only; a recorded publisher can never be silently replaced).
//!
//! `run` dispatches an installed tool plugin over a note's body or loose
//! text through the real wasm engine, printing the guest's flattened
//! output one result per line.
//!
//! `exec` runs an installed command plugin by its declared name, argv
//! verbatim after it, flattening the guest's output text; a nonzero
//! plugin exit code fails the CLI with that code (clamped to 1..=255 —
//! wider codes wrap at the OS boundary and could masquerade as success),
//! never as a crash.

use std::io::BufRead;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Args, Subcommand};
use itala_kernel::PluginId;
use itala_kernel::bus::EventBus;
use itala_kernel::capability::CapabilityRegistry;
use itala_kernel::vfs::DynVfs;
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::wasm::ToolInput;
use itala_plugin_host::install::{self, InstallOptions};
use itala_plugin_host::package::{self, PackageTrust};
use itala_plugin_host::{CommandRunError, CommandRunner, ToolRunner, WasmPluginHost};
use itala_vault::Vault;

/// The CLI's built-in top-level verbs. Command plugins may not shadow
/// them — registration rejects the collision — so a future dynamic
/// `itala <name>` registration stays unambiguous. Keep in sync with the
/// `Commands` enum in `main.rs`.
const BUILTIN_VERBS: &[&str] = &[
    "init", "notes", "doc", "history", "graph", "search", "plugin", "export", "find", "version",
];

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
    /// Run an installed tool plugin over a note's body or loose text.
    Run {
        /// Plugin id, as shown by `plugin list`.
        id: String,
        /// Vault root directory. Default: current directory.
        #[arg(long, default_value = ".")]
        vault: PathBuf,
        #[command(flatten)]
        source: ToolSource,
    },
    /// Run an installed command plugin by its declared name.
    Exec {
        /// Command name, as shown by the unknown-name usage listing.
        name: String,
        /// Vault root directory. Default: current directory. Must come
        /// before `<name>`: everything after it is the command's argv.
        #[arg(long, default_value = ".")]
        vault: PathBuf,
        /// Arguments for the command, passed through verbatim.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

/// Where a tool's input text comes from — exactly one of the two.
#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
pub struct ToolSource {
    /// Note path (vault-relative) whose canonical Markdown body is input.
    #[arg(long)]
    note: Option<String>,
    /// Loose input text.
    #[arg(long)]
    input: Option<String>,
}

/// Dispatches the plugin command family.
///
/// # Errors
/// Typed package/install failures surface with user-facing messages
/// (the unsigned refusal names `--allow-unsigned`); tampered packages
/// fail before anything is written. `run` failures follow the search
/// family's exit taxonomy: usage errors are clap's (2), everything else —
/// non-vault, missing note, unknown or wrong-surface plugin, engine
/// failure — is a runtime error (1). `exec` additionally exits with a
/// command's own reported exit code when it succeeded as a call but
/// failed as a command.
pub async fn handle_plugin(action: PluginAction) -> Result<()> {
    match action {
        PluginAction::Install {
            package,
            vault,
            yes,
            allow_unsigned,
        } => install(&package, &vault, yes, allow_unsigned),
        PluginAction::Uninstall { id, vault } => uninstall(&id, &vault),
        PluginAction::List { vault } => list(&vault),
        PluginAction::Run {
            id,
            vault,
            source: ToolSource { note, input },
        } => run(&id, &vault, note, input).await,
        PluginAction::Exec { name, vault, args } => exec(&name, &vault, &args).await,
    }
}

/// Canonicalizes an existing vault root, never creating one (that is
/// `init`'s job).
pub fn canonical_existing(p: &Path) -> Result<camino::Utf8PathBuf> {
    let canon =
        std::fs::canonicalize(p).with_context(|| format!("opening vault at {}", p.display()))?;
    camino::Utf8PathBuf::from_path_buf(canon)
        .map_err(|e| anyhow!("vault root not UTF-8: {}", e.display()))
}

/// Runs one installed tool: open the vault, resolve the input text,
/// instantiate the installed plugins through the real engine, dispatch,
/// and print the flattened output.
async fn run(id: &str, vault: &Path, note: Option<String>, input: Option<String>) -> Result<()> {
    let root = canonical_existing(vault)?;
    let vault = Vault::open(crate::open_vfs(&root)?)
        .await
        .with_context(|| format!("opening vault at {root}"))?;

    let (text, note_path) = match (note, input) {
        (Some(path), None) => {
            let p = VfsPath::new(&path).context("invalid note path")?;
            let n = vault
                .read_note(&p)
                .await
                .with_context(|| format!("reading note {path}"))?;
            (String::from_utf8_lossy(&n.body).into_owned(), Some(path))
        }
        (None, Some(text)) => (text, None),
        // Unreachable from the CLI: the arg group demands exactly one.
        _ => bail!("exactly one of --note or --input is required"),
    };

    let host = loaded_host(&root).await?;
    let out = ToolRunner::new(&host)
        .run(&PluginId::new(id), ToolInput { text, note_path })
        .await
        .with_context(|| format!("running tool {id}"))?;

    // Guest text is already flattened host-side; one result per line.
    write_line_terminated(std::io::stdout(), &out.text)?;
    Ok(())
}

/// Instantiates the vault's installed plugins through the real engine —
/// the shared scaffolding of every dispatching subcommand (`run`,
/// `exec`, and `doc render`'s renderer consultation).
pub async fn loaded_host(root: &camino::Utf8Path) -> Result<WasmPluginHost> {
    let runtime = itala_wasmtime::WasmtimeRuntime::new().context("starting the wasm engine")?;
    let host_vfs: Arc<dyn DynVfs> = Arc::from(crate::open_vfs(root)?);
    let mut host = WasmPluginHost::new(
        EventBus::new(),
        Arc::new(CapabilityRegistry::new()),
        host_vfs,
        Arc::new(runtime),
    );
    host.discover_and_load(&plugins_dir(root.as_std_path()))
        .await
        .context("loading installed plugins")?;
    Ok(host)
}

/// Runs one installed command by its declared name: dispatch through the
/// real engine, print the flattened text, map the plugin's process-style
/// exit code onto the CLI.
async fn exec(name: &str, vault: &Path, args: &[String]) -> Result<()> {
    let root = canonical_existing(vault)?;
    let host = loaded_host(&root).await?;
    let runner = CommandRunner::new(&host);

    let out = match runner.exec(name, args, BUILTIN_VERBS).await {
        Ok(out) => out,
        Err(CommandRunError::UnknownCommand { .. }) => {
            // The usage error teaches: list what is installed.
            let installed = runner.describe(BUILTIN_VERBS).await;
            let listing = if installed.is_empty() {
                "  (no commands installed)".to_string()
            } else {
                installed
                    .iter()
                    .map(|c| {
                        format!(
                            "  {} — {} ({})",
                            c.spec.name,
                            c.spec.description,
                            c.plugin.as_str()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            bail!("no installed command named {name}; installed commands:\n{listing}");
        }
        Err(e) => return Err(anyhow!("running command {name}: {e}")),
    };

    if out.exit_code == 0 {
        write_line_terminated(std::io::stdout(), &out.text)?;
        Ok(())
    } else {
        // The command's own report goes to stderr, then its exit code
        // becomes the process's — a failing plugin is an outcome, not a
        // crash. Clamp to 1..=255: exit codes wrap modulo 256 at the OS
        // boundary, so wider codes must never masquerade as success.
        write_line_terminated(std::io::stderr(), &out.text)?;
        std::process::exit(
            i32::try_from(out.exit_code.clamp(1, 255)).expect("clamped into i32 range"),
        );
    }
}

/// Writes guest text (already flattened host-side) with the trailing
/// newline terminals want, flushed before any `process::exit`.
fn write_line_terminated(mut w: impl std::io::Write, text: &str) -> Result<()> {
    w.write_all(text.as_bytes()).context("write output")?;
    if !text.ends_with('\n') {
        w.write_all(b"\n").context("write output")?;
    }
    w.flush().context("flush output")?;
    Ok(())
}

/// The vault's installed-plugin directory (loader scan root).
pub fn plugins_dir(vault: &Path) -> PathBuf {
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
