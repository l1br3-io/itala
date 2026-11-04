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

# Build plugins/* guests as wasm32-wasip2 components (M5 ext-wit).
# Requires `rustup target add wasm32-wasip2`. The header check confirms
# the artifact is a component (version 0xd), not a core module.
build-plugins:
    {{just_executable()}} quietly 'cargo build --target wasm32-wasip2 -p fixture-hello'
    @out=target/wasm32-wasip2/debug/fixture_hello.wasm; \
        test -f "$out" && [ "$(xxd -p -l 8 "$out")" = "0061736d0d000100" ] \
        || { echo "component artifact missing or not a component: $out"; exit 1; }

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
