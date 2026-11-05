//! `.italapkg` format tests: round-trip, the tamper matrix, the zip-bomb
//! guard, and loader discoverability after extraction.

use std::io::{Read, Write};

use itala_plugin_host::package::{
    PackageError, PackageTrust, open_package, pack_package, payload_json,
};

const MANIFEST: &str = concat!(
    "id = \"test.hello\"\n",
    "version = \"0.1.0\"\n",
    "api_range = \">=0.1, <2.0\"\n",
    "plugin_type = \"tool\"\n",
    "capabilities = [\"vault.read\"]\n",
);
const COMPONENT: &[u8] = b"fake component bytes for the round trip";

/// A fixed ed25519 seed (tests never need real entropy).
const fn seed(first: u8) -> [u8; 32] {
    [first; 32]
}

/// Builds an arbitrary zip with stored entries — the adversarial-package
/// constructor (the good path goes through `pack_package`).
fn build_package(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, bytes) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
    }
    cursor.into_inner()
}

/// The payload manifest a *consistent* package for these files would carry.
fn consistent_payload(manifest: &[u8], component: &[u8]) -> Vec<u8> {
    payload_json(&[("plugin.toml", manifest), ("component.wasm", component)])
}

/// Pulls one entry out of a built package (mixing valid signature blocks
/// into tampered packages).
fn entry_of(package: &[u8], name: &str) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(package.to_vec())).unwrap();
    let mut file = archive.by_name(name).unwrap();
    let mut out = Vec::new();
    file.read_to_end(&mut out).unwrap();
    out
}

fn signed_package(manifest: &str, component: &[u8], signer: &[u8; 32]) -> Vec<u8> {
    pack_package(manifest, component, Some(signer)).unwrap()
}

#[test]
fn signed_package_round_trips_to_verified() {
    let bytes = signed_package(MANIFEST, COMPONENT, &seed(1));
    let opened = open_package(&bytes).unwrap();
    assert_eq!(opened.manifest.id.as_str(), "test.hello");
    assert_eq!(opened.component, COMPONENT);
    let PackageTrust::Verified {
        publisher_fingerprint,
    } = &opened.trust
    else {
        panic!("signed package must verify: {:?}", opened.trust);
    };
    assert_eq!(publisher_fingerprint.len(), 64, "blake3 hex fingerprint");
}

#[test]
fn fingerprints_are_stable_per_publisher_and_distinct_across_publishers() {
    let fingerprint_of = |seed_bytes: &[u8; 32]| match open_package(&signed_package(
        MANIFEST, COMPONENT, seed_bytes,
    ))
    .unwrap()
    .trust
    {
        PackageTrust::Verified {
            publisher_fingerprint,
        } => publisher_fingerprint,
        other @ PackageTrust::Unsigned => panic!("{other:?}"),
    };
    let a1 = fingerprint_of(&seed(1));
    let a2 = fingerprint_of(&seed(1));
    let b = fingerprint_of(&seed(2));
    assert_eq!(a1, a2, "same key ⇒ same fingerprint");
    assert_ne!(a1, b, "different keys ⇒ different fingerprints");
}

#[test]
fn unsigned_package_reports_unsigned_trust() {
    let bytes = pack_package(MANIFEST, COMPONENT, None).unwrap();
    let opened = open_package(&bytes).unwrap();
    assert_eq!(opened.trust, PackageTrust::Unsigned);
    // The content is still readable — refusal is the installer's decision.
    assert_eq!(opened.component, COMPONENT);
}

#[test]
fn modified_component_is_typed_integrity_error() {
    let payload = consistent_payload(MANIFEST.as_bytes(), COMPONENT);
    let mut flipped = COMPONENT.to_vec();
    flipped[0] ^= 0xFF;
    let bytes = build_package(&[
        ("plugin.toml", MANIFEST.as_bytes()),
        ("component.wasm", &flipped),
        ("payload.json", &payload),
    ]);
    assert!(matches!(
        open_package(&bytes),
        Err(PackageError::Integrity(_))
    ));
}

#[test]
fn modified_manifest_is_typed_integrity_error() {
    let payload = consistent_payload(MANIFEST.as_bytes(), COMPONENT);
    let tampered = MANIFEST.replace("0.1.0", "9.9.9");
    let bytes = build_package(&[
        ("plugin.toml", tampered.as_bytes()),
        ("component.wasm", COMPONENT),
        ("payload.json", &payload),
    ]);
    assert!(matches!(
        open_package(&bytes),
        Err(PackageError::Integrity(_))
    ));
}

#[test]
fn tampered_payload_manifest_is_typed_untrusted() {
    // payload.json is part of the signed message: editing it without
    // re-signing (even keeping it internally consistent) fails the
    // signature, not the hashes.
    let signed = signed_package(MANIFEST, COMPONENT, &seed(1));
    let mut payload = entry_of(&signed, "payload.json");
    // Trailing whitespace keeps the JSON well-formed and parseable — only
    // the signed bytes change.
    payload.push(b' ');
    let signature = entry_of(&signed, "signature.bin");
    let bytes = build_package(&[
        ("plugin.toml", MANIFEST.as_bytes()),
        ("component.wasm", COMPONENT),
        ("payload.json", &payload),
        ("signature.bin", &signature),
    ]);
    assert!(matches!(
        open_package(&bytes),
        Err(PackageError::Untrusted(_))
    ));
}

#[test]
fn signature_over_different_content_is_typed_untrusted() {
    // A perfectly valid signature block — from a different package.
    let other = signed_package(
        "id = \"other\"\nversion = \"1.0.0\"\napi_range = \">=0.1, <2.0\"\nplugin_type = \"tool\"\ncapabilities = []\n",
        b"different bytes",
        &seed(9),
    );
    let signature = entry_of(&other, "signature.bin");
    let payload = consistent_payload(MANIFEST.as_bytes(), COMPONENT);
    let bytes = build_package(&[
        ("plugin.toml", MANIFEST.as_bytes()),
        ("component.wasm", COMPONENT),
        ("payload.json", &payload),
        ("signature.bin", &signature),
    ]);
    assert!(matches!(
        open_package(&bytes),
        Err(PackageError::Untrusted(_))
    ));
}

#[test]
fn malformed_structures_are_typed_malformed() {
    let payload = consistent_payload(MANIFEST.as_bytes(), COMPONENT);

    // missing payload entry
    let missing = build_package(&[
        ("plugin.toml", MANIFEST.as_bytes()),
        ("payload.json", &payload),
    ]);
    assert!(matches!(
        open_package(&missing),
        Err(PackageError::Malformed(_))
    ));

    // unexpected extra entry
    let extra = build_package(&[
        ("plugin.toml", MANIFEST.as_bytes()),
        ("component.wasm", COMPONENT),
        ("payload.json", &payload),
        ("evil.sh", b"#!/bin/sh\n"),
    ]);
    assert!(matches!(
        open_package(&extra),
        Err(PackageError::Malformed(_))
    ));

    // traversal-shaped entry name
    let traversal = build_package(&[
        ("plugin.toml", MANIFEST.as_bytes()),
        ("component.wasm", COMPONENT),
        ("payload.json", &payload),
        ("../escape", b"x"),
    ]);
    assert!(matches!(
        open_package(&traversal),
        Err(PackageError::Malformed(_))
    ));

    // not a zip at all
    assert!(matches!(
        open_package(b"not a zip"),
        Err(PackageError::Malformed(_))
    ));
}

#[test]
fn zip_bomb_is_typed_and_extracts_nothing() {
    // payload.json (the source of truth for sizes) declares 3 bytes; the
    // entry carries megabytes. Reading is bounded by the declaration and
    // must abort typed, before any file lands on disk.
    let mut tiny = COMPONENT.to_vec();
    tiny.truncate(3);
    let payload = consistent_payload(MANIFEST.as_bytes(), &tiny);
    let bomb = vec![0x41u8; 5 * 1024 * 1024];
    let bytes = build_package(&[
        ("plugin.toml", MANIFEST.as_bytes()),
        ("component.wasm", &bomb),
        ("payload.json", &payload),
    ]);
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("plugins").join("hello");
    match open_package(&bytes) {
        Err(PackageError::Bomb(_)) => {}
        other => panic!("expected Bomb, got {other:?}"),
    }
    assert!(
        !target.exists(),
        "nothing may be extracted from a rejected package"
    );
}

#[test]
fn write_payload_places_the_plugin_where_the_loader_scans() {
    let bytes = signed_package(MANIFEST, COMPONENT, &seed(1));
    let opened = open_package(&bytes).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.hello");
    opened.write_payload_to(&dir).unwrap();

    // component.wasm is renamed to the on-disk convention (`plugin.wasm`,
    // the loader's expectation) and the loader scan finds the manifest.
    assert!(dir.join("plugin.wasm").is_file());
    let discovered = itala_plugin_host::loader::discover(tmp.path()).unwrap();
    assert_eq!(discovered.len(), 1);
    assert_eq!(discovered[0].manifest.id.as_str(), "test.hello");
    assert!(discovered[0].dir.join("plugin.wasm").is_file());
}
