//! Pins the contractual shape of `wit/plugin.wit` (`itala:plugin`).
//!
//! The file's *validity* is proven by compiling a guest against it
//! (`just build-plugins`); these tests pin the shape the contract
//! promises: the package version, the host interface's exact surface,
//! and the world rules — every surface world imports only
//! `itala:plugin/host` and exports a `describe`.

use std::fs;
use std::path::Path;

const WIT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/wit/plugin.wit");

fn wit() -> String {
    fs::read_to_string(Path::new(WIT_PATH)).unwrap_or_else(|e| panic!("reading {WIT_PATH}: {e}"))
}

/// Returns the body of `interface <name> { … }` or `world <name> { … }`,
/// brace-matched, so per-world assertions see only that block.
fn block(source: &str, keyword: &str, name: &str) -> String {
    let opener = format!("{keyword} {name} {{");
    let start = source
        .find(&opener)
        .unwrap_or_else(|| panic!("no `{opener}` in wit/plugin.wit"));
    let body_start = start + opener.len();
    let mut depth = 1usize;
    let mut end = None;
    for (i, ch) in source[body_start..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(body_start + i);
                    break;
                }
            }
            _ => {}
        }
    }
    let end = end.unwrap_or_else(|| panic!("unterminated block for {name}"));
    source[body_start..end].to_string()
}

#[test]
fn package_is_versioned_0_2_0() {
    let wit = wit();
    assert!(
        wit.contains("package itala:plugin@0.2.0;"),
        "the 0.2.0 contract must be pinned in the package line"
    );
}

#[test]
fn host_interface_offers_exactly_vault_read_write() {
    let host = block(&wit(), "interface", "host");
    assert!(
        host.contains("read-vault-file"),
        "host must read vault files"
    );
    assert!(
        host.contains("write-vault-file"),
        "host must write vault files"
    );
    let funcs = host.matches(": func").count();
    assert_eq!(
        funcs, 2,
        "host must expose exactly read/write (no ambient authority): {host}"
    );
}

#[test]
fn every_world_imports_only_host_and_exports_describe() {
    for world in ["tool", "exporter", "command", "renderer"] {
        let body = block(&wit(), "world", world);
        let imports: Vec<&str> = body
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with("import "))
            .collect();
        assert_eq!(
            imports,
            ["import host;"],
            "world `{world}` must import only itala:plugin/host — never WASI"
        );
        assert!(
            body.lines()
                .any(|l| l.trim().starts_with("export describe")),
            "world `{world}` must export describe"
        );
    }
}
