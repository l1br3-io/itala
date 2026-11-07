//! The curated index (ext-index, ADR-0005 §6): a **signed catalog**
//! mapping plugin names to downloadable `.italapkg`s, plus resolution.
//!
//! ## Verification chain (strict and ordered)
//!
//! ```text
//! root key → catalog signature → publisher keys → package signature → hash
//! ```
//!
//! The embedded itala root key (CLI side) pins the catalog; the
//! `publisher` keys inside the catalog pin the packages. Each link fails
//! typed — [`IndexError::CatalogUntrusted`] for a broken root link,
//! [`IndexError::PublisherMismatch`] for a broken catalog→package link —
//! and nothing is installed unless every link passes. Fetch-side links
//! ([`IndexError::Fetch`], [`IndexError::HashMismatch`]) land with the
//! resolver's network half; this module's pure core is here.
//!
//! ## Catalog format (v1 — frozen canonicalization, ask-first to change)
//!
//! The wire document is `{"payload": <catalog>, "signature": "<hex>"}`
//! where the payload is the [`Catalog`] below. The **signed message** is
//! `b"itala:index-catalog@1\n" ‖ BLAKE3(canonical_payload_json)`: the
//! payload is re-encoded through serde's deterministic struct order at
//! verify time, so a tampered field anywhere changes the re-encoded
//! bytes and kills the signature — no canonicalization wiggle room.
//! Unknown fields are rejected ([`IndexError::Malformed`]), so a future
//! format must bump `version`, which old CLIs report as
//! [`IndexError::CatalogStale`] rather than misread.
//!
//! ## Root key + URL plumbing (IX-1 decision, 2026-11-07)
//!
//! The library is parameterized: callers hand [`verify_catalog`] the
//! root verifying key. The CLI resolves that key as:
//!
//! 1. the built-in default itala root key (a dev placeholder until a
//!    real index ships — rotated at release), overridable by
//! 2. `[plugins] root_key` (hex) in the vault's `.itala/config.toml`,
//!    which also carries `[plugins] index` — the catalog URL override.
//!
//! The overrides exist for the M5 dogfooding scenario (a locally-hosted
//! signed index); an index override without a `root_key` keeps the
//! itala root key, which is the mirror case (same catalog, elsewhere).

use ed25519_dalek::Signature;
use ed25519_dalek::Signer;
use ed25519_dalek::SigningKey;
use ed25519_dalek::Verifier;
use ed25519_dalek::VerifyingKey;
use itala_kernel::manifest::PluginType;
use semver::Version;
use serde::{Deserialize, Serialize};
use thiserror::Error as ThisError;

/// The tag prefixing the signed catalog message. Part of the frozen
/// canonicalization: changing it invalidates every existing index.
const CATALOG_TAG: &[u8] = b"itala:index-catalog@1\n";

/// The catalog format version this CLI reads.
pub const CATALOG_VERSION: u64 = 1;

/// Catalog download ceiling (1 MiB). A format constant, not config —
/// ask-first to change. The wire document is metadata; anything past
/// this is a hostile fetch, not a catalog.
pub const MAX_CATALOG_BYTES: u64 = 1024 * 1024;

/// Package download ceiling (256 MiB) — the outer bound for one
/// `.italapkg`; the signed per-entry ceiling inside the package
/// (`package::MAX_ENTRY_BYTES`) stays the real bomb guard.
pub const MAX_PACKAGE_BYTES: u64 = 256 * 1024 * 1024;

/// One catalog row: everything needed to fetch and pin one package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogPackage {
    /// The plugin id — the name `plugin install` resolves against.
    pub id: String,
    /// The release version this row describes.
    pub version: Version,
    /// The declared plugin type (matches the manifest's `plugin_type`).
    pub plugin_type: PluginType,
    /// The publisher's hex ed25519 verifying key — the key that must
    /// have signed the package (pins the catalog→package link).
    pub publisher: String,
    /// Where the `.italapkg` lives (HTTPS).
    pub url: String,
    /// Hex BLAKE3 of the `.italapkg` bytes.
    pub blake3: String,
    /// The package's exact byte size (a pre-hash download bound).
    pub size: u64,
}

/// The signed catalog content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    /// The format version; ahead-of-CLI values are
    /// [`IndexError::CatalogStale`].
    pub version: u64,
    /// The package rows (any order; resolution is by id).
    pub packages: Vec<CatalogPackage>,
}

/// The wire document: catalog plus its root-key signature.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogDocument {
    payload: CatalogPayload,
    /// Hex ed25519 signature over the canonical payload.
    signature: String,
}

/// The payload as it sits inside the document — strict: unknown fields
/// are [`IndexError::Malformed`] so forward compatibility flows through
/// `version`, not through ignored extras.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogPayload {
    version: u64,
    packages: Vec<CatalogPackage>,
}

impl Catalog {
    /// Encodes as the document payload (canonical serde form).
    fn payload_bytes(&self) -> Vec<u8> {
        let payload = CatalogPayload {
            version: self.version,
            packages: self.packages.clone(),
        };
        serde_json::to_vec(&payload).expect("plain data serializes")
    }
}

/// A catalog that passed the root-key verification. Constructible only
/// through [`verify_catalog`] — trust is proven before the type exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedCatalog {
    payload: Catalog,
}

impl VerifiedCatalog {
    /// All package rows, in catalog order.
    #[must_use]
    pub fn packages(&self) -> &[CatalogPackage] {
        &self.payload.packages
    }

    /// Resolves `name` to its row: exact id match, highest **stable**
    /// version (prereleases never selected — they are not releases).
    ///
    /// # Errors
    /// [`IndexError::PackageMissing`] when no stable row carries the id.
    pub fn resolve(&self, name: &str) -> Result<&CatalogPackage, IndexError> {
        self.payload
            .packages
            .iter()
            .filter(|p| p.id == name && p.version.pre.is_empty())
            .max_by(|a, b| a.version.cmp(&b.version))
            .ok_or_else(|| IndexError::PackageMissing(name.to_string()))
    }
}

/// Why index resolution or verification failed. Every case is typed so
/// the CLI (and tests) can match on cause.
#[derive(Debug, Clone, PartialEq, Eq, ThisError)]
#[non_exhaustive]
pub enum IndexError {
    /// The catalog document does not parse or violates the v1 fact
    /// constraints (unknown fields, non-hex digests, oversized rows).
    #[error("malformed catalog: {0}")]
    Malformed(String),
    /// The catalog's signature does not verify under the root key.
    #[error("untrusted catalog: {0}")]
    CatalogUntrusted(String),
    /// The catalog's format version is ahead of what this CLI reads.
    #[error("catalog format version {0} is ahead of this itala; upgrade to read it")]
    CatalogStale(u64),
    /// No stable row for the requested name.
    #[error("no stable release of {0} in the index")]
    PackageMissing(String),
    /// The catalog pins one publisher; the package presents another.
    #[error("catalog pins publisher {expected}, package presents {actual}")]
    PublisherMismatch {
        /// The hex key the (root-signed) catalog declared.
        expected: String,
        /// The fingerprint the fetched package actually presented.
        actual: String,
    },
    /// The downloaded bytes do not match the catalog's pinned hash.
    #[error("package hash mismatch: expected {expected}, got {actual}")]
    HashMismatch {
        /// The catalog's pinned BLAKE3.
        expected: String,
        /// What the downloaded bytes hash to.
        actual: String,
    },
    /// The fetch itself failed: offline, DNS, TLS, refused, timeout.
    #[error("fetch failed: {0}")]
    Fetch(String),
}

/// Signs a catalog with an ed25519 root seed and returns the wire
/// document. The signing tool for tests and future index publishing;
/// the inverse of [`verify_catalog`].
///
/// # Panics
/// Never in practice: JSON serialization of plain data.
#[must_use]
pub fn pack_catalog(catalog: &Catalog, signer: &[u8; 32]) -> Vec<u8> {
    let key = SigningKey::from_bytes(signer);
    let payload = catalog.payload_bytes();
    let mut message = CATALOG_TAG.to_vec();
    message.extend_from_slice(blake3::hash(&payload).as_bytes());
    let signature = key.sign(&message);
    let document = CatalogDocument {
        payload: CatalogPayload {
            version: catalog.version,
            packages: catalog.packages.clone(),
        },
        signature: hex(&signature.to_bytes()),
    };
    serde_json::to_vec(&document).expect("plain data serializes")
}

/// Parses and root-verifies a catalog document.
///
/// The chain is ordered: parse (strict) → signature → format version →
/// fact constraints. A tampered *anything* dies at the signature before
/// its content is trusted; a genuinely signed but newer format dies as
/// [`IndexError::CatalogStale`].
///
/// # Errors
/// [`IndexError::Malformed`] for structural problems;
/// [`IndexError::CatalogUntrusted`] when the signature fails;
/// [`IndexError::CatalogStale`] for ahead-of-CLI format versions.
pub fn verify_catalog(bytes: &[u8], root: &VerifyingKey) -> Result<VerifiedCatalog, IndexError> {
    let document: CatalogDocument = serde_json::from_slice(bytes)
        .map_err(|e| IndexError::Malformed(format!("not a catalog document: {e}")))?;

    // Signature over the re-encoded payload: byte-for-byte what
    // `pack_catalog` signed, recomputed from parsed content.
    let payload = CatalogPayload {
        version: document.payload.version,
        packages: document.payload.packages,
    };
    let canonical =
        serde_json::to_vec(&payload).map_err(|e| IndexError::Malformed(format!("encode: {e}")))?;
    let mut message = CATALOG_TAG.to_vec();
    message.extend_from_slice(blake3::hash(&canonical).as_bytes());
    let signature = parse_signature(&document.signature)?;
    root.verify(&message, &signature)
        .map_err(|e| IndexError::CatalogUntrusted(format!("signature check: {e}")))?;

    // Only now is the version field trusted content.
    if payload.version > CATALOG_VERSION {
        return Err(IndexError::CatalogStale(payload.version));
    }
    if payload.version < CATALOG_VERSION {
        return Err(IndexError::Malformed(format!(
            "unknown catalog version {}",
            payload.version
        )));
    }
    validate_facts(&payload.packages)?;

    Ok(VerifiedCatalog {
        payload: Catalog {
            version: payload.version,
            packages: payload.packages,
        },
    })
}

/// Decodes the hex signature field.
fn parse_signature(hex_sig: &str) -> Result<Signature, IndexError> {
    if hex_sig.len() != 128 || !hex_sig.bytes().all(is_hex) {
        return Err(IndexError::Malformed(
            "signature must be 128 hex characters".into(),
        ));
    }
    let mut bytes = [0u8; 64];
    for (i, slot) in bytes.iter_mut().enumerate() {
        *slot = hex_val(hex_sig.as_bytes()[i * 2]) << 4 | hex_val(hex_sig.as_bytes()[i * 2 + 1]);
    }
    Ok(Signature::from_bytes(&bytes))
}

/// Signed-content fact constraints: publisher and blake3 are 64-char
/// hex (32 bytes each), url is non-empty, size is within the ceiling.
fn validate_facts(packages: &[CatalogPackage]) -> Result<(), IndexError> {
    for p in packages {
        if p.publisher.len() != 64 || !p.publisher.bytes().all(is_hex) {
            return Err(IndexError::Malformed(format!(
                "{}: publisher must be 64 hex characters",
                p.id
            )));
        }
        if p.blake3.len() != 64 || !p.blake3.bytes().all(is_hex) {
            return Err(IndexError::Malformed(format!(
                "{}: blake3 must be 64 hex characters",
                p.id
            )));
        }
        if p.url.is_empty() {
            return Err(IndexError::Malformed(format!("{}: empty url", p.id)));
        }
        if p.size == 0 || p.size > MAX_PACKAGE_BYTES {
            return Err(IndexError::Malformed(format!(
                "{}: size {0} outside 1..={MAX_PACKAGE_BYTES}",
                p.id
            )));
        }
    }
    Ok(())
}

/// Lowercase-hex digit predicate.
const fn is_hex(b: u8) -> bool {
    matches!(b, b'0'..=b'9' | b'a'..=b'f')
}

/// Hex digit value; callers guarantee `is_hex`.
const fn hex_val(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        _ => b - b'a' + 10,
    }
}

/// Lowercase hex encoding (signature rendering).
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

const _: () = {
    const fn check<T: Send + Sync + Unpin>() {}
    const C: fn() = check::<Catalog>;
    const P: fn() = check::<CatalogPackage>;
    const V: fn() = check::<VerifiedCatalog>;
    const E: fn() = check::<IndexError>;
    const _: [(); 0] = [(); {
        let _ = (C, P, V, E);
        0
    }];
};
