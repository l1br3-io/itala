//! The `.italapkg` format: the signed local-distribution unit for plugins
//! (ADR-0005 §6 — identity + integrity, not a trust web).
//!
//! ## Format (v1 — frozen canonicalization, ask-first to change)
//!
//! A `.italapkg` is a zip (stored entries only) containing exactly:
//!
//! | entry | contents |
//! |---|---|
//! | `plugin.toml` | the plugin manifest |
//! | `component.wasm` | the WASM component |
//! | `payload.json` | the payload manifest (below) |
//! | `signature.bin` | 96 bytes: ed25519 public key ‖ signature *(optional)* |
//!
//! `payload.json` is `{"version":1,"files":{"<path>":{"blake3":"<64
//! hex>","size":<u64>}}}` with `files` sorted by path — [`payload_json`]
//! is the canonical encoder. The **signed message** is
//! `b"itala:plugin-bundle@1\n" ‖ BLAKE3(payload.json)`: the signature
//! pins the payload manifest, and the payload manifest pins every file's
//! hash and size, so the whole bundle is covered.
//!
//! ## Trust
//!
//! Verification yields [`PackageTrust::Verified`] with the publisher
//! fingerprint (hex BLAKE3 of the embedded ed25519 public key —
//! trust-on-first-use material for local installs) or
//! [`PackageTrust::Unsigned`] for a well-formed package without a
//! signature. A present-but-invalid signature is [`PackageError::Untrusted`];
//! content not matching the signed manifest is
//! [`PackageError::Integrity`]. Nothing executes here — validation is
//! static; execution is `ext-runtime`'s business.
//!
//! ## Bounds
//!
//! Entry names are a closed whitelist (no zip-slip surface), and reads are
//! bounded by the *signed* declared sizes — a bomb that streams past its
//! declaration dies as [`PackageError::Bomb`] before anything touches
//! disk. [`MAX_ENTRY_BYTES`] is the per-entry ceiling; it is a format
//! constant (ask-first), not config.

use std::io::{Read, Seek, Write};
use std::path::Path;

use ed25519_dalek::Signature;
use ed25519_dalek::Signer;
use ed25519_dalek::SigningKey;
use ed25519_dalek::Verifier;
use ed25519_dalek::VerifyingKey;
use itala_kernel::manifest::PluginManifest;
use serde::{Deserialize, Serialize};
use thiserror::Error as ThisError;

/// The bundle tag prefixing the signed message. Part of the frozen
/// canonicalization: changing it invalidates every existing signature.
const BUNDLE_TAG: &[u8] = b"itala:plugin-bundle@1\n";

/// Payload-manifest format version.
const PAYLOAD_VERSION: u64 = 1;

/// Per-entry size ceiling (64 MiB). A format constant, not config — ask
/// first before changing.
pub const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;

/// The manifest entry (also the on-disk name the loader scans for).
const MANIFEST_ENTRY: &str = "plugin.toml";
/// The component entry *inside* the package.
const COMPONENT_ENTRY: &str = "component.wasm";
/// The payload manifest entry.
const PAYLOAD_ENTRY: &str = "payload.json";
/// The detached signature entry: ed25519 public key ‖ signature.
const SIGNATURE_ENTRY: &str = "signature.bin";

/// Exactly the entry names a v1 package may contain — a closed set, so a
/// zip-slip path never reaches the filesystem and surprises fail closed.
const KNOWN_ENTRIES: [&str; 4] = [
    MANIFEST_ENTRY,
    COMPONENT_ENTRY,
    PAYLOAD_ENTRY,
    SIGNATURE_ENTRY,
];

/// Exactly the files the payload manifest may declare.
const PAYLOAD_FILES: [&str; 2] = [MANIFEST_ENTRY, COMPONENT_ENTRY];

/// Verification verdict — identity + integrity (ADR-0005 §6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageTrust {
    /// Signature valid for the declared publisher key; bundle intact.
    Verified {
        /// Hex BLAKE3 of the embedded ed25519 public key — the
        /// trust-on-first-use fingerprint local installs record.
        publisher_fingerprint: String,
    },
    /// No signature; installable only through `--allow-unsigned`.
    Unsigned,
}

/// Why opening a package failed. Every case is typed so the CLI (and
/// tests) can match on cause.
#[derive(Debug, ThisError)]
#[non_exhaustive]
pub enum PackageError {
    /// The container or its structure is wrong: bad zip, missing or
    /// unexpected entries, unparsable manifest or payload manifest.
    #[error("malformed package: {0}")]
    Malformed(String),
    /// Content does not match the (signed) payload manifest — tampering.
    #[error("integrity failure: {0}")]
    Integrity(String),
    /// A signature is present but does not verify.
    #[error("untrusted package: {0}")]
    Untrusted(String),
    /// An entry streams past its declared size (zip bomb).
    #[error("zip bomb: {0}")]
    Bomb(String),
    /// Filesystem failure while writing the payload out.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// A package that parsed and verified. [`PackageTrust::Unsigned`] is a
/// value here, not an error: refusing unsigned packages is the
/// installer's policy call (`--allow-unsigned`).
#[derive(Debug)]
pub struct OpenedPackage {
    /// The parsed plugin manifest.
    pub manifest: PluginManifest,
    /// The component bytes (validated against the signed hashes).
    pub component: Vec<u8>,
    /// The verification verdict.
    pub trust: PackageTrust,
}

impl OpenedPackage {
    /// Writes the payload to `dir` (created if missing): `plugin.toml`
    /// plus the component as `plugin.wasm` — the names the discovery
    /// loader scans for. Nothing executes; files are data.
    ///
    /// # Errors
    /// [`PackageError::Io`] on filesystem failure.
    pub fn write_payload_to(&self, dir: &Path) -> Result<(), PackageError> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(MANIFEST_ENTRY), manifest_toml(&self.manifest))?;
        std::fs::write(dir.join(crate::wasm::COMPONENT_FILE), &self.component)?;
        Ok(())
    }
}

/// Serializes the manifest back to TOML for on-disk install — the
/// struct's own serde impl, so installed manifests round-trip exactly.
fn manifest_toml(manifest: &PluginManifest) -> String {
    toml::to_string(manifest).expect("manifest serializes to toml")
}

/// One payload file's signed facts.
#[derive(Serialize, Deserialize)]
struct PayloadFile {
    blake3: String,
    size: u64,
}

/// The payload manifest: path → BLAKE3 + size, sorted (`BTreeMap`), strict.
#[derive(Serialize, Deserialize)]
struct PayloadManifest {
    version: u64,
    files: std::collections::BTreeMap<String, PayloadFile>,
}

/// Builds the canonical payload-manifest bytes for `files` (order
/// irrelevant; serialization is sorted by path). Public so future
/// tooling (and tests) produce byte-identical manifests.
///
/// # Panics
/// Never in practice: JSON serialization of plain maps/strings.
#[must_use]
pub fn payload_json(files: &[(&str, &[u8])]) -> Vec<u8> {
    let files = files
        .iter()
        .map(|(name, bytes)| {
            (
                (*name).to_string(),
                PayloadFile {
                    blake3: blake3_hex(bytes),
                    size: bytes.len() as u64,
                },
            )
        })
        .collect();
    let manifest = PayloadManifest {
        version: PAYLOAD_VERSION,
        files,
    };
    serde_json::to_vec(&manifest).expect("plain maps serialize")
}

/// Packs a complete `.italapkg` (stored entries). `signer` is an ed25519
/// seed; `None` produces an unsigned package.
///
/// # Errors
/// [`PackageError::Malformed`] if the manifest does not parse.
pub fn pack_package(
    manifest_toml: &str,
    component: &[u8],
    signer: Option<&[u8; 32]>,
) -> Result<Vec<u8>, PackageError> {
    PluginManifest::parse(manifest_toml)
        .map_err(|e| PackageError::Malformed(format!("plugin.toml: {e}")))?;
    let payload = payload_json(&[
        (MANIFEST_ENTRY, manifest_toml.as_bytes()),
        (COMPONENT_ENTRY, component),
    ]);
    let signature = signer.map(|seed| {
        let key = SigningKey::from_bytes(seed);
        let signature = key.sign(&signed_message(&payload));
        let mut block = Vec::with_capacity(96);
        block.extend_from_slice(&key.verifying_key().to_bytes());
        block.extend_from_slice(&signature.to_bytes());
        block
    });

    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        let mut entries: Vec<(&str, &[u8])> = vec![
            (MANIFEST_ENTRY, manifest_toml.as_bytes()),
            (COMPONENT_ENTRY, component),
            (PAYLOAD_ENTRY, &payload),
        ];
        if let Some(block) = &signature {
            entries.push((SIGNATURE_ENTRY, block));
        }
        for (name, bytes) in entries {
            writer
                .start_file(name, options)
                .map_err(|e| PackageError::Malformed(format!("zip write {name}: {e}")))?;
            writer
                .write_all(bytes)
                .map_err(|e| PackageError::Malformed(format!("zip write {name}: {e}")))?;
        }
        writer
            .finish()
            .map_err(|e| PackageError::Malformed(format!("zip finish: {e}")))?;
    }
    // `manifest` was validated by parsing; the original bytes ride along.
    Ok(cursor.into_inner())
}

/// The signed message: tag ‖ BLAKE3(payload.json).
fn signed_message(payload: &[u8]) -> Vec<u8> {
    let mut message = BUNDLE_TAG.to_vec();
    message.extend_from_slice(blake3::hash(payload).as_bytes());
    message
}

/// BLAKE3 of `bytes`, hex-encoded.
fn blake3_hex(bytes: &[u8]) -> String {
    hex(blake3::hash(bytes).as_bytes())
}

/// Lowercase hex encoding (fingerprint and digest rendering).
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Parses and verifies a `.italapkg`.
///
/// # Errors
/// [`PackageError::Malformed`] for structural problems;
/// [`PackageError::Integrity`] when content misses the signed hashes;
/// [`PackageError::Untrusted`] when a present signature fails;
/// [`PackageError::Bomb`] when an entry streams past its declared size.
///
/// # Panics
/// Never: the signature block's length is checked before its halves are
/// converted (the `expect`s are unreachable given that check).
pub fn open_package(bytes: &[u8]) -> Result<OpenedPackage, PackageError> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec()))
        .map_err(|e| PackageError::Malformed(format!("not a zip: {e}")))?;

    // Closed whitelist: reject anything unexpected before reading it.
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| PackageError::Malformed(format!("zip entry: {e}")))?;
        let name = entry
            .name()
            .map_err(|e| PackageError::Malformed(format!("undecodable entry name: {e}")))?;
        if !KNOWN_ENTRIES.contains(&name.as_ref()) {
            return Err(PackageError::Malformed(format!(
                "unexpected entry {name:?}"
            )));
        }
    }

    let payload_raw = read_entry(&mut archive, PAYLOAD_ENTRY, MAX_ENTRY_BYTES)?;
    let payload: PayloadManifest = serde_json::from_slice(&payload_raw)
        .map_err(|e| PackageError::Malformed(format!("payload.json: {e}")))?;
    if payload.version != PAYLOAD_VERSION {
        return Err(PackageError::Malformed(format!(
            "unsupported bundle version {}",
            payload.version
        )));
    }
    let declared: Vec<&str> = payload.files.keys().map(String::as_str).collect();
    let expected: Vec<&str> = PAYLOAD_FILES.to_vec();
    if declared.len() != expected.len() || expected.iter().any(|want| !declared.contains(want)) {
        return Err(PackageError::Malformed(format!(
            "payload must declare exactly {expected:?}, got {declared:?}"
        )));
    }

    // Signature first (present → must verify): a tampered payload.json is
    // a signature failure — the root cause — before its per-file hashes
    // are even consulted. Only then do we trust the declared sizes as
    // read bounds.
    let trust = if let Some(block) = read_optional(&mut archive, SIGNATURE_ENTRY)? {
        if block.len() != 96 {
            return Err(PackageError::Untrusted(
                "signature.bin must be 96 bytes (public key ‖ signature)".into(),
            ));
        }
        let (key, signature) = block.split_at(32);
        let key = VerifyingKey::from_bytes(key.try_into().expect("32-byte key"))
            .map_err(|e| PackageError::Untrusted(format!("bad public key: {e}")))?;
        let signature = Signature::from_bytes(signature.try_into().expect("64-byte signature"));
        key.verify(&signed_message(&payload_raw), &signature)
            .map_err(|e| PackageError::Untrusted(format!("signature check: {e}")))?;
        PackageTrust::Verified {
            publisher_fingerprint: blake3_hex(&key.to_bytes()),
        }
    } else {
        PackageTrust::Unsigned
    };

    // Read each payload file bounded by its (now signature-backed)
    // declaration and check it against the manifest.
    let mut contents: [Vec<u8>; 2] = [Vec::new(), Vec::new()];
    for (slot, name) in PAYLOAD_FILES.iter().enumerate() {
        let declared = &payload.files[*name];
        if declared.size > MAX_ENTRY_BYTES {
            return Err(PackageError::Bomb(format!(
                "{name} declares {} bytes, over the {} ceiling",
                declared.size, MAX_ENTRY_BYTES
            )));
        }
        let bytes = read_entry(&mut archive, name, declared.size)?;
        let actual = blake3_hex(&bytes);
        if actual != declared.blake3 {
            return Err(PackageError::Integrity(format!(
                "{name}: hash {actual} ≠ signed {}",
                declared.blake3
            )));
        }
        contents[slot] = bytes;
    }
    let [manifest_raw, component] = contents;

    let manifest = PluginManifest::parse(
        &String::from_utf8(manifest_raw)
            .map_err(|e| PackageError::Malformed(format!("plugin.toml not utf-8: {e}")))?,
    )
    .map_err(|e| PackageError::Malformed(format!("plugin.toml: {e}")))?;

    Ok(OpenedPackage {
        manifest,
        component,
        trust,
    })
}

/// Reads one entry fully, bounded by `limit` bytes: reading past the bound
/// is a typed bomb, a short read is malformed.
fn read_entry<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
    limit: u64,
) -> Result<Vec<u8>, PackageError> {
    let mut file = archive
        .by_name(name)
        .map_err(|e| PackageError::Malformed(format!("missing entry {name}: {e}")))?;
    let mut bytes = Vec::new();
    let took = file
        .by_ref()
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| PackageError::Malformed(format!("reading {name}: {e}")))?;
    if took as u64 > limit {
        return Err(PackageError::Bomb(format!(
            "{name} streams past its declared bound of {limit} bytes"
        )));
    }
    Ok(bytes)
}

/// Reads an optional entry (bounded by the format ceiling).
fn read_optional<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
) -> Result<Option<Vec<u8>>, PackageError> {
    if !archive
        .file_names()
        .any(|n| matches!(n.as_deref(), Ok(m) if m == name))
    {
        return Ok(None);
    }
    Ok(Some(read_entry(archive, name, MAX_ENTRY_BYTES)?))
}

const _: () = {
    const fn check<T: Send + Sync + Unpin>() {}
    const O: fn() = check::<OpenedPackage>;
    const T: fn() = check::<PackageTrust>;
    const E: fn() = check::<PackageError>;
    const _: [(); 0] = [(); {
        let _ = (O, T, E);
        0
    }];
};
