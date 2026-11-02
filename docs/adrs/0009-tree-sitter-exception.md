# ADR-0009 — The tree-sitter exception: one C core for incremental markdown parsing

- **Status:** Accepted
- **Date:** 2026-11-02
- **See also:** [ADR-0008](./0008-pure-rust-platforms-and-mobile-ffi.md),
  [editor research](../research/2026-11-01-obsidian-style-editor-in-rust.md),
  [feasibility research](../research/2026-11-01-pure-rust-feasibility.md)

## Context

M2 needs an incremental markdown syntax model: re-parse an edited buffer
in microseconds, not milliseconds, the way CodeMirror 6/Lezer do for
Obsidian (research §A/§C). ADR-0008 committed the product to pure Rust
everywhere except mobile. The two Rust-native markdown parsers we already
carry (pulldown-cmark, comrak) are renderers — whole-document AST/event
streams with no incremental editing seam. No pure-Rust engine with
tree-sitter-class incremental parsing and editor integration exists as of
2026-11. The spec therefore map-approved `tree-sitter` + git-dep
`tree-sitter-markdown`, gated on this ADR recording the spike outcome
(SPEC-doc-parse: "spike-gated").

The spike had two questions to answer before the dependency becomes
load-bearing:

**(a) Can the grammar express `[[wikilinks]]` / `![[embeds]]` / `#tags`
via injections/queries, or is the post-hoc range-scan fallback needed?**

**(b) Does the C core cross-compile for `wasm32-unknown-unknown`, or must
the grammar compile out on wasm?**

## Spike findings

### (a) Grammar coverage: no — range-scan fallback chosen

The grammar repo *contains* Obsidian extensions (`wiki_link`, `tag` rules
in the inline grammar), but they are **generation-time** toggles:
`common/common.js` reads `process.env.EXTENSION_WIKI_LINK` /
`EXTENSION_TAGS` when `tree-sitter generate` produces the checked-in
`parser.c`/`node-types.json`. The crate's Rust `build.rs` passes no such
defines (it reads only `TARGET` and the wasm headers path), so a git
dependency *cannot* enable them. Empirically pinned by the committed
canary test `spike_grammar_has_no_wiki_link_or_tag_nodes`:
`tests/parse.rs` in `crates/itala-note`.

Even with a regenerated fork, the upstream rules are a poor fit: the
wikilink target is aliased to `link_destination` (no `#heading`/`^block`
sub-structure), display is aliased to `link_text`, and there is no embed
rule at all (`![[…]]` is `!` text followed by a wikilink). Maintaining a
grammar fork plus `tree-sitter-cli` in the build to get a node shape we
would still re-shape adds supply-chain surface for less fidelity.

**Decision:** the spec's pre-approved fallback — a post-hoc range scan
over inline nodes (DP-3). Itala controls wikilink/embed/tag semantics
(anchors, block refs, display text, tag scope rules mirroring Obsidian:
tags inside code spans and links are not tags) in plain, unit-testable
Rust, and the scan naturally skips `code_span`/link-internal ranges.

### (b) wasm32: cross-compiles green — no feature-gate

`just check-wasm` (`cargo check -p itala-kernel -p itala-note
--target wasm32-unknown-unknown`) passes with both crates in the graph
(2026-11-02, Ubuntu host, clang 18.1.3): the grammar's `parser.c` compiles
for wasm through the `cc` build dependency, which invokes clang with a
wasm target. The grammar therefore ships on wasm — no compile-out
feature-gate, and DP-4's remaining wasm obligation is only to keep the
recipe green. The prerequisite is a wasm-capable C toolchain on the build
host (see Consequences): a bare-rustup/gcc-only machine cannot run this
one check, though it can still build, test, lint, and deny everything
else.

## Decision

1. **Scope of the exception:** exactly two crates — the `tree-sitter`
   runtime (0.27, MIT, crates.io) and the `tree-sitter-markdown` grammar
   consumed as the `tree-sitter-md` git dependency (MIT,
   `tree-sitter-grammars/tree-sitter-markdown`, pinned to rev
   `41ff24a6c775492c543b09228aeb98d1cd2b3a0f`; its crates.io publication
   was abandoned in 2021). Transitive additions: `tree-sitter-language`
   (MIT) and the `cc` build dependency. No further grammars without a new
   ADR.
2. **Purity accounting against ADR-0008:** this is the *one* sanctioned
   C core. ADR-0008's principle ("pure Rust everywhere except mobile")
   is preserved in substance: all C lives inside the grammar/runtime
   crates and is compiled through their own build scripts; our code stays
   `#![forbid(unsafe_code)]` (workspace-enforced); we author no FFI. The
   exception exists because the alternative was no incremental editor
   seam at all.
3. **Containment rule:** tree-sitter types never appear in any public
   API of this workspace. `itala_note::parse` exposes its own
   `SyntaxModel`/`SyntaxKind` types; byte↔char conversion happens exactly
   at that module boundary (public spans are char offsets); the engine
   stays swappable behind it.
4. **Itala grammar extensions (wikilinks, embeds, tags) are a Rust
   range-scan layer over inline nodes**, per spike finding (a) — not
   grammar forks or query injections.

## Consequences

- **Positive:** incremental parsing with the maturity the editor surface
  needs (the Helix/Neovim-proven markdown grammar); zero `unsafe` in our
  code; extensions live in reviewable Rust with corpus tests.
- **Negative:** the wasm32 build requires a wasm-capable C toolchain
  (clang) on the build host — `just check-wasm` no longer runs on a
  bare-rustup machine. CI images must carry clang once the check is
  wired into `ci` (separate decision, see tasks/plan.md).
- **Negative:** a git dependency enters the graph (deny-gated to this
  one URL, rev-pinned for reproducibility); grammar upgrades now pin a
  commit, not a release.
- **Neutral:** `cargo deny` gains a documented single-URL `allow-git`
  exception; the canary test fails loudly if a future grammar bump
  starts emitting `wiki_link`/`tag` nodes, forcing a revisit of the
  range-scan choice.
- **Follow-ups:** DP-4 executes the wasm verdict (gate-free green check
  or compile-out feature); `check-wasm` → `ci` wiring stays an open
  question in tasks/plan.md; revisit the range-scan if the canary ever
  trips.
