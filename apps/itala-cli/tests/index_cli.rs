//! End-to-end `itala plugin install <name>` / `plugin search` suite
//! (ext-index IX-2): a localhost fixture index serves a signed catalog
//! and a real signed `.italapkg`. The full loop installs the real
//! word-count guest and runs it; the tamper matrix breaks every trust
//! link in turn and proves zero side effects; offline is typed.

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;

use assert_cmd::Command;
use ed25519_dalek::SigningKey;
use itala_kernel::manifest::PluginType;
use itala_plugin_host::index::{Catalog, CatalogPackage, MAX_CATALOG_BYTES, pack_catalog};
use itala_plugin_host::install::installed;
use itala_plugin_host::pack_package;
use semver::Version;
use tempfile::TempDir;

/// The fixture index root key.
const ROOT_SEED: [u8; 32] = [7; 32];
/// The fixture publisher (signs the package).
const PUBLISHER_SEED: [u8; 32] = [9; 32];
/// A key that signs nothing the fixture trusts.
const OTHER_SEED: [u8; 32] = [10; 32];

/// The committed proving component (kept fresh by `just build-plugins`).
const WORD_COUNT_WASM: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/itala-wasmtime/tests/fixtures/word_count.wasm"
);

const WORD_COUNT_MANIFEST: &str = concat!(
    "id = \"word-count\"\n",
    "version = \"0.1.0\"\n",
    "api_range = \">=0.1, <2.0\"\n",
    "plugin_type = \"tool\"\n",
    "capabilities = []\n",
);

fn cli() -> Command {
    Command::cargo_bin("itala").expect("itala binary built")
}

fn fresh_vault() -> TempDir {
    let tmp = TempDir::new().expect("tempdir");
    cli().arg("init").arg(tmp.path()).assert().success();
    tmp
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn pubkey_hex(seed: &[u8; 32]) -> String {
    hex(&SigningKey::from_bytes(seed).verifying_key().to_bytes())
}

fn blake3_hex(bytes: &[u8]) -> String {
    hex(blake3::hash(bytes).as_bytes())
}

fn word_count_component() -> Vec<u8> {
    std::fs::read(WORD_COUNT_WASM)
        .unwrap_or_else(|e| panic!("fixture component missing (run `just build-plugins`): {e}"))
}

/// The real signed word-count package.
fn word_count_package() -> Vec<u8> {
    pack_package(
        WORD_COUNT_MANIFEST,
        &word_count_component(),
        Some(&PUBLISHER_SEED),
    )
    .expect("fixture package packs")
}

/// A 2.0.0-rc.1 word-count package (never selected by resolution).
fn rc_package() -> Vec<u8> {
    let manifest = WORD_COUNT_MANIFEST.replace("0.1.0", "2.0.0-rc.1");
    pack_package(&manifest, &word_count_component(), Some(&PUBLISHER_SEED)).unwrap()
}

/// Builds a package whose signature block exists but holds garbage: the
/// payload and its hashes stay consistent, only the signature is broken
/// — `open_package` reports it untrusted while the outer links hold.
fn broken_signature_package() -> Vec<u8> {
    let good = word_count_package();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&good)).unwrap();
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).unwrap();
        let name = file.name().expect("entry name").to_string();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        entries.push((name, bytes));
    }
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, bytes) in &entries {
            let bytes = if name == "signature.bin" {
                vec![0x42; 96]
            } else {
                bytes.clone()
            };
            writer.start_file(name.as_str(), options).unwrap();
            writer.write_all(&bytes).unwrap();
        }
        writer.finish().unwrap();
    }
    cursor.into_inner()
}

/// A catalog row pinning `package` at `url` under `publisher_hex`.
fn row(id: &str, version: &str, package: &[u8], url: &str, publisher_hex: &str) -> CatalogPackage {
    CatalogPackage {
        id: id.to_string(),
        version: Version::parse(version).unwrap(),
        plugin_type: PluginType::Tool,
        publisher: publisher_hex.to_string(),
        url: url.to_string(),
        blake3: blake3_hex(package),
        size: package.len() as u64,
    }
}

fn catalog_bytes(rows: &[CatalogPackage], signer: &[u8; 32]) -> Vec<u8> {
    pack_catalog(
        &Catalog {
            version: 1,
            packages: rows.to_vec(),
        },
        signer,
    )
}

/// One fixture route's canned response.
enum FixtureRoute {
    /// 200 OK carrying the body.
    Ok(Vec<u8>),
    /// 302 Found pointing at `target` — the client must refuse to follow.
    Redirect(String),
}

/// A minimal localhost HTTP server (the fixture-index stand-in; no real
/// network). Binds first, then builds its routes from the live port —
/// so fixture catalogs can pin package URLs on this very server.
struct FixtureIndex {
    #[allow(dead_code)] // readable via methods; kept for debugging
    port: u16,
}

impl FixtureIndex {
    fn start(routes_of: impl FnOnce(u16) -> BTreeMap<String, Vec<u8>> + Send + 'static) -> Self {
        Self::start_responding(move |port| {
            routes_of(port)
                .into_iter()
                .map(|(path, body)| (path, FixtureRoute::Ok(body)))
                .collect()
        })
    }

    /// The general constructor: routes answer with full control over
    /// status and headers (the redirect/transport-guard tests).
    fn start_responding(
        routes_of: impl FnOnce(u16) -> BTreeMap<String, FixtureRoute> + Send + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture port");
        let port = listener.local_addr().expect("fixture addr").port();
        let routes = std::sync::Arc::new(routes_of(port));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let routes = std::sync::Arc::clone(&routes);
                std::thread::spawn(move || {
                    let mut buf = [0u8; 8192];
                    let mut req = Vec::new();
                    // Read until end of headers; fixture requests carry
                    // no bodies.
                    while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                        let n = stream.read(&mut buf).unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        req.extend_from_slice(&buf[..n]);
                    }
                    let path = String::from_utf8_lossy(&req)
                        .split(' ')
                        .nth(1)
                        .unwrap_or_default()
                        .to_string();
                    let (status, headers, body): (&str, String, Vec<u8>) =
                        routes.get(&path).map_or_else(
                            || ("404 Not Found", String::new(), b"not found".to_vec()),
                            |route| match route {
                                FixtureRoute::Ok(bytes) => ("200 OK", String::new(), bytes.clone()),
                                FixtureRoute::Redirect(target) => {
                                    ("302 Found", format!("Location: {target}\r\n"), Vec::new())
                                }
                            },
                        );
                    let head = format!(
                        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&body);
                });
            }
        });
        Self { port }
    }

    /// The catalog URL configuring the vault against this fixture.
    fn catalog_url(&self) -> String {
        format!("http://127.0.0.1:{}/catalog.json", self.port)
    }
}

/// Points the vault's `[plugins]` config at `index_url`, trusting the
/// fixture root key.
fn configure(vault: &TempDir, index_url: &str) {
    let cfg = format!(
        "[plugins]\nindex = \"{index_url}\"\nroot_key = \"{}\"\n",
        pubkey_hex(&ROOT_SEED)
    );
    std::fs::write(vault.path().join(".itala").join("config.toml"), cfg)
        .expect("write fixture config");
}

/// A port with nothing listening — the offline index.
fn dead_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    drop(listener);
    port
}

fn run_install(vault: &TempDir, name: &str) -> assert_cmd::assert::Assert {
    cli()
        .arg("plugin")
        .arg("install")
        .arg(name)
        .arg("--vault")
        .arg(vault.path())
        .arg("--yes")
        .assert()
}

/// Asserts the tamper fallout: exit 1, the typed message on stderr, and
/// zero side effects — no plugin directory, no install record.
fn assert_clean_failure(vault: &TempDir, out: &assert_cmd::assert::Assert, needle: &str) {
    let output = out.get_output();
    assert!(!output.status.success(), "tampered install must fail");
    assert_eq!(
        output.status.code(),
        Some(1),
        "runtime failures exit 1, never a crash"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(needle),
        "stderr must name the typed failure {needle:?}, got: {stderr}"
    );
    assert!(
        !vault.path().join(".itala/plugins/word-count").exists(),
        "no plugin directory may be written"
    );
    assert!(
        !vault.path().join(".itala/plugins/registry.json").exists(),
        "no install record may be written"
    );
}

/// The good fixture: root-signed catalog pinning the real, correctly
/// publisher-signed word-count package at `/pkg.italapkg`.
fn good_fixture() -> FixtureIndex {
    let package = word_count_package();
    FixtureIndex::start(move |port| {
        let rows = vec![row(
            "word-count",
            "0.1.0",
            &package,
            &format!("http://127.0.0.1:{port}/pkg.italapkg"),
            &pubkey_hex(&PUBLISHER_SEED),
        )];
        BTreeMap::from([
            (
                "/catalog.json".to_string(),
                catalog_bytes(&rows, &ROOT_SEED),
            ),
            ("/pkg.italapkg".to_string(), package),
        ])
    })
}

#[test]
fn install_from_index_installs_and_runs_word_count() {
    let vault = fresh_vault();
    let index = good_fixture();
    configure(&vault, &index.catalog_url());

    run_install(&vault, "word-count")
        .success()
        .stdout(predicates::str::contains("installed word-count 0.1.0"));

    // Durable record: index source, publisher fingerprint, no grants.
    let records = installed(&vault.path().join(".itala").join("plugins")).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].id.as_str(), "word-count");
    assert!(records[0].source.starts_with("index:http://127.0.0.1:"));
    assert_eq!(
        records[0].publisher_fingerprint,
        Some(blake3_hex(
            &SigningKey::from_bytes(&PUBLISHER_SEED)
                .verifying_key()
                .to_bytes()
        ))
    );

    // The installed plugin runs — the real word-count guest (ext-tool path).
    cli()
        .arg("plugin")
        .arg("run")
        .arg("word-count")
        .arg("--vault")
        .arg(vault.path())
        .arg("--input")
        .arg("one two three four")
        .assert()
        .success()
        .stdout("words: 4\nchars: 18\nheadings: 0\n");
}

#[test]
fn tampered_catalog_signature_is_untrusted_and_writes_nothing() {
    let vault = fresh_vault();
    let package = word_count_package();
    // Catalog signed by the WRONG root key; the row's url is never
    // fetched before the signature kills the flow.
    let index = FixtureIndex::start(move |port| {
        let rows = vec![row(
            "word-count",
            "0.1.0",
            &package,
            &format!("http://127.0.0.1:{port}/pkg.italapkg"),
            &pubkey_hex(&PUBLISHER_SEED),
        )];
        BTreeMap::from([
            (
                "/catalog.json".to_string(),
                catalog_bytes(&rows, &OTHER_SEED),
            ),
            ("/pkg.italapkg".to_string(), package),
        ])
    });
    configure(&vault, &index.catalog_url());

    assert_clean_failure(
        &vault,
        &run_install(&vault, "word-count"),
        "untrusted catalog",
    );
}

#[test]
fn publisher_mismatch_is_typed_and_writes_nothing() {
    let vault = fresh_vault();
    let package = word_count_package();
    // Catalog (validly root-signed) pins a DIFFERENT publisher than the
    // key that signed the served package.
    let index = FixtureIndex::start(move |port| {
        let rows = vec![row(
            "word-count",
            "0.1.0",
            &package,
            &format!("http://127.0.0.1:{port}/pkg.italapkg"),
            &pubkey_hex(&OTHER_SEED),
        )];
        BTreeMap::from([
            (
                "/catalog.json".to_string(),
                catalog_bytes(&rows, &ROOT_SEED),
            ),
            ("/pkg.italapkg".to_string(), package),
        ])
    });
    configure(&vault, &index.catalog_url());

    assert_clean_failure(
        &vault,
        &run_install(&vault, "word-count"),
        "catalog pins publisher",
    );
}

#[test]
fn broken_package_signature_is_typed_and_writes_nothing() {
    let vault = fresh_vault();
    // Signature garbage, hashes consistent, catalog pins exactly these
    // bytes — the hostile-index case where every outer link holds.
    let package = broken_signature_package();
    let index = FixtureIndex::start(move |port| {
        let rows = vec![row(
            "word-count",
            "0.1.0",
            &package,
            &format!("http://127.0.0.1:{port}/pkg.italapkg"),
            &pubkey_hex(&PUBLISHER_SEED),
        )];
        BTreeMap::from([
            (
                "/catalog.json".to_string(),
                catalog_bytes(&rows, &ROOT_SEED),
            ),
            ("/pkg.italapkg".to_string(), package),
        ])
    });
    configure(&vault, &index.catalog_url());

    assert_clean_failure(
        &vault,
        &run_install(&vault, "word-count"),
        "untrusted package",
    );
}

#[test]
fn hash_mismatch_is_typed_and_writes_nothing() {
    let vault = fresh_vault();
    // Same size, different hash: the pinned size bound passes and the
    // hash link itself fails — the layer below the size guard.
    let served: Vec<u8> = b"these are not the bytes you are looking for".to_vec();
    let index = FixtureIndex::start(move |port| {
        let mut pinned = row(
            "word-count",
            "0.1.0",
            &served,
            &format!("http://127.0.0.1:{port}/pkg.italapkg"),
            &pubkey_hex(&PUBLISHER_SEED),
        );
        pinned.blake3 = blake3_hex(b"different bytes entirely");
        BTreeMap::from([
            (
                "/catalog.json".to_string(),
                catalog_bytes(&[pinned], &ROOT_SEED),
            ),
            ("/pkg.italapkg".to_string(), served),
        ])
    });
    configure(&vault, &index.catalog_url());

    assert_clean_failure(&vault, &run_install(&vault, "word-count"), "hash mismatch");
}

#[test]
fn offline_index_is_a_typed_fetch_failure() {
    let vault = fresh_vault();
    configure(
        &vault,
        &format!("http://127.0.0.1:{}/catalog.json", dead_port()),
    );

    assert_clean_failure(&vault, &run_install(&vault, "word-count"), "fetch failed");

    // Search degrades the same typed way.
    let out = cli()
        .arg("plugin")
        .arg("search")
        .arg("word")
        .arg("--vault")
        .arg(vault.path())
        .assert();
    let output = out.get_output();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("fetch failed"),
        "offline search is a typed fetch failure"
    );
}

#[test]
fn search_renders_deterministic_rows() {
    let vault = fresh_vault();
    let package = word_count_package();
    let index = FixtureIndex::start(move |port| {
        let pkg_url = format!("http://127.0.0.1:{port}/pkg.italapkg");
        let publisher = pubkey_hex(&PUBLISHER_SEED);
        let rows = vec![
            row("word-count", "0.1.0", &package, &pkg_url, &publisher),
            row("word-count", "1.0.0", &package, &pkg_url, &publisher),
            row("other.hello", "0.2.0", &package, &pkg_url, &publisher),
        ];
        BTreeMap::from([(
            "/catalog.json".to_string(),
            catalog_bytes(&rows, &ROOT_SEED),
        )])
    });
    configure(&vault, &index.catalog_url());

    cli()
        .arg("plugin")
        .arg("search")
        .arg("word")
        .arg("--vault")
        .arg(vault.path())
        .assert()
        .success()
        .stdout("word-count  0.1.0  tool\nword-count  1.0.0  tool\n");

    cli()
        .arg("plugin")
        .arg("search")
        .arg("hello")
        .arg("--vault")
        .arg(vault.path())
        .assert()
        .success()
        .stdout("other.hello  0.2.0  tool\n");
}

#[test]
fn install_resolves_highest_stable_version() {
    let vault = fresh_vault();
    let stable = word_count_package();
    let rc = rc_package();
    let index = FixtureIndex::start(move |port| {
        let publisher = pubkey_hex(&PUBLISHER_SEED);
        let rows = vec![
            row(
                "word-count",
                "0.1.0",
                &stable,
                &format!("http://127.0.0.1:{port}/stable.italapkg"),
                &publisher,
            ),
            row(
                "word-count",
                "2.0.0-rc.1",
                &rc,
                &format!("http://127.0.0.1:{port}/rc.italapkg"),
                &publisher,
            ),
        ];
        BTreeMap::from([
            (
                "/catalog.json".to_string(),
                catalog_bytes(&rows, &ROOT_SEED),
            ),
            ("/stable.italapkg".to_string(), stable.clone()),
            ("/rc.italapkg".to_string(), rc),
        ])
    });
    configure(&vault, &index.catalog_url());

    // The stable 0.1.0 wins over the 2.0.0-rc.1 row.
    run_install(&vault, "word-count")
        .success()
        .stdout(predicates::str::contains("installed word-count 0.1.0"));
}

#[test]
fn signed_catalog_pinning_non_loopback_http_is_refused() {
    // The transport boundary: a VALIDLY root-signed catalog whose row
    // pins an off-loopback plain-http URL must be refused before any
    // bytes move — the signature chain never substitutes for the scheme
    // gate.
    let vault = fresh_vault();
    let package = word_count_package();
    let index = FixtureIndex::start(move |_port| {
        let rows = vec![row(
            "word-count",
            "0.1.0",
            &package,
            "http://10.0.0.1:9/pkg.italapkg",
            &pubkey_hex(&PUBLISHER_SEED),
        )];
        BTreeMap::from([(
            "/catalog.json".to_string(),
            catalog_bytes(&rows, &ROOT_SEED),
        )])
    });
    configure(&vault, &index.catalog_url());

    assert_clean_failure(
        &vault,
        &run_install(&vault, "word-count"),
        "refusing non-HTTPS",
    );
}

#[test]
fn redirect_response_is_refused_not_followed() {
    // A redirect on the catalog fetch itself: never followed (no
    // downgrade or mid-flight host hop possible), typed fetch failure.
    let vault = fresh_vault();
    let index = FixtureIndex::start_responding(|port| {
        BTreeMap::from([(
            "/catalog.json".to_string(),
            FixtureRoute::Redirect(format!("http://127.0.0.1:{port}/evil.json")),
        )])
    });
    configure(&vault, &index.catalog_url());

    assert_clean_failure(&vault, &run_install(&vault, "word-count"), "HTTP 302");
}

#[test]
fn oversize_catalog_is_a_typed_fetch_failure() {
    // The 1 MiB catalog bomb guard: a validly signed catalog streaming
    // past MAX_CATALOG_BYTES dies typed before it is ever parsed.
    let vault = fresh_vault();
    let index = FixtureIndex::start(move |_port| {
        let package = word_count_package();
        let publisher = pubkey_hex(&PUBLISHER_SEED);
        let rows: Vec<_> = (0..6000)
            .map(|n| {
                row(
                    &format!("pad-{n:04}"),
                    "0.1.0",
                    &package,
                    "https://index.itala.dev/pkg.italapkg",
                    &publisher,
                )
            })
            .collect();
        let doc = catalog_bytes(&rows, &ROOT_SEED);
        assert!(
            doc.len() as u64 > MAX_CATALOG_BYTES,
            "fixture catalog must exceed the bound ({} bytes)",
            doc.len()
        );
        BTreeMap::from([("/catalog.json".to_string(), doc)])
    });
    configure(&vault, &index.catalog_url());

    assert_clean_failure(
        &vault,
        &run_install(&vault, "word-count"),
        "streams past its",
    );
}

#[test]
fn package_streaming_past_pinned_size_is_a_typed_failure() {
    // Serving more than the pinned size: the download bound fires
    // before any hashing or parsing.
    let vault = fresh_vault();
    let package = word_count_package();
    let index = FixtureIndex::start(move |port| {
        let mut padded = package.clone();
        padded.extend_from_slice(b"0123456789abcdef");
        let rows = vec![row(
            "word-count",
            "0.1.0",
            &package,
            &format!("http://127.0.0.1:{port}/pkg.italapkg"),
            &pubkey_hex(&PUBLISHER_SEED),
        )];
        BTreeMap::from([
            (
                "/catalog.json".to_string(),
                catalog_bytes(&rows, &ROOT_SEED),
            ),
            ("/pkg.italapkg".to_string(), padded),
        ])
    });
    configure(&vault, &index.catalog_url());

    assert_clean_failure(
        &vault,
        &run_install(&vault, "word-count"),
        "streams past its",
    );
}

#[test]
fn short_package_body_is_a_typed_size_mismatch() {
    // Serving fewer bytes than the pin: the stream bound passes, the
    // exact-size link fires — the layer beneath the download guard.
    let vault = fresh_vault();
    let package = word_count_package();
    let index = FixtureIndex::start(move |port| {
        let short = package[..package.len() - 16].to_vec();
        let rows = vec![row(
            "word-count",
            "0.1.0",
            &package,
            &format!("http://127.0.0.1:{port}/pkg.italapkg"),
            &pubkey_hex(&PUBLISHER_SEED),
        )];
        BTreeMap::from([
            (
                "/catalog.json".to_string(),
                catalog_bytes(&rows, &ROOT_SEED),
            ),
            ("/pkg.italapkg".to_string(), short),
        ])
    });
    configure(&vault, &index.catalog_url());

    assert_clean_failure(&vault, &run_install(&vault, "word-count"), "catalog pins");
}

#[test]
fn malformed_root_key_override_fails_closed() {
    // A bad `[plugins] root_key` fails before any network with the
    // config line named — the trust root is never guessed.
    let vault = fresh_vault();
    let cfg = "[plugins]\n\
               index = \"https://index.itala.dev/catalog.json\"\n\
               root_key = \"zz43\"\n";
    std::fs::write(vault.path().join(".itala").join("config.toml"), cfg)
        .expect("write fixture config");

    assert_clean_failure(
        &vault,
        &run_install(&vault, "word-count"),
        "`root_key` must be 64 hex characters",
    );
}

#[test]
fn index_override_without_root_key_keeps_the_built_in_root() {
    // The IX-1 mirror case: an index override alone must not shift the
    // trust root — the fixture catalog, validly signed by the fixture
    // root, stays untrusted under the built-in itala key.
    let vault = fresh_vault();
    let index = good_fixture();
    let cfg = format!("[plugins]\nindex = \"{}\"\n", index.catalog_url());
    std::fs::write(vault.path().join(".itala").join("config.toml"), cfg)
        .expect("write fixture config");

    assert_clean_failure(
        &vault,
        &run_install(&vault, "word-count"),
        "untrusted catalog",
    );
}

#[test]
fn index_install_consent_decline_writes_nothing() {
    // Answering the consent prompt with "n" aborts the index install
    // with zero side effects, exactly like the local-file path.
    let vault = fresh_vault();
    let index = good_fixture();
    configure(&vault, &index.catalog_url());

    let out = cli()
        .arg("plugin")
        .arg("install")
        .arg("word-count")
        .arg("--vault")
        .arg(vault.path())
        .write_stdin("n\n")
        .assert();

    assert_clean_failure(&vault, &out, "aborted — nothing was installed");
}
