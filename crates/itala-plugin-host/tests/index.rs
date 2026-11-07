//! Catalog tests (ext-index IX-1): signature chain, version staleness,
//! and the resolver's version-selection rules. Pure — no network.

use ed25519_dalek::SigningKey;
use itala_kernel::manifest::PluginType;
use itala_plugin_host::index::{Catalog, CatalogPackage, IndexError, pack_catalog, verify_catalog};
use semver::Version;

/// A fixed ed25519 seed (tests never need real entropy) — the fixture
/// "index root key".
const fn seed(first: u8) -> [u8; 32] {
    [first; 32]
}

/// The root verifying key derived from a seed.
fn root_key(from: &[u8; 32]) -> ed25519_dalek::VerifyingKey {
    SigningKey::from_bytes(from).verifying_key()
}

fn pkg(id: &str, version: &str) -> CatalogPackage {
    CatalogPackage {
        id: id.to_string(),
        version: Version::parse(version).unwrap(),
        plugin_type: PluginType::Tool,
        publisher: "11".repeat(32),
        url: format!("https://index.example/{id}.italapkg"),
        blake3: "22".repeat(32),
        size: 1024,
    }
}

fn catalog(packages: &[CatalogPackage]) -> Catalog {
    Catalog {
        version: 1,
        packages: packages.to_vec(),
    }
}

fn signed(catalog: &Catalog, signer: &[u8; 32]) -> Vec<u8> {
    pack_catalog(catalog, signer)
}

#[test]
fn well_formed_signed_catalog_verifies() {
    let bytes = signed(&catalog(&[pkg("test.hello", "0.1.0")]), &seed(1));
    let verified = verify_catalog(&bytes, &root_key(&seed(1))).unwrap();
    assert_eq!(verified.packages().len(), 1);
    assert_eq!(verified.packages()[0].id, "test.hello");
    assert_eq!(
        verified.packages()[0].version,
        Version::parse("0.1.0").unwrap()
    );
}

#[test]
fn catalog_signed_by_wrong_root_key_is_untrusted() {
    let bytes = signed(&catalog(&[pkg("test.hello", "0.1.0")]), &seed(2));
    assert!(matches!(
        verify_catalog(&bytes, &root_key(&seed(1))),
        Err(IndexError::CatalogUntrusted(_))
    ));
}

#[test]
fn tampered_field_is_catalog_untrusted() {
    let bytes = signed(&catalog(&[pkg("test.hello", "0.1.0")]), &seed(1));
    // Re-encode the document with one payload field changed (keeping the
    // field's JSON type, so the document still parses), signature kept:
    // every tampered link must die at the signature check. Type-breaking
    // tampering is covered by the malformed test below.
    let string_tamper = serde_json::Value::String("tampered".into());
    for (path, replacement) in [
        ("/payload/version", serde_json::Value::from(999_u64)),
        ("/payload/packages/0/id", string_tamper.clone()),
        ("/payload/packages/0/publisher", string_tamper.clone()),
        ("/payload/packages/0/url", string_tamper.clone()),
        ("/payload/packages/0/blake3", string_tamper),
        (
            "/payload/packages/0/size",
            serde_json::Value::from(4242_u64),
        ),
    ] {
        let mut doc: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        *doc.pointer_mut(path).unwrap() = replacement;
        let tampered = serde_json::to_vec(&doc).unwrap();
        assert!(
            matches!(
                verify_catalog(&tampered, &root_key(&seed(1))),
                Err(IndexError::CatalogUntrusted(_))
            ),
            "tampering {path} must be CatalogUntrusted"
        );
    }
}

#[test]
fn ahead_version_catalog_is_stale() {
    // A genuinely root-signed catalog whose format version is ahead of
    // what this CLI reads: typed staleness, not untrustedness.
    let ahead = Catalog {
        version: 2,
        packages: vec![],
    };
    let bytes = signed(&ahead, &seed(1));
    assert!(matches!(
        verify_catalog(&bytes, &root_key(&seed(1))),
        Err(IndexError::CatalogStale(2))
    ));
}

#[test]
fn signatureless_or_garbage_catalog_is_malformed() {
    for bad in [
        b"{}".as_slice(),
        b"not json".as_slice(),
        br#"{"payload":{"version":1,"packages":[]}}"#.as_slice(),
    ] {
        assert!(
            matches!(
                verify_catalog(bad, &root_key(&seed(1))),
                Err(IndexError::Malformed(_))
            ),
            "unverifiable document {bad:?} must be Malformed"
        );
    }
}

#[test]
fn unknown_catalog_fields_are_rejected() {
    let mut doc: serde_json::Value =
        serde_json::from_slice(&signed(&catalog(&[pkg("test.hello", "0.1.0")]), &seed(1))).unwrap();
    doc["payload"]["future_field"] = serde_json::Value::Bool(true);
    let bytes = serde_json::to_vec(&doc).unwrap();
    assert!(matches!(
        verify_catalog(&bytes, &root_key(&seed(1))),
        Err(IndexError::Malformed(_))
    ));
}

#[test]
fn unknown_row_fields_are_rejected() {
    // The frozen-format promise covers rows too: an unknown field inside
    // a package row must be Malformed (typed forward compatibility), not
    // silently dropped at parse only to die later as a signature
    // mismatch (CatalogUntrusted names the wrong cause).
    let mut doc: serde_json::Value =
        serde_json::from_slice(&signed(&catalog(&[pkg("test.hello", "0.1.0")]), &seed(1))).unwrap();
    doc["payload"]["packages"][0]["future_field"] = serde_json::Value::Bool(true);
    let bytes = serde_json::to_vec(&doc).unwrap();
    assert!(
        matches!(
            verify_catalog(&bytes, &root_key(&seed(1))),
            Err(IndexError::Malformed(_))
        ),
        "unknown row fields must be Malformed, not a dropped-field signature mismatch"
    );
}

#[test]
fn exact_name_miss_is_package_missing() {
    let verified = verify_catalog(
        &signed(&catalog(&[pkg("test.hello", "0.1.0")]), &seed(1)),
        &root_key(&seed(1)),
    )
    .unwrap();
    match verified.resolve("nope.other") {
        Err(IndexError::PackageMissing(name)) => assert_eq!(name, "nope.other"),
        other => panic!("expected PackageMissing, got {other:?}"),
    }
}

#[test]
fn multiple_versions_resolve_to_highest_stable() {
    let packages = vec![
        pkg("test.hello", "0.1.0"),
        pkg("test.hello", "2.0.0-rc.1"), // prerelease: never selected
        pkg("test.hello", "1.0.0"),
    ];
    let verified =
        verify_catalog(&signed(&catalog(&packages), &seed(1)), &root_key(&seed(1))).unwrap();
    let resolved = verified.resolve("test.hello").unwrap();
    assert_eq!(resolved.version, Version::parse("1.0.0").unwrap());
}

#[test]
fn prerelease_only_id_resolves_to_package_missing() {
    let packages = vec![pkg("test.hello", "2.0.0-rc.1")];
    let verified =
        verify_catalog(&signed(&catalog(&packages), &seed(1)), &root_key(&seed(1))).unwrap();
    assert!(matches!(
        verified.resolve("test.hello"),
        Err(IndexError::PackageMissing(_))
    ));
}

#[test]
fn below_version_catalog_is_malformed() {
    // Version 0 is not a format this CLI ever spoke: the behind branch
    // is Malformed, distinct from the ahead branch's typed staleness.
    let behind = Catalog {
        version: 0,
        packages: vec![],
    };
    let bytes = signed(&behind, &seed(1));
    assert!(matches!(
        verify_catalog(&bytes, &root_key(&seed(1))),
        Err(IndexError::Malformed(_))
    ));
}

#[test]
fn well_formed_but_garbage_facts_are_malformed() {
    // Shape-valid values that violate the catalog's fact constraints
    // (publisher/blake3 must be 64 hex chars, size bounded) fail closed
    // even under a valid root signature.
    for mutate in [
        |p: &mut CatalogPackage| p.publisher = "zz".repeat(32), // non-hex
        |p: &mut CatalogPackage| p.publisher = "ab".repeat(31), // wrong length
        |p: &mut CatalogPackage| p.blake3 = "gg".repeat(32),    // non-hex
        |p: &mut CatalogPackage| p.size = u64::MAX,             // over the ceiling
    ] {
        let mut packages = vec![pkg("test.hello", "0.1.0")];
        mutate(&mut packages[0]);
        let bytes = signed(&catalog(&packages), &seed(1));
        assert!(
            matches!(
                verify_catalog(&bytes, &root_key(&seed(1))),
                Err(IndexError::Malformed(_))
            ),
            "garbage fact must be Malformed"
        );
    }
}
