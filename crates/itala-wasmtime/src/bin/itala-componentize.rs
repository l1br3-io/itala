//! `itala-componentize` — build tool for `plugins/*` guests.
//!
//! Guests compile to `wasm32-unknown-unknown` core modules (no WASI at
//! all); wit-bindgen embeds the `component-type` custom section describing
//! the bound world. This tool wraps such a module into a WASM component
//! (`wit_component::ComponentEncoder`), which is what the adapter
//! instantiates. Kept inside the adapter crate behind the `componentize`
//! feature so the workspace needs no extra tooling installs —
//! `just build-plugins` drives it.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: itala-componentize <core-module.wasm> <out-component.wasm>");
        return ExitCode::FAILURE;
    }
    match run(&args[1], &args[2]) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("componentize failed: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Reads the core module at `input`, wraps it, writes the component to
/// `output`.
fn run(input: &str, output: &str) -> Result<(), String> {
    let module = std::fs::read(input).map_err(|e| format!("read {input}: {e}"))?;
    let mut encoder = wit_component::ComponentEncoder::default()
        .module(&module)
        .map_err(|e| {
            format!("core module rejected (does it embed a component-type section?): {e}")
        })?
        .validate(true);
    let component = encoder.encode().map_err(|e| format!("encode: {e}"))?;
    std::fs::write(output, &component).map_err(|e| format!("write {output}: {e}"))?;
    Ok(())
}
