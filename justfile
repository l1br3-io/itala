default: lint test

ci: lint test deny doc

fmt:
    cargo fmt --all

lint:
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets --all-features -- -D warnings

test:
    cargo nextest run --workspace --no-tests=pass
    cargo test --doc --workspace

deny:
    cargo deny check

doc:
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace

# Compile-check core crates for wasm32 (ADR-0008 follow-up). Standalone by
# design: wiring it into `ci` is a separate decision — see tasks/plan.md
# open questions. Requires `rustup target add wasm32-unknown-unknown`.
check-wasm:
    cargo check -p itala-kernel -p itala-note --target wasm32-unknown-unknown
