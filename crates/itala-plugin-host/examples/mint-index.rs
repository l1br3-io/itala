//! Mints a dogfooding index: signs the committed proving plugins into a
//! local catalog a vault can install from (the M5 dogfooding gate, see
//! `docs/DOGFOOD-M5.md`).
//!
//! ```sh
//! cargo run -p itala-plugin-host --example mint-index -- \
//!   crates/itala-wasmtime/tests/fixtures /tmp/itala-index
//! # then serve it:  python3 -m http.server -d /tmp/itala-index 8765
//! ```
//!
//! **Dev keys only.** The seeds below are fixed rehearsal material, not
//! the itala root key; a real index signs with held keys and the CLI's
//! built-in pin rotates before one ships. Everything here is local
//! trust rehearsal for the verify chain.
//!
//! Packages minted (id · type · capabilities):
//!
//! | id | type | capabilities | proves |
//! |----|------|--------------|--------|
//! | `word-count` | tool | none | `plugin run` |
//! | `export-txt` | exporter | none | `itala export` |
//! | `cmd-outline` | command | `vault.read` | `plugin exec` granted |
//! | `cmd-outline-bare` | command | none | the typed capability denial |
//! | `render-box` | renderer | none | `doc render`, and the budget-death degradation on a huge block |

use std::path::{Path, PathBuf};

use itala_kernel::manifest::PluginType;
use itala_plugin_host::index::{Catalog, CatalogPackage, pack_catalog};
use itala_plugin_host::pack_package;
use semver::Version;

/// The rehearsal index root key (seed → hex verifying key goes into the
/// vault's `[plugins] root_key`). Dev-only, never a real pin.
const ROOT_SEED: [u8; 32] = [0x5A; 32];

/// The rehearsal publisher signing key for every minted package.
const PUBLISHER_SEED: [u8; 32] = [0x3C; 32];

/// One minted package: component file, manifest facts.
struct Guest {
    component: &'static str,
    id: &'static str,
    plugin_type: PluginType,
    capabilities: &'static [&'static str],
}

/// The proving set: the four surfaces, the granted/denied command pair,
/// and the renderer that dies typed on oversized input.
const GUESTS: &[Guest] = &[
    Guest {
        component: "word_count.wasm",
        id: "word-count",
        plugin_type: PluginType::Tool,
        capabilities: &[],
    },
    Guest {
        component: "export_txt.wasm",
        id: "export-txt",
        plugin_type: PluginType::Exporter,
        capabilities: &[],
    },
    Guest {
        component: "cmd_outline.wasm",
        id: "cmd-outline",
        plugin_type: PluginType::Command,
        capabilities: &["vault.read"],
    },
    Guest {
        component: "cmd_outline.wasm",
        id: "cmd-outline-bare",
        plugin_type: PluginType::Command,
        capabilities: &[],
    },
    Guest {
        component: "render_box.wasm",
        id: "render-box",
        plugin_type: PluginType::Renderer,
        capabilities: &[],
    },
];

fn main() {
    let mut args = std::env::args_os().skip(1);
    let (Some(fixtures), Some(out)) = (args.next(), args.next()) else {
        eprintln!("usage: mint-index <fixtures-dir> <out-dir> [port]");
        eprintln!(
            "  fixtures-dir: crates/itala-wasmtime/tests/fixtures (run `just build-plugins`)"
        );
        eprintln!("  port: the port you will serve on (default 8765)");
        std::process::exit(2);
    };
    let (fixtures, out) = (PathBuf::from(fixtures), PathBuf::from(out));
    let port = args
        .next()
        .map_or_else(|| "8765".into(), |p| p.to_string_lossy().into_owned());
    if let Err(e) = mint(&fixtures, &out, &port) {
        eprintln!("mint-index: {e}");
        std::process::exit(1);
    }
}

/// Mints the index; errors are user-facing strings (an example, not a
/// library).
fn mint(fixtures: &Path, out: &Path, port: &str) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| format!("creating {}: {e}", out.display()))?;
    let publisher_hex = key_hex(&PUBLISHER_SEED);

    let mut rows = Vec::new();
    for guest in GUESTS {
        let component = std::fs::read(fixtures.join(guest.component))
            .map_err(|e| format!("{} (run `just build-plugins`): {e}", guest.component))?;
        let package = pack_package(&manifest_toml(guest), &component, Some(&PUBLISHER_SEED))
            .map_err(|e| format!("packing {}: {e}", guest.id))?;
        let file = format!("{}.italapkg", guest.id);
        std::fs::write(out.join(&file), &package).map_err(|e| format!("writing {file}: {e}"))?;
        rows.push(CatalogPackage {
            id: guest.id.to_string(),
            version: Version::new(0, 1, 0),
            plugin_type: guest.plugin_type,
            publisher: publisher_hex.clone(),
            url: format!("http://127.0.0.1:{port}/{file}"),
            blake3: blake3_hex(&package),
            size: package.len() as u64,
        });
    }
    let catalog = pack_catalog(
        &Catalog {
            version: 1,
            packages: rows,
        },
        &ROOT_SEED,
    );
    std::fs::write(out.join("catalog.json"), catalog)
        .map_err(|e| format!("writing catalog.json: {e}"))?;

    println!("minted {} packages into {}", GUESTS.len(), out.display());
    println!();
    println!("Serve, then point a vault at it:");
    println!("  python3 -m http.server -d {} {port}", out.display());
    println!();
    println!("  [plugins]");
    println!("  index = \"http://127.0.0.1:{port}/catalog.json\"");
    println!("  root_key = \"{}\"", key_hex(&ROOT_SEED));
    Ok(())
}

/// The guest's signed manifest.
fn manifest_toml(guest: &Guest) -> String {
    let caps = guest
        .capabilities
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "id = \"{}\"\nversion = \"0.1.0\"\napi_range = \">=0.1, <2.0\"\nplugin_type = \"{}\"\ncapabilities = [{}]\n",
        guest.id,
        type_str(guest.plugin_type),
        caps
    )
}

/// The `snake_case` serde form of a plugin type.
const fn type_str(t: PluginType) -> &'static str {
    match t {
        PluginType::Tool => "tool",
        PluginType::Exporter => "exporter",
        PluginType::Command => "command",
        PluginType::Renderer => "renderer",
        _ => "unsupported by the minting set",
    }
}

/// Hex encoding (the `write!` loop, not per-byte `format!`).
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Hex of the verifying key derived from `seed`.
fn key_hex(seed: &[u8; 32]) -> String {
    let key = ed25519_dalek::SigningKey::from_bytes(seed)
        .verifying_key()
        .to_bytes();
    hex(&key)
}

/// Hex BLAKE3.
fn blake3_hex(bytes: &[u8]) -> String {
    hex(blake3::hash(bytes).as_bytes())
}
