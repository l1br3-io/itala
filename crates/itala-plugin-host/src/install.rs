//! Durable install records and the local install/uninstall flow.
//!
//! `.itala/plugins/registry.json` is **durable application state**
//! (ARCHITECTURE §5.2): it records what was installed, from where, by
//! which publisher (TOFU fingerprint), and — crucially — the consented
//! grant set. The runtime loads grants from this record (see
//! [`crate::wasm`]), so editing a plugin's manifest after install changes
//! nothing about its authority.
//!
//! ## Trust policy (PK-2)
//!
//! - Signed package → install, recording the publisher fingerprint.
//! - Unsigned package → refused unless `--allow-unsigned`, recording no
//!   fingerprint.
//! - Reinstall of a recorded publisher → upsert.
//! - A different publisher for a recorded id — **including** a downgrade
//!   to unsigned — is a [`InstallError::FingerprintConflict`];
//!   `--allow-unsigned` is for first installs only.
//!
//! Nothing executes during install; validation is static.

use std::path::{Path, PathBuf};

use itala_kernel::PluginId;
use itala_kernel::capability::Capability;
use itala_kernel::manifest::PluginType;
use semver::Version;
use serde::{Deserialize, Serialize};
use thiserror::Error as ThisError;

use crate::package::{self, PackageError, PackageTrust};

/// The registry file, inside the plugins directory the loader scans.
const REGISTRY_FILE: &str = "registry.json";

/// Registry format version.
const REGISTRY_VERSION: u64 = 1;

/// One installed plugin's durable record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallRecord {
    /// The plugin's stable identifier.
    pub id: PluginId,
    /// The installed version.
    pub version: Version,
    /// The declared plugin type.
    pub plugin_type: PluginType,
    /// Where the package came from (e.g. `local:foo.italapkg`).
    pub source: String,
    /// Publisher fingerprint (hex BLAKE3 of the signing key), for
    /// verified packages only — TOFU identity.
    pub publisher_fingerprint: Option<String>,
    /// The consented grant set — the manifest's requested capabilities at
    /// install time. The runtime enforces exactly this.
    pub grants: Vec<Capability>,
    /// RFC 3339 install timestamp.
    pub installed_at: String,
}

/// Why an install or uninstall failed.
#[derive(Debug, ThisError)]
#[non_exhaustive]
pub enum InstallError {
    /// The package itself failed verification/parse.
    #[error(transparent)]
    Package(#[from] PackageError),
    /// The package is unsigned and the caller did not opt in; the CLI
    /// names the `--allow-unsigned` flag.
    #[error("refusing to install an unsigned package; re-run with --allow-unsigned to override")]
    UnsignedRefused,
    /// The manifest's `api_range` does not match the host API.
    #[error("plugin {id} requires api {api_range}, incompatible with this host")]
    Incompatible {
        /// The plugin that was refused.
        id: PluginId,
        /// Its declared range.
        api_range: String,
    },
    /// A recorded publisher does not match the package's publisher.
    #[error("plugin {id} is recorded with publisher {recorded}; this package presents {presented}")]
    FingerprintConflict {
        /// The contested plugin id.
        id: PluginId,
        /// The fingerprint recorded at first install.
        recorded: String,
        /// What this package presents (`none` when unsigned).
        presented: String,
    },
    /// Uninstall of an id that was never installed.
    #[error("plugin {0} is not installed")]
    NotInstalled(PluginId),
    /// The registry file is unreadable or corrupt.
    #[error("install registry error: {0}")]
    Registry(String),
    /// Filesystem failure.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Installer switches.
#[derive(Debug, Clone, Copy, Default)]
pub struct InstallOptions {
    /// Allow an unsigned package (first installs only — a recorded
    /// publisher still cannot be silently replaced).
    pub allow_unsigned: bool,
}

/// The durable install registry: records sorted by id, persisted as one
/// JSON document at `<plugins_dir>/registry.json`.
#[derive(Debug)]
pub struct InstallRegistry {
    path: PathBuf,
    records: Vec<InstallRecord>,
}

impl InstallRegistry {
    /// Loads the registry from `plugins_dir`, tolerating a missing file
    /// (nothing installed yet).
    ///
    /// # Errors
    /// [`InstallError::Registry`] for a corrupt document,
    /// [`InstallError::Io`] for unreadable files.
    pub fn load(plugins_dir: &Path) -> Result<Self, InstallError> {
        let path = plugins_dir.join(REGISTRY_FILE);
        if !path.is_file() {
            return Ok(Self {
                path,
                records: Vec::new(),
            });
        }
        let raw = std::fs::read(&path)?;
        let file: RegistryFile = serde_json::from_slice(&raw)
            .map_err(|e| InstallError::Registry(format!("{}: {e}", path.display())))?;
        if file.version != REGISTRY_VERSION {
            return Err(InstallError::Registry(format!(
                "{}: unsupported version {}",
                path.display(),
                file.version
            )));
        }
        let mut records = file.records;
        records.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
        Ok(Self { path, records })
    }

    /// An empty registry over `plugins_dir` — the fallback when the real
    /// file is unreadable, so lookups answer "no record" instead of
    /// aborting the discovery sweep.
    #[must_use]
    pub fn load_missing(plugins_dir: &Path) -> Self {
        Self {
            path: plugins_dir.join(REGISTRY_FILE),
            records: Vec::new(),
        }
    }

    /// All records, sorted by id.
    #[must_use]
    pub fn records(&self) -> &[InstallRecord] {
        &self.records
    }

    /// The record for `id`, if installed.
    #[must_use]
    pub fn get(&self, id: &PluginId) -> Option<&InstallRecord> {
        self.records.iter().find(|r| &r.id == id)
    }

    /// Inserts or replaces the record for the id and persists.
    ///
    /// # Errors
    /// [`InstallError::Io`] on write failure.
    pub fn upsert_and_save(&mut self, record: InstallRecord) -> Result<(), InstallError> {
        self.records.retain(|r| r.id != record.id);
        let idx = self
            .records
            .partition_point(|r| r.id.as_str() < record.id.as_str());
        self.records.insert(idx, record);
        self.save()
    }

    /// Removes the record for `id` and persists; `false` when absent.
    ///
    /// # Errors
    /// [`InstallError::Io`] on write failure.
    pub fn remove_and_save(&mut self, id: &PluginId) -> Result<bool, InstallError> {
        let before = self.records.len();
        self.records.retain(|r| &r.id != id);
        let removed = self.records.len() != before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    fn save(&self) -> Result<(), InstallError> {
        let file = RegistryFile {
            version: REGISTRY_VERSION,
            records: self.records.clone(),
        };
        let raw = serde_json::to_vec_pretty(&file)
            .map_err(|e| InstallError::Registry(format!("serialize: {e}")))?;
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&self.path, raw)?;
        Ok(())
    }
}

/// The JSON document shape.
#[derive(Serialize, Deserialize)]
struct RegistryFile {
    version: u64,
    records: Vec<InstallRecord>,
}

/// Installs a package: verify → policy gates → extract → record.
///
/// # Errors
/// [`InstallError::Package`] for verification failures;
/// [`InstallError::UnsignedRefused`] / [`InstallError::Incompatible`] /
/// [`InstallError::FingerprintConflict`] per the module's trust policy;
/// [`InstallError::Io`] on filesystem failure.
pub fn install_package(
    bytes: &[u8],
    source: &str,
    plugins_dir: &Path,
    options: InstallOptions,
) -> Result<InstallRecord, InstallError> {
    let opened = package::open_package(bytes)?;
    let manifest = &opened.manifest;
    let id = manifest.id.clone();

    if !manifest.is_compatible() {
        return Err(InstallError::Incompatible {
            id,
            api_range: manifest.api_range.to_string(),
        });
    }

    let presented_fingerprint = match &opened.trust {
        PackageTrust::Verified {
            publisher_fingerprint,
        } => Some(publisher_fingerprint.clone()),
        PackageTrust::Unsigned => {
            if !options.allow_unsigned {
                return Err(InstallError::UnsignedRefused);
            }
            None
        }
    };

    // TOFU: a recorded publisher cannot be replaced — by another key or by
    // an unsigned package.
    let mut registry = InstallRegistry::load(plugins_dir)?;
    if let Some(recorded) = registry.get(&id)
        && let Some(recorded_fingerprint) = &recorded.publisher_fingerprint
        && presented_fingerprint.as_ref() != Some(recorded_fingerprint)
    {
        return Err(InstallError::FingerprintConflict {
            id: id.clone(),
            recorded: recorded_fingerprint.clone(),
            presented: presented_fingerprint
                .as_deref()
                .unwrap_or("none")
                .to_string(),
        });
    }

    opened.write_payload_to(&plugins_dir.join(id.as_str()))?;

    let record = InstallRecord {
        id,
        version: manifest.version.clone(),
        plugin_type: manifest.plugin_type,
        source: source.to_string(),
        publisher_fingerprint: presented_fingerprint,
        grants: manifest.capabilities.clone(),
        installed_at: time::OffsetDateTime::now_utc()
            .format(&time::format_description::well_known::Rfc3339)
            .map_err(|e| InstallError::Registry(format!("timestamp: {e}")))?,
    };
    registry.upsert_and_save(record.clone())?;
    Ok(record)
}

/// Uninstalls `id`: removes its directory, then its record.
///
/// # Errors
/// [`InstallError::NotInstalled`] when no record exists;
/// [`InstallError::Io`] on filesystem failure.
pub fn uninstall(id: &PluginId, plugins_dir: &Path) -> Result<(), InstallError> {
    let mut registry = InstallRegistry::load(plugins_dir)?;
    if registry.get(id).is_none() {
        return Err(InstallError::NotInstalled(id.clone()));
    }
    // Directory first: a crash mid-way leaves a stale record (reinstall
    // upserts) rather than an installed plugin with no consent record.
    match std::fs::remove_dir_all(plugins_dir.join(id.as_str())) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    registry.remove_and_save(id)?;
    Ok(())
}

/// All installed records, sorted by id.
///
/// # Errors
/// Per [`InstallRegistry::load`].
pub fn installed(plugins_dir: &Path) -> Result<Vec<InstallRecord>, InstallError> {
    Ok(InstallRegistry::load(plugins_dir)?.records().to_vec())
}

const _: () = {
    const fn check<T: Send + Sync + Unpin>() {}
    const R: fn() = check::<InstallRecord>;
    const G: fn() = check::<InstallRegistry>;
    const E: fn() = check::<InstallError>;
    const _: [(); 0] = [(); {
        let _ = (R, G, E);
        0
    }];
};
