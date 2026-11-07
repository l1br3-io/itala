# Recipes are silent on success and announce only on failure (AGENTS.md):
# `set quiet` stops just from echoing each recipe line, and gates route
# through `quietly` so a green run costs zero output tokens while a red
# one replays the full log with its exit code.
set quiet

default: lint test

ci: lint test deny doc

fmt:
    cargo fmt --all

lint:
    {{just_executable()}} quietly 'cargo fmt --all -- --check'
    {{just_executable()}} quietly 'cargo clippy --workspace --all-targets --all-features -- -D warnings'

test:
    {{just_executable()}} quietly 'cargo nextest run --workspace --no-tests=pass'
    {{just_executable()}} quietly 'cargo test --doc --workspace'

deny: (quietly "cargo deny check")

doc: (quietly 'RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace')

# Compile-check core crates for wasm32 (ADR-0008 follow-up). Standalone by
# design: wiring it into `ci` is a separate decision — see tasks/plan.md
# open questions. Requires `rustup target add wasm32-unknown-unknown`.
check-wasm: (quietly "cargo check -p itala-kernel -p itala-note --target wasm32-unknown-unknown")

# Build plugins/* guests as WASM components (M5 ext-wit + ext-runtime).
# Requires `rustup target add wasm32-unknown-unknown`.
#
# Guests compile to core modules for wasm32-unknown-unknown — the wasip2
# target drags in WASI imports, which the host never links (ADR-0005: no
# ambient authority) — and are then componentized by the adapter crate's
# build tool. Artifacts land in the adapter's tests/fixtures/ as pinned
# bytes so `just test` stays hermetic; re-run whenever a guest changes. The
# header check confirms each artifact is a component (version 0xd).
build-plugins:
    #!/usr/bin/env bash
    set -euo pipefail
    guests=(fixture-hello fixture-stale fixture-loop fixture-hog word-count export-txt cmd-outline render-box)
    log="$(mktemp)"
    if ! {{just_executable()}} quietly "cargo build --target wasm32-unknown-unknown $(printf -- '-p %s ' "${guests[@]}")" >"$log" 2>&1; then
        cat "$log"; rm -f "$log"; exit 1
    fi
    rm -f "$log"
    for crate in "${guests[@]}"; do
        artifact="${crate//-/_}.wasm"
        core="target/wasm32-unknown-unknown/debug/${artifact}"
        out="crates/itala-wasmtime/tests/fixtures/${artifact}"
        test -f "$core" || { echo "core module missing: $core"; exit 1; }
        if ! {{just_executable()}} quietly "cargo run -q -p itala-wasmtime --features componentize --bin itala-componentize -- $core $out" >"$log" 2>&1; then
            cat "$log"; rm -f "$log"; exit 1
        fi
        [ "$(xxd -p -l 8 "$out")" = "0061736d0d000100" ] \
            || { echo "not a component: $out"; exit 1; }
    done
    rm -f "$log"

# Run a command via the shell, printing its combined output only when it
# fails. Kept last so the parameterless `default` above stays just's
# default recipe (just picks the first recipe when `just` is invoked
# bare).
[private]
quietly command:
    #!/usr/bin/env bash
    set -euo pipefail
    out="$(mktemp)"
    set +e
    bash -c '{{command}}' >"$out" 2>&1
    status=$?
    set -e
    if [ "$status" -ne 0 ]; then
        cat "$out"
        rm -f "$out"
        exit "$status"
    fi
    rm -f "$out"
