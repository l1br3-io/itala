//! Install/uninstall/registry tests: the durable record is the grant
//! source of truth, reinstall upserts, TOFU refuses publisher changes.

use itala_kernel::PluginId;
use itala_kernel::capability::Capability;
use itala_plugin_host::install::{
    InstallError, InstallOptions, install_package, installed, uninstall,
};
use itala_plugin_host::package::{PackageTrust, open_package, pack_package};

const MANIFEST_V1: &str = concat!(
    "id = \"test.hello\"\n",
    "version = \"0.1.0\"\n",
    "api_range = \">=0.1, <2.0\"\n",
    "plugin_type = \"tool\"\n",
    "capabilities = [\"vault.read\"]\n",
);
const MANIFEST_V2: &str = concat!(
    "id = \"test.hello\"\n",
    "version = \"0.2.0\"\n",
    "api_range = \">=0.1, <2.0\"\n",
    "plugin_type = \"tool\"\n",
    "capabilities = [\"vault.read\"]\n",
);

const fn seed(first: u8) -> [u8; 32] {
    [first; 32]
}

fn signed(manifest: &str, key: &[u8; 32]) -> Vec<u8> {
    pack_package(manifest, b"component", Some(key)).unwrap()
}

fn install_dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn install_records_grants_and_fingerprint_and_is_loader_discoverable() {
    let dir = install_dir();
    let plugins = dir.path().join("plugins");
    let bytes = signed(MANIFEST_V1, &seed(1));

    let record = install_package(
        &bytes,
        "local:test.italapkg",
        &plugins,
        InstallOptions::default(),
    )
    .unwrap();

    assert_eq!(record.id.as_str(), "test.hello");
    assert_eq!(record.version.to_string(), "0.1.0");
    assert_eq!(record.source, "local:test.italapkg");
    assert_eq!(
        record.grants,
        vec![Capability::vault_read()],
        "grants are exactly what the manifest requested (what was consented to)"
    );
    let fingerprint = record.publisher_fingerprint.expect("verified install");
    assert_eq!(fingerprint.len(), 64);

    // The plugin landed where the loader scans, and the record persists.
    assert!(plugins.join("test.hello").join("plugin.toml").is_file());
    assert!(plugins.join("test.hello").join("plugin.wasm").is_file());
    let records = installed(&plugins).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].id.as_str(), "test.hello");
}

#[test]
fn reinstall_upserts_to_a_single_updated_record() {
    let dir = install_dir();
    let plugins = dir.path().join("plugins");
    install_package(
        &signed(MANIFEST_V1, &seed(1)),
        "local:a.italapkg",
        &plugins,
        InstallOptions::default(),
    )
    .unwrap();
    install_package(
        &signed(MANIFEST_V2, &seed(1)),
        "local:b.italapkg",
        &plugins,
        InstallOptions::default(),
    )
    .unwrap();

    let records = installed(&plugins).unwrap();
    assert_eq!(records.len(), 1, "reinstall upserts, never duplicates");
    assert_eq!(records[0].version.to_string(), "0.2.0");
    assert_eq!(records[0].source, "local:b.italapkg");
}

#[test]
fn unsigned_is_refused_by_default_and_allowed_with_the_flag() {
    let dir = install_dir();
    let plugins = dir.path().join("plugins");
    let bytes = pack_package(MANIFEST_V1, b"component", None).unwrap();

    let err = install_package(
        &bytes,
        "local:u.italapkg",
        &plugins,
        InstallOptions::default(),
    )
    .unwrap_err();
    assert!(matches!(err, InstallError::UnsignedRefused));
    assert!(
        !plugins.join("test.hello").exists(),
        "refusal must leave nothing behind"
    );
    assert!(installed(&plugins).unwrap().is_empty());

    let record = install_package(
        &bytes,
        "local:u.italapkg",
        &plugins,
        InstallOptions {
            allow_unsigned: true,
        },
    )
    .unwrap();
    assert_eq!(record.publisher_fingerprint, None);
}

#[test]
fn publisher_change_is_refused_tofu() {
    let dir = install_dir();
    let plugins = dir.path().join("plugins");
    install_package(
        &signed(MANIFEST_V1, &seed(1)),
        "local:a.italapkg",
        &plugins,
        InstallOptions::default(),
    )
    .unwrap();

    // Same plugin id, different signing key.
    let err = install_package(
        &signed(MANIFEST_V2, &seed(2)),
        "local:b.italapkg",
        &plugins,
        InstallOptions::default(),
    )
    .unwrap_err();
    assert!(matches!(err, InstallError::FingerprintConflict { .. }));

    // And a signed id cannot be silently replaced by an unsigned package,
    // even with --allow-unsigned (that flag is for first installs).
    let unsigned = pack_package(MANIFEST_V2, b"component", None).unwrap();
    let err = install_package(
        &unsigned,
        "local:c.italapkg",
        &plugins,
        InstallOptions {
            allow_unsigned: true,
        },
    )
    .unwrap_err();
    assert!(matches!(err, InstallError::FingerprintConflict { .. }));

    let records = installed(&plugins).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].version.to_string(), "0.1.0", "record untouched");
}

#[test]
fn incompatible_manifest_is_refused() {
    let dir = install_dir();
    let plugins = dir.path().join("plugins");
    let stale = concat!(
        "id = \"test.stale\"\n",
        "version = \"1.0.0\"\n",
        "api_range = \">=9.0\"\n",
        "plugin_type = \"tool\"\n",
        "capabilities = []\n",
    );
    let err = install_package(
        &signed(stale, &seed(1)),
        "local:s.italapkg",
        &plugins,
        InstallOptions::default(),
    )
    .unwrap_err();
    assert!(matches!(err, InstallError::Incompatible { .. }));
}

#[test]
fn tampered_package_installs_nothing() {
    let dir = install_dir();
    let plugins = dir.path().join("plugins");
    let mut bytes = signed(MANIFEST_V1, &seed(1));
    // Corrupt somewhere inside the component entry region.
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xFF;
    assert!(
        open_package(&bytes).is_err(),
        "fixture sanity: tamper detected"
    );
    assert!(
        install_package(
            &bytes,
            "local:t.italapkg",
            &plugins,
            InstallOptions::default()
        )
        .is_err()
    );
    assert!(!plugins.join("test.hello").exists());
    assert!(installed(&plugins).unwrap().is_empty());
}

#[test]
fn uninstall_removes_dir_and_record_and_missing_is_typed() {
    let dir = install_dir();
    let plugins = dir.path().join("plugins");
    install_package(
        &signed(MANIFEST_V1, &seed(1)),
        "local:a.italapkg",
        &plugins,
        InstallOptions::default(),
    )
    .unwrap();

    uninstall(&PluginId::new("test.hello"), &plugins).unwrap();
    assert!(!plugins.join("test.hello").exists());
    assert!(installed(&plugins).unwrap().is_empty());

    let err = uninstall(&PluginId::new("test.hello"), &plugins).unwrap_err();
    assert!(matches!(err, InstallError::NotInstalled(_)));
}

#[test]
fn trust_is_surfaced_for_display() {
    // The CLI shows the fingerprint before asking for consent; the package
    // layer carries it, so the installer never re-derives it.
    let opened = open_package(&signed(MANIFEST_V1, &seed(3))).unwrap();
    let PackageTrust::Verified {
        publisher_fingerprint,
    } = opened.trust
    else {
        panic!("signed");
    };
    assert_eq!(publisher_fingerprint.len(), 64);
}
