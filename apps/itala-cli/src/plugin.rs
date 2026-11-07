//! `itala plugin` — local plugin management (ext-pkg PK-2), tool
//! execution (ext-tool TL-2), command execution (ext-command CM-2), and
//! index resolution (ext-index IX-2).
//!
//! `install` takes a local `.italapkg` path **or** a plugin name. A
//! name resolves through the curated index: fetch the signed catalog,
//! resolve the name, fetch the `.italapkg` over HTTPS, verify every
//! link (root key → catalog → publisher → package → hash), then hand
//! the bytes to the same consent + install path as a local file. Either
//! way `install` shows exactly what will be installed — id, version,
//! type, the publisher fingerprint (trust-on-first-use identity), and
//! the requested capabilities — then asks for consent unless `--yes`.
//! Unsigned local packages are refused unless `--allow-unsigned` (first
//! installs only; a recorded publisher can never be silently replaced);
//! index packages are always signed — the catalog's pin says so.
//!
//! `search` lists the index's rows matching a term, deterministic
//! (sorted by id, then version).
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
use ed25519_dalek::VerifyingKey;
use itala_kernel::PluginId;
use itala_kernel::bus::EventBus;
use itala_kernel::capability::CapabilityRegistry;
use itala_kernel::vfs::DynVfs;
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::wasm::ToolInput;
use itala_plugin_host::install::{self, InstallOptions};
use itala_plugin_host::package::{self, PackageTrust};
use itala_plugin_host::{
    CommandRunError, CommandRunner, ToolRunner, WasmPluginHost, fetch_catalog, fetch_package,
};
use itala_vault::Vault;
use serde::Deserialize;

/// The built-in curated index (a placeholder host until the real index
/// ships; dogfooding overrides it per vault — see [`index_settings`]).
const DEFAULT_INDEX_URL: &str = "https://index.itala.dev/catalog.json";

/// The built-in itala root key: hex ed25519 verifying key. A DEV
/// PLACEHOLDER (sha256 of a fixed phrase), rotated before any real
/// index ships — nothing signs catalogs under it today, so a default
/// install fails typed (`fetch failed`) rather than trusting anything.
const DEFAULT_ROOT_KEY_HEX: &str =
    "cceb42b50cea142e41526f10c946a96d8a735900bf3cdf6a5817f210c2282fe0";

/// The `[plugins]` section of `.itala/config.toml`.
#[derive(Debug, Default, Deserialize)]
struct PluginsConfig {
    /// The catalog URL override (mirrors keep the itala root key; a
    /// third-party index also sets `root_key`).
    index: Option<String>,
    /// The hex ed25519 verifying key pinning the catalog (dogfooding /
    /// third-party indexes).
    root_key: Option<String>,
}

/// The vault config document (only the sections this CLI reads; other
/// sections pass through unknown, so future config stays loadable).
#[derive(Debug, Default, Deserialize)]
struct VaultConfig {
    #[serde(default)]
    plugins: PluginsConfig,
}

/// Resolves the index URL and root key: built-in defaults, overridden
/// per vault by `.itala/config.toml` `[plugins] index` / `root_key`.
fn index_settings(vault: &Path) -> Result<(String, VerifyingKey)> {
    let path = vault.join(".itala").join("config.toml");
    let config: VaultConfig = match std::fs::read_to_string(&path) {
        Ok(raw) => toml::from_str(&raw)
            .with_context(|| format!("reading vault config {}", path.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => VaultConfig::default(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let url = config
        .plugins
        .index
        .unwrap_or_else(|| DEFAULT_INDEX_URL.into());
    let root_hex = config
        .plugins
        .root_key
        .unwrap_or_else(|| DEFAULT_ROOT_KEY_HEX.into());
    let root = parse_root_key(&root_hex)?;
    Ok((url, root))
}

/// Decodes a hex root key; a malformed override fails closed with the
/// offending config line named.
fn parse_root_key(hex_key: &str) -> Result<VerifyingKey> {
    let mut bytes = [0u8; 32];
    if hex_key.len() != 64 || !hex_key.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("`root_key` must be 64 hex characters, got {hex_key:?}");
    }
    for (i, slot) in bytes.iter_mut().enumerate() {
        *slot = hex_val(hex_key.as_bytes()[i * 2]) << 4 | hex_val(hex_key.as_bytes()[i * 2 + 1]);
    }
    VerifyingKey::from_bytes(&bytes).context("root_key is not a valid ed25519 key")
}

/// One ASCII hex digit's value; callers pre-validate with
/// `is_ascii_hexdigit`, so the fallback arm is unreachable.
const fn hex_val(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => 0,
    }
}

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
    /// Install a plugin from a local `.italapkg` or, by name, from the
    /// curated index.
    Install {
        /// A local `.italapkg` path, or a plugin name resolved through
        /// the index.
        package: String,
        /// Vault root directory. Default: current directory.
        #[arg(long, default_value = ".")]
        vault: PathBuf,
        /// Skip the capability consent prompt.
        #[arg(long)]
        yes: bool,
        /// Allow an unsigned package (local files only, first installs
        /// only — index packages are always signed).
        #[arg(long)]
        allow_unsigned: bool,
    },
    /// Search the curated index for packages by name substring.
    Search {
        /// Case-insensitive name substring.
        term: String,
        /// Vault root directory. Default: current directory.
        #[arg(long, default_value = ".")]
        vault: PathBuf,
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
        } => {
            // A local file is a path; anything else is an index name.
            if Path::new(&package).is_file() {
                install(Path::new(&package), &vault, yes, allow_unsigned)
            } else {
                install_from_index(&package, &vault, yes).await
            }
        }
        PluginAction::Search { term, vault } => search(&term, &vault).await,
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

/// Installs by name through the curated index: fetch + verify the
/// catalog, resolve the name, fetch + chain-verify the package, then
/// the same consent + install path as a local file. Every failure is
/// typed and writes nothing.
async fn install_from_index(name: &str, vault: &Path, yes: bool) -> Result<()> {
    let (url, root) = index_settings(vault)?;
    let catalog = fetch_catalog(&url, &root)
        .await
        .with_context(|| format!("fetching the plugin index at {url}"))?;
    let row = catalog
        .resolve(name)
        .with_context(|| format!("resolving {name} in the index"))?;
    let fetched = fetch_package(row)
        .await
        .with_context(|| format!("fetching {} {}", row.id, row.version))?;

    // The catalog's publisher pin already vouches for identity; show it
    // and the consent summary exactly like a local install.
    let manifest = &fetched.opened.manifest;
    let PackageTrust::Verified {
        publisher_fingerprint,
    } = &fetched.opened.trust
    else {
        bail!("index packages are always signed; this one is not — refusing");
    };
    println!("publisher fingerprint: {publisher_fingerprint}");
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
    let record = install::install_package(
        &fetched.bytes,
        &format!("index:{}", row.url),
        &plugins_dir(vault),
        InstallOptions::default(),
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

/// Lists the index rows whose id contains `term` (case-insensitive),
/// sorted by id then version — deterministic rows.
async fn search(term: &str, vault: &Path) -> Result<()> {
    let (url, root) = index_settings(vault)?;
    let catalog = fetch_catalog(&url, &root)
        .await
        .with_context(|| format!("fetching the plugin index at {url}"))?;
    let needle = term.to_lowercase();
    let mut rows: Vec<_> = catalog
        .packages()
        .iter()
        .filter(|p| p.id.to_lowercase().contains(&needle))
        .collect();
    rows.sort_by(|a, b| a.id.cmp(&b.id).then(a.version.cmp(&b.version)));
    if rows.is_empty() {
        println!("no packages matching {term:?} in the index");
        return Ok(());
    }
    for row in rows {
        println!(
            "{}  {}  {}",
            row.id,
            row.version,
            plugin_type_str(row.plugin_type)
        );
    }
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
