# Spike: gpui-kit 1.0 adoption evidence for Itala's desktop shell

- **Date:** 2026-12-16
- **Spec:** `SPEC-ui-spike.md` (a local working artifact, not committed). The
  spike answers twelve gates, G1 to G12, before any tracked build
  configuration changes. This note holds the per-gate evidence.
- **Rule for a green gate:** a command and its output appear below it. A gate
  that cannot be exercised on this machine is listed under
  [Not verified here](#not-verified-here) and is never marked green.
- **Kit:** `gpui-kit = "=1.0.0"` with default features (`gpui-pre`,
  `component`, `assets`, `x11`, `web-threads`), which select the official
  `gpui = "=0.3.0"` backend.
- **Scratch project:** `itala-gpui-spike`, a Cargo workspace of its own in a
  sibling directory of the repository checkout. It is not a member of the
  Itala workspace.
- **Conventions:** `$SPIKE` is the scratch directory. Commands run from the
  repository root unless they `cd` elsewhere. Kit sources are read from the
  cargo registry at the pinned version, never from a branch or from memory.
  Paths under the home directory are shown with `~`. Wall times come from a
  32-core machine with cargo limited to 16 jobs, and are informative only.

## Gate status

| Gate | Question | Status | Evidence |
|---|---|---|---|
| G1 | Toolchain | Red as specified. Kit minimum measured: 1.100.0 | [G1](#g1-toolchain) |
| G2 | Dependency policy | Red on a short list: 2 license ids and 5 unmaintained advisories; `bans` and `sources` pass. Exceptions proposed for D-8, none applied | [G2](#g2-dependency-policy) |
| G3 | Linux run | Not run yet | |
| G4 | Editor contract | Not run yet | |
| G5 | Headless tests | Not run yet | |
| G6 | Lint posture | Not run yet | |
| G7 | Threading | Not run yet | |
| G8 | Budgets | Not run yet | |
| G9 | IME | Not run yet | |
| G10 | Accessibility tree | Not run yet | |
| G11 | Native dialogs | Not run yet | |
| G12 | Note round-trip | Not run yet | |

## Environment

| Item | Value |
|---|---|
| OS | Pop!_OS 24.04 LTS, kernel `7.2.15-76070215-generic`, x86_64 |
| Session | Wayland (`XDG_SESSION_TYPE=wayland`, `WAYLAND_DISPLAY=wayland-1`), with XWayland on `DISPLAY=:1` |
| GPU | Intel Raptor Lake-S UHD Graphics and NVIDIA AD106M [GeForce RTX 4070 Max-Q / Mobile] |
| Vulkan ICDs installed | `intel_icd.json`, `nvidia_icd.json`, `nouveau_icd.json`, `radeon_icd.json`, `lvp_icd.json` and others in `/usr/share/vulkan/icd.d/` |
| CPU and RAM | 32 logical CPUs, 62 GB |
| Compilers | gcc and g++ 13.3.0, clang 18.1.3, cmake 3.28.3 |
| Kit system libraries (`pkg-config --exists`) | Present: fontconfig 2.15.0, wayland-client 1.26.0, xkbcommon 1.6.0, xkbcommon-x11 1.6.0, x11 1.8.7, xcb 1.15, openssl 3.0.13, libzstd 1.5.5, alsa 1.2.11. Missing: `webkit2gtk-4.1` (the runtime library `libwebkit2gtk-4.1-0` 2.52.6 is installed, the `-dev` package is not) |
| Toolchains (`rustup toolchain list`) | 1.93.0, 1.95, 1.98.1, 1.99.1, 1.100.0, plus stable and nightly; all `x86_64-unknown-linux-gnu` |
| Tools | rustup; just 1.42.4; cargo-nextest 0.9.150; cargo-deny 0.20.2 |

## Workspace build files before and after

The spike must leave `Cargo.toml`, `Cargo.lock`, `deny.toml` and
`rust-toolchain.toml` unchanged. The snapshot below was taken at commit
`b09d6e2` on branch `feature/ui-spike`, before any spike command ran. The
`rust-toolchain.toml` entry is a local edit that predates the spike (it adds
`rust-analyzer` to `components`; the channel stays 1.93.0).

```text
$ git status --short
 M .agents/skills/rust-best-practices/SKILL.md
 M .agents/skills/rust-best-practices/references/coding-style.md
 M .agents/skills/rust-best-practices/references/patterns.md
 M .agents/skills/rust-best-practices/references/performance.md
 M .agents/skills/rust-best-practices/references/security.md
 M .agents/skills/rust-best-practices/references/testing.md
 D .understand-anything/.understandignore
 D .understand-anything/config.json
 M rust-toolchain.toml
?? .github/workflows/pages.yml
?? .ua/
?? PRODUCT.md
?? site/
```

After every command in G1 and G2, `git status --short` was diffed against
this snapshot and the diff was empty.

## G1 Toolchain

**Question:** does the existing workspace stay green on Rust 1.100.x, and
what is the kit's real minimum?

**Pass means:** `RUSTUP_TOOLCHAIN=1.100.0 just ci` exits 0 with no file
changes; the scratch app builds, or fails with the error recorded, on each
installed toolchain.

**Result: red as specified.** `just ci` exits 101 on 1.100.0, for two
independent reasons: clippy 1.100.0 reports 66 findings on the existing code,
and `cargo deny` reports 17 security advisories and 1 yanked crate in the
locked dependencies. The deny failure also occurs on the pinned 1.93.0, so it
is not caused by the toolchain. `just test` and `just doc` pass on 1.100.0.
No file changed.
**The kit's minimum is 1.100.0 exactly:** the scratch app builds on 1.100.0
and fails on 1.99.1, 1.98.1, 1.95 and 1.93.0.

### G1.1 The workspace gate on 1.100.0

```text
$ RUSTUP_TOOLCHAIN=1.100.0 just ci          # CARGO_BUILD_JOBS=16
# rustc: rustc 1.100.0 (0ef1bc386 2026-11-09)
# cargo: cargo 1.100.0 (3acc79c0c 2026-11-05)
# just:  just 1.42.4
# start: 2026-12-16T10:23:15Z
   ... (two cargo manifest warnings about unused workspace dependencies, log lines 6 to 21) ...
   ... (compilation progress, log lines 22 to 314) ...
error: consider using `sort_by_key`
   --> crates/itala-kernel/src/test_support/graph_conformance.rs:263:5
    |
263 |     loaded.sort_by(|x, y| x.note_id.cmp(&y.note_id));
    |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#unnecessary_sort_by
    = note: `-D clippy::unnecessary-sort-by` implied by `-D warnings`
    = help: to override `-D warnings` add `#[allow(clippy::unnecessary_sort_by)]`
help: try
    |
263 -     loaded.sort_by(|x, y| x.note_id.cmp(&y.note_id));
263 +     loaded.sort_by_key(|x| x.note_id);
    |
   ... (22 more errors from the same two lints, log lines 335 to 818) ...
error: could not compile `itala-kernel` (lib) due to 23 previous errors
warning: build failed, waiting for other jobs to finish...
error: Recipe `quietly` failed with exit code 101
error: Recipe `lint` failed on line 16 with exit code 101
# end: 2026-12-16T10:23:35Z exit=101 wall=20s
```

Lines beginning `...` are elisions; every other line is copied from the log.
The `lint` recipe failed on its second command (the clippy line), so its
first command, `cargo fmt --all -- --check` under rustfmt 1.100.0, passed.
`just ci` stops at the first failing recipe, so `test`, `deny` and `doc` did
not run inside it.

The 23 errors in `itala-kernel` are 18 times
`clippy::unused_async_trait_impl` and 5 times `clippy::unnecessary_sort_by`,
all under `crates/itala-kernel/src/test_support/`. Clippy stopped at that
crate, so this is not the full count; see G1.3.

### G1.2 The four gate recipes on both toolchains

Run one at a time, because `just ci` stops at the first failure.

| Toolchain | `just lint` | `just test` | `just deny` | `just doc` |
|---|---|---|---|---|
| 1.93.0 (pinned) | exit 0, 1 s | exit 0, 23 s | **exit 1**, 1 s | exit 0, 3 s |
| 1.100.0 | **exit 101**, 20 s | exit 0, 47 s | **exit 1**, 1 s | exit 0, 4 s |

The 1.100.0 `lint` figures come from the `just ci` run in G1.1. The other
seven cells are single-recipe runs:

```text
$ just lint                                   # 1.93.0, exit=0 wall=1s
$ just test                                   # 1.93.0, exit=0 wall=23s
$ just deny                                   # 1.93.0, exit=1 wall=1s
advisories FAILED, bans ok, licenses ok, sources ok
error: Recipe `quietly` failed with exit code 1
$ just doc                                    # 1.93.0, exit=0 wall=3s
$ RUSTUP_TOOLCHAIN=1.100.0 just test          # exit=0 wall=47s
$ RUSTUP_TOOLCHAIN=1.100.0 just deny          # exit=1 wall=1s
advisories FAILED, bans ok, licenses ok, sources ok
error: Recipe `quietly` failed with exit code 1
$ RUSTUP_TOOLCHAIN=1.100.0 just doc           # exit=0 wall=4s
```

The workspace is green on its pinned toolchain except for `deny`. That
means `just ci` is red on 1.93.0 today, before any toolchain change.

### G1.3 Clippy 1.100.0 findings on the existing code

Caused by the toolchain: the same tree passes `just lint` on 1.93.0. Two
commands produce the evidence: a pass without `-D warnings` so that every
crate is reported, and a JSON pass for the exact lint names.

```text
$ RUSTUP_TOOLCHAIN=1.100.0 cargo clippy --workspace --all-targets --all-features --message-format=short
   ... (66 `warning:` lines, listed below) ...
# exit=0 wall=17s
$ RUSTUP_TOOLCHAIN=1.100.0 cargo clippy --workspace --all-targets --all-features --message-format=json
# exit=0; 91 warning messages, 66 distinct (lint, file, line) locations
```

| Lint | Distinct locations |
|---|---|
| `clippy::assert_is_empty` | 34 |
| `clippy::unused_async_trait_impl` | 18 |
| `clippy::unnecessary_sort_by` | 6 |
| `clippy::used_underscore_items` | 4 |
| `clippy::suboptimal_flops` | 1 |
| `clippy::useless_format` | 1 |
| `clippy::manual_assert_eq` | 1 |
| `clippy::missing_const_for_fn` | 1 |
| Total | 66 |

| Crate | Locations |
|---|---|
| `itala-kernel` | 28 |
| `itala-search` | 16 |
| `itala-graph` | 10 |
| `itala-vault` | 5 |
| `itala-plugin-host` | 3 |
| `itala-wasmtime` | 2 |
| `itala-store-files` | 2 |

Every location, as reported by the `short` pass:

```text
crates/itala-kernel/src/test_support/graph_conformance.rs:263:5: warning: consider using `sort_by_key`
crates/itala-kernel/src/test_support/graph_conformance.rs:276:5: warning: consider using `sort_by_key`
crates/itala-kernel/src/test_support/memory_graph.rs:98:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_graph.rs:113:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_graph.rs:118:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_graph.rs:139:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_history.rs:60:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_history.rs:73:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_history.rs:82:9: warning: consider using `sort_by_key`
crates/itala-kernel/src/test_support/memory_history.rs:86:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_history.rs:95:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_search.rs:98:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_search.rs:113:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_search.rs:118:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_search.rs:139:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_vfs.rs:71:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_vfs.rs:79:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_vfs.rs:95:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_vfs.rs:135:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_vfs.rs:157:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/memory_vfs.rs:175:5: warning: unused `async` for async trait impl function with no `.await` statements
crates/itala-kernel/src/test_support/search_conformance.rs:264:5: warning: consider using `sort_by_key`
crates/itala-kernel/src/test_support/search_conformance.rs:277:5: warning: consider using `sort_by_key`
crates/itala-store-files/src/history.rs:133:9: warning: consider using `sort_by_key`
crates/itala-store-files/src/history.rs:279:9: warning: used `assert!` to check that a value is empty
crates/itala-kernel/src/graph.rs:158:17: warning: used underscore-prefixed item
crates/itala-kernel/src/history.rs:187:17: warning: used underscore-prefixed item
crates/itala-graph/src/mentions.rs:263:9: warning: used `assert!` to check that a value is empty
crates/itala-graph/src/mentions.rs:272:9: warning: used `assert!` to check that a value is empty
crates/itala-kernel/src/manifest.rs:146:9: warning: used `assert!` to check that a value is empty
crates/itala-kernel/src/search.rs:162:17: warning: used underscore-prefixed item
crates/itala-kernel/src/vfs.rs:173:17: warning: used underscore-prefixed item
crates/itala-graph/src/projection.rs:294:9: warning: used `assert!` to check that a value is empty
crates/itala-search/src/engine.rs:392:17: warning: multiply and add expressions may be calculated more efficiently and accurately
crates/itala-search/src/engine.rs:647:9: warning: used `assert!` to check that a value is empty
crates/itala-search/src/engine.rs:661:9: warning: used `assert!` to check that a value is empty
crates/itala-vault/tests/move_aligned.rs:132:5: warning: useless use of `format!`
crates/itala-search/src/text.rs:585:9: warning: used `assert!` to check that a value is empty
crates/itala-search/src/text.rs:586:9: warning: used `assert!` to check that a value is empty
crates/itala-vault/tests/rewrite_guard.rs:127:5: warning: this could be a `const fn`
crates/itala-graph/tests/events.rs:59:5: warning: used `assert!` to check that a value is empty
crates/itala-graph/tests/events.rs:136:5: warning: used `assert!` to check that a value is empty
crates/itala-graph/tests/events.rs:191:5: warning: used `assert!` to check that a value is empty
crates/itala-graph/tests/queries.rs:226:5: warning: used `assert!` to check that a value is empty
crates/itala-graph/tests/occurrences.rs:180:5: warning: used `assert!` to check that a value is empty
crates/itala-vault/src/notes.rs:644:9: warning: used `assert!` to check that a value is empty
crates/itala-vault/src/notes.rs:670:9: warning: used `assert!` to check that a value is empty
crates/itala-vault/src/notes.rs:779:9: warning: used `assert!` to check that a value is empty
crates/itala-search/tests/query.rs:278:9: warning: used `assert!` to check that a value is not empty
crates/itala-graph/tests/mentions.rs:520:5: warning: used `assert!` to check that a value is empty
crates/itala-graph/tests/mentions.rs:525:5: warning: used `assert!` to check that a value is empty
crates/itala-search/tests/text.rs:208:5: warning: used `assert!` to check that a value is empty
crates/itala-search/tests/text.rs:209:5: warning: used `assert!` to check that a value is empty
crates/itala-search/tests/engine.rs:529:5: warning: used `assert!` to check that a value is empty
crates/itala-search/tests/engine.rs:589:9: warning: used `assert!` to check that a value is not empty
crates/itala-search/tests/engine.rs:596:5: warning: used `assert!` to check that a value is not empty
crates/itala-search/tests/integration.rs:24:5: warning: used `assert!` to check that a value is empty
crates/itala-search/tests/integration.rs:188:5: warning: used `assert!` to check that a value is empty
crates/itala-search/tests/index.rs:487:5: warning: used `assert!` to check that a value is empty
crates/itala-search/tests/index.rs:494:5: warning: used `assert!` to check that a value is empty
crates/itala-search/tests/index.rs:531:9: warning: used `assert!` with an equality comparison
crates/itala-wasmtime/tests/conformance.rs:195:5: warning: used `assert!` to check that a value is empty
crates/itala-wasmtime/tests/conformance.rs:225:5: warning: used `assert!` to check that a value is empty
crates/itala-plugin-host/tests/install.rs:114:5: warning: used `assert!` to check that a value is empty
crates/itala-plugin-host/tests/install.rs:212:5: warning: used `assert!` to check that a value is empty
crates/itala-plugin-host/tests/install.rs:229:5: warning: used `assert!` to check that a value is empty
```

Cargo 1.100.0 also warns, without failing the gate, that the workspace
dependencies `comrak` and `notify-debouncer-full` are unused.

### G1.4 Security advisories in the locked dependencies

Not caused by the toolchain: `just deny` reports the same 17 advisories and
the same yanked crate on 1.93.0 and on 1.100.0, against the same
`Cargo.lock`. Bans, licenses and sources pass. Each advisory names a patched
release inside the version range the workspace already uses.

| Crate | Locked | Advisory | Patched in |
|---|---|---|---|
| `wasmtime` | 36.0.20 | RUSTSEC-2026-0566, RUSTSEC-2026-0569, RUSTSEC-2026-0571 | 36.0.21 |
| `wasmtime` | 36.0.20 | RUSTSEC-2026-0633, RUSTSEC-2026-0634, RUSTSEC-2026-0637, RUSTSEC-2026-0638, RUSTSEC-2026-0639, RUSTSEC-2026-0640, RUSTSEC-2026-0642, RUSTSEC-2026-0646, RUSTSEC-2026-0648 | 36.0.24 |
| `serde_json` | 1.0.150 | RUSTSEC-2026-0649, RUSTSEC-2026-0650 | 1.0.157 |
| `serde_json` | 1.0.150 | RUSTSEC-2026-0659 | 1.0.156 |
| `url` | 2.5.8 | RUSTSEC-2026-0592 | 2.5.9 |
| `curve25519-dalek` | 5.0.0 | RUSTSEC-2026-0620 | 5.1.0 |

The advisory texts are in the `just deny` output; for example:

```text
error[vulnerability]: Stack overflow in `Url::origin()` on nested `blob:` URLs
    ├ ID: RUSTSEC-2026-0592
    ├ Solution: Upgrade to >=2.5.9 (try `cargo update -p url`)
error[vulnerability]: Memory corruption when a non-exported module from a component is instantiated
    ├ ID: RUSTSEC-2026-0633
    ├ Solution: Upgrade to >=36.0.24, <37.0.0 OR >=48.0.11, <49.0.0 OR >=50.0.4, <51.0.0 OR >=51.0.1 (try `cargo update -p wasmtime`)
```

The same output has an eighteenth error, for a yanked version rather than
an advisory (`evidence/g1-workspace-just-deny-1.100.0.log`, lines 2803 to
2927; the 1.93.0 run has it too):

```text
error[yanked]: detected yanked crate (try `cargo update -p pin-project-lite`)
    ┌─ ~/src/oss/l1br3/itala/Cargo.lock:176:1
    │
176 │ pin-project-lite 0.2.17 registry+https://github.com/rust-lang/crates.io-index
    │ ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ yanked version
    │
    ├ pin-project-lite v0.2.17
      ...
```

`pin-project-lite` 0.2.17 sits under `tokio`, `tracing`, `futures` and the
rest of the tree, so every build contains it. The scratch app's lock,
resolved by the same cargo, pins 0.2.19 and `cargo deny` does not flag it
(G2.2), so an in-range update exists.

The spike does not change `Cargo.lock`, so these are recorded and left for
the owner.

### G1.5 The scratch app bracket

The scratch app is the kit's crate-level example (crate docs at
<https://docs.rs/gpui-kit/1.0.0/gpui_kit/>): `gpui_kit::application()`,
`gpui_kit::init(cx)` and `gpui_kit::open_window(..)`. Its manifest is

```toml
[package]
name = "itala-gpui-spike"
version = "0.0.0"
edition = "2024"
publish = false

[dependencies]
gpui-kit = "=1.0.0"

# Own workspace root: the spike is deliberately outside the Itala workspace.
[workspace]
```

It declares no `rust-version`, so that cargo reports the kit's own failures
instead of refusing on our behalf. Each toolchain built a copy of the
manifest and sources with no `Cargo.lock`, so every cargo resolved its own
dependency set, into its own target directory. The script is
`$SPIKE/evidence/g1-bracket.sh`.

```text
$ cd $SPIKE/evidence/g1-bracket/<toolchain> && cargo +<toolchain> build --target-dir $SPIKE/target/<toolchain> -j 16
```

| Toolchain | `rustc --version` | Result | Wall | First error |
|---|---|---|---|---|
| 1.93.0 | `rustc 1.93.0 (254b59607 2026-01-19)` | fail, exit 101 | 4 s | dependency `oo7@0.7.3` requires rustc 1.95 |
| 1.95 | `rustc 1.95.0 (59807616e 2026-04-14)` | fail, exit 101 | 25 s | `E0658` in `gpui-macros 0.3.0` |
| 1.98.1 | `rustc 1.98.1 (48a229cea 2026-09-01)` | fail, exit 101 | 24 s | `E0658` in `gpui-macros 0.3.0` |
| 1.99.1 | `rustc 1.99.1 (58cf8f9c3 2026-10-13)` | fail, exit 101 | 22 s | `E0658` in `gpui-macros 0.3.0` |
| 1.100.0 | `rustc 1.100.0 (0ef1bc386 2026-11-09)` | **pass**, exit 0 | 71 s | none |

The first error on 1.99.1, 1.98.1 and 1.95 (1.99.1 shown; the three differ
only in the surrounding compilation progress):

```text
error[E0658]: use of unstable library feature `trim_prefix_suffix`
   --> ~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/gpui-macros-0.3.0/src/derive_inspector_reflection.rs:169:29
    |
169 |             let line = line.trim_prefix(' ');
    |                             ^^^^^^^^^^^
    |
    = note: see issue #142312 <https://github.com/rust-lang/rust/issues/142312> for more information

error: could not compile `gpui-macros` (lib) due to 1 previous error
warning: build failed, waiting for other jobs to finish...
```

The first error on 1.93.0:

```text
error: rustc 1.93.0 is not supported by the following package:
  oo7@0.7.3 requires rustc 1.95
Either upgrade rustc or select compatible dependency versions with
`cargo update <name>@<current-ver> --precise <compatible-ver>`
where `<compatible-ver>` is the latest version supporting rustc 1.93.0
```

The build on 1.100.0, repeated at the scratch root from a clean target
directory:

```text
$ cd $SPIKE && cargo +1.100.0 build -j 16
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 58.54s
# end: 2026-12-16T10:29:16Z exit=0 wall=59s
```

Neither 1.100.0 build printed a warning.

What the bracket establishes:

- **`gpui-macros 0.3.0` is the blocker below 1.100.** It is the official
  `gpui 0.3.0` macro crate, and every kit layer depends on it through
  `gpui`. The rejected call is `str::trim_prefix` with a `char` argument,
  which rustc 1.95 to 1.99.1 report as the unstable feature
  `trim_prefix_suffix`. This agrees with the kit's installation page, which
  names `str::trim_prefix` as the reason for its 1.100 minimum.
- **The kit declares no `rust-version`** in `gpui-kit`, `gpui`, `gpui-macros`,
  `gpui-base`, `gpui-component`, `gpui-kit-assets`, `gpui-pre-macros` or
  `gpui_platform`. Cargo therefore cannot report the minimum early, and a
  user on an older toolchain sees a compile error after about 350 crates
  have built.
- **`oo7 0.7.3` requires rustc 1.95.** It enters through
  `gpui_platform_linux 0.3.0`, so 1.93.0 fails before compiling. Whether an
  older `oo7` would unblock 1.93.0 was not tested, because 1.95 to 1.99.1
  fail in `gpui-macros` regardless.
- **`libwebkit2gtk-4.1-dev` is not needed for the default Linux build.** The
  app built and linked without it; `ldd` on the binary shows `libxkbcommon`,
  `libxkbcommon-x11` and `libxcb-xkb`, and no webkit library.
- **Size.** The debug binary is 853 MB and the 1.100.0 target directory is
  4.9 GB.

### G1.6 What this means for the toolchain decision

This is input for the owner's decision D-1, not a recommendation to bump.

1. The kit needs Rust 1.100.0. Nothing older builds it with default
   features on Linux x86_64.
2. On 1.100.0 the workspace passes `cargo fmt --check`, `just test` and
   `just doc` unchanged. The only toolchain-caused work is 66 clippy findings
   in 8 lints across 7 crates.
3. `just deny` fails on both toolchains for 17 advisories and 1 yanked
   crate. This is separate from the toolchain and is red today.
4. The scratch dependency graph has 804 packages, resolved by cargo 1.100.0
   into a lock file of format version 4.

## G2 Dependency policy

**Question:** does the kit's whole dependency tree pass the workspace's
`deny.toml`, and what else appears once our own crates join it?

**Pass means:** `cargo deny check`, with the workspace's `deny.toml` copied
unchanged, exits 0 on the scratch app.

**Result: red on a short list.** `bans` and `sources` pass: the tree has no
`openssl-sys` and no `chrono`. `licenses` fails on 2 license ids covering 3
crates. `advisories` fails on 5 crates that RustSec flags as unmaintained,
none with an upgrade available. Duplicate versions are warnings under the
current policy. No kit feature leaves any of the 8 crates out. The proposed
exceptions are 2 allow-list entries and 5 advisory ignores; a what-if run
with them leaves the kit-only tree green
([G2.5](#g25-proposed-dispositions-for-d-8)). None is applied. Joined with
our crates, the tree adds the 5 errors of the workspace lock that G1.4
records.

### G2.1 Method

Two trees were checked, each with cargo-deny 0.20.2 and a byte-identical
copy of the workspace `deny.toml` (sha256
`6afcf309387145fd32a80e749de2f7c96507c91de4c819584ad9f034909aeeba` for the
workspace file and both copies).

1. **Kit-only tree:** the scratch app from G1, 804 packages in `Cargo.lock`.
   Command, run in `$SPIKE`: `cargo +1.100.0 deny check`.
2. **Union tree:** a second scratch manifest,
   `$SPIKE/evidence/g2-union/Cargo.toml`, depending on the kit and, by path,
   on six workspace crates: the CLI's dependencies minus graph, plugins and
   wasmtime. Its `Cargo.lock` starts as a copy of the workspace lock (379
   packages), the lock `apps/itala-desktop` would start from; cargo 1.100.0
   resolves it to 850 packages. Command, run in that directory:
   `cargo +1.100.0 deny check`.

The chunk expects `ropey` and `notify` duplicates. Each needs one version
from our crates and one from the kit, so the kit-only tree cannot show them;
the union tree is where they are measured.

The graph covers every target, not only Linux: the output lists macOS-only
and Windows-only crates such as `objc2` and `windows-registry`. That is
read from the output, not from cargo-deny's documentation.

The scratch manifest gained one line in SP-2,
`license = "MIT OR Apache-2.0"`, the expression `[workspace.package]` gives
every workspace member. The G1.5 listing predates it. The first run,
`evidence/g2-deny-check.log`, was made without that line and also reported
the scratch crate itself as unlicensed (log lines 41 to 53). That error was
an artifact of the minimal manifest and is not counted below.

### G2.2 Kit-only tree

```text
$ cd $SPIKE && cargo +1.100.0 deny check    # second run: the scratch manifest now declares license = "MIT OR Apache-2.0"
# cargo-deny: cargo-deny 0.20.2
# start: 2026-12-16T10:46:17Z
error[rejected]: failed to satisfy license requirements
   ┌─ ~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/enum-iterator-2.3.0/Cargo.toml:34:12
   │
34 │ license = "0BSD"
   │            ━━━━
   │            │
   │            rejected: license is not explicitly allowed
   │
   ├ 0BSD - BSD Zero Clause License:
   ├   - OSI approved
   ├ enum-iterator v2.3.0
     └── gpui-component v1.0.0
         └── gpui-kit v1.0.0
             └── itala-gpui-spike v0.0.0
... (the second `error[rejected]` block and duplicate warnings, log lines 25 to 1031)
error[rejected]: failed to satisfy license requirements
   ┌─ ~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/xxhash-rust-0.8.21/Cargo.toml:42:12
   │
42 │ license = "BSL-1.0"
   │            ━━━━━━━
   │            │
   │            rejected: license is not explicitly allowed
   │
   ├ BSL-1.0 - Boost Software License 1.0:
   ├   - OSI approved
   ├   - FSF Free/Libre
   ├ xxhash-rust v0.8.21
     └── notify v9.0.0
         └── gpui-component v1.0.0
             └── gpui-kit v1.0.0
                 └── itala-gpui-spike v0.0.0
... (duplicate warnings and 2 `license-not-encountered` warnings, log lines 1048 to 4857)
error[unmaintained]: paste - no longer maintained
    ┌─ ~/src/oss/l1br3/itala-gpui-spike/Cargo.lock:360:1
    │
360 │ paste 1.0.15 registry+https://github.com/rust-lang/crates.io-index
    │ ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ unmaintained advisory detected
    │
    ├ ID: RUSTSEC-2024-0436
    ├ Advisory: https://rustsec.org/advisories/RUSTSEC-2024-0436
    ├ The creator of the crate `paste` has stated in the [`README.md`](https://github.com/dtolnay/paste/blob/master/README.md)
      that this project is not longer maintained as well as archived the repository

      ## Possible Alternative(s)

      - [`pastey`]: a fork of paste and is aimed to be a drop-in replacement with additional features for paste crate
      - [`with_builtin_macros`]: crate providing a [superset of `paste`'s functionality including general `macro_rules!` eager expansions](https://docs.rs/with_builtin_macros/0.1.0/with_builtin_macros/macro.with_eager_expansions.html)  and `concat!`/`concat_idents!` macros

      [`pastey`]: https://crates.io/crates/pastey
      [`with_builtin_macros`]: https://crates.io/crates/with_builtin_macros
    ├ Announcement: https://github.com/dtolnay/paste
    ├ Solution: No safe upgrade is available!
    ├ paste v1.0.15
      └── gpui-component v1.0.0
          └── gpui-kit v1.0.0
              └── itala-gpui-spike v0.0.0
... (four more `error[unmaintained]` blocks, log lines 4883 to 5090)
advisories FAILED, bans ok, licenses FAILED, sources ok
# end: 2026-12-16T10:46:18Z exit=5 wall=1s
```

| Check | Result | Errors | Warnings |
|---|---|---|---|
| `licenses` | FAILED | 3 `rejected`: `0BSD` for `enum-iterator` 2.3.0 and `enum-iterator-derive` 1.5.0; `BSL-1.0` for `xxhash-rust` 0.8.21 | 2 `license-not-encountered`, for the allow-list entries `CDLA-Permissive-2.0` and `Unicode-DFS-2016`, which this tree does not use |
| `bans` | ok | none: `openssl-sys` and `chrono` are absent | 43 `duplicate` |
| `advisories` | FAILED | 5 `unmaintained` | none |
| `sources` | ok | none | 1 `unmatched-source`: the allowed git source (tree-sitter-markdown) is not in this tree |

**Licenses.**

| Crate | License | Path from the kit |
|---|---|---|
| `enum-iterator` 2.3.0 | `0BSD` | `gpui-component` 1.0.0 |
| `enum-iterator-derive` 1.5.0 | `0BSD` | `enum-iterator` 2.3.0, `gpui-component` 1.0.0 |
| `xxhash-rust` 0.8.21 | `BSL-1.0` | `notify` 9.0.0, `gpui-component` 1.0.0 |

cargo-deny marks both ids as OSI approved and `BSL-1.0` also as FSF
Free/Libre. The `LICENSE` file of `enum-iterator` 2.3.0 is the BSD Zero
Clause License: permission to use, copy, modify and distribute "for any
purpose with or without fee", with nothing asked in return. The `LICENSE`
file of `xxhash-rust` 0.8.21 is the Boost Software License 1.0: the
copyright notices and the license text must travel with source copies, and
copies that exist only as object code are exempt.

`gpui-component` declares `enum-iterator` and `notify` under
`[dependencies]` (`notify` as `version = "9.0.0"`), so all three crates are
present on every platform whenever the kit's `component` feature is on.

**Advisories.** All five are `unmaintained`: RustSec reports that nobody
maintains the crate, not a known vulnerability. Each prints
`Solution: No safe upgrade is available!`.

| Crate | Advisory | Title in the output | Pulled in by |
|---|---|---|---|
| `paste` 1.0.15 | RUSTSEC-2024-0436 | `paste - no longer maintained` | `gpui-component` 1.0.0, on every platform |
| `ttf-parser` 0.25.1 | RUSTSEC-2026-0192 | `` `ttf-parser` is unmaintained `` | `gpui` 0.3.0 itself (`version = "0.25"`), on every platform; also `fontdb` 0.23.0 through `cosmic-text` 0.19.0 |
| `zbus_names` 4.3.5 | RUSTSEC-2026-0371 | `` `zbus_names` is unmaintained `` | `atspi-common` 0.13.0 and `zbus` 5.19.0, Linux builds |
| `zvariant` 5.15.1 | RUSTSEC-2026-0370 | `` `zvariant` is unmaintained `` | `accesskit_atspi_common` 0.19.1, `atspi-common` 0.13.0 and `zbus` 5.19.0, Linux builds |
| `zvariant_derive` 5.15.1 | RUSTSEC-2026-0372 | `` `zvariant_derive` is unmaintained `` | `zvariant` 5.15.1, Linux builds |

The zbus family reaches the tree on Linux only: `accesskit_unix` is an
optional dependency of `gpui_platform_linux` that both of its windowing
features, `wayland` and `x11`, include, and `gpui-base` declares `ashpd`
under `cfg(target_os = "linux")`. The three advisories say the crates were
merged into `zbus` 6.0.0 as modules. The tree also contains `zbus` 6.6.0,
but `accesskit_unix` 0.22.1, `atspi-common` 0.13.0 and `ashpd` 0.13.13 still
depend on `zbus` 5.19.0, which needs them.

Each advisory names a different crate as the way out (`pastey` for `paste`,
`skrifa` for `ttf-parser`, `zbus` 6 for the zbus family), not a patched
release. So the fix belongs to the kit and to the crates between it and
these. The lock cannot drop `ttf-parser`, since `gpui` itself requires
`0.25`; whether newer AccessKit or portal crates would lift the zbus family
was not checked.

### G2.3 Union with the workspace crates

```toml
[package]
name = "itala-gpui-spike-union"
version = "0.0.0"
edition = "2024"
publish = false
license = "MIT OR Apache-2.0"

[dependencies]
gpui-kit = "=1.0.0"
# The workspace crates the desktop shell would use, by path.
itala-kernel = { path = "../../../itala/crates/itala-kernel" }
itala-note = { path = "../../../itala/crates/itala-note" }
itala-search = { path = "../../../itala/crates/itala-search" }
itala-store-files = { path = "../../../itala/crates/itala-store-files" }
itala-vault = { path = "../../../itala/crates/itala-vault" }
itala-vfs-fs = { path = "../../../itala/crates/itala-vfs-fs" }

[workspace]
resolver = "3"
```

```text
$ cd $SPIKE/evidence/g2-union && cargo +1.100.0 deny check    # Cargo.lock seeded from the workspace lock
# cargo-deny: cargo-deny 0.20.2
# start: 2026-12-16T10:46:18Z
...
advisories FAILED, bans ok, licenses FAILED, sources ok
# end: 2026-12-16T10:46:23Z exit=5 wall=5s
```

13 errors: the 8 of G2.2, unchanged, plus 5 that come from the workspace
lock.

| Crate | Error | Workspace lock | Kit's own lock | Update cargo-deny suggests |
|---|---|---|---|---|
| `serde_json` | RUSTSEC-2026-0649, RUSTSEC-2026-0650 (vulnerabilities) | 1.0.150 | 1.0.157 | `cargo update -p serde_json`, to 1.0.157 or later |
| `serde_json` | RUSTSEC-2026-0659 (vulnerability) | 1.0.150 | 1.0.157 | the same, to 1.0.156 or later |
| `url` | RUSTSEC-2026-0592 (vulnerability) | 2.5.8 | 2.5.9 | `cargo update -p url`, to 2.5.9 or later |
| `pin-project-lite` | yanked version | 0.2.17 | 0.2.19 | `cargo update -p pin-project-lite` |

Cargo keeps a locked version whenever it satisfies every requirement, so
the workspace's older pins win over the versions the kit resolves alone.
The kit's requirements accept the patched releases: its own lock contains
them. This is the G1.4 cleanup, not a kit problem. The updates belong in
the workspace lock before `ui-found` FD-3 adds the kit; the spike leaves
`Cargo.lock` untouched. `curve25519-dalek` and `wasmtime` from G1.4 are not
in the union, because the six crates do not reach them.

The union reports the yanked crate like this (the first dependent shown;
`zbus` 5.19.0 and 6.6.0, `reqwest`, `calloop` and others follow):

```text
error[yanked]: detected yanked crate (try `cargo update -p pin-project-lite`)
    ┌─ ~/src/oss/l1br3/itala-gpui-spike/evidence/g2-union/Cargo.lock:387:1
    │
387 │ pin-project-lite 0.2.17 registry+https://github.com/rust-lang/crates.io-index
    │ ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ yanked version
    │
    ├ pin-project-lite v0.2.17
      ...
... (the other dependents of pin-project-lite, log lines 6484 to 6822)
```

### G2.4 Duplicate versions

`multiple-versions = "warn"`, so these are warnings, not errors. The
kit-only tree has 43 groups; the union has 57. The 14 that the union adds:

| Crate | Versions | Direct dependents | Compiled on Linux |
|---|---|---|---|
| `ropey` | 1.6.1 and 2.0.0-beta.1 | `itala-note`; `gpui-base` 1.0.0 and `gpui-component` 1.0.0 | yes |
| `notify` | 8.2.0 and 9.0.0 | `itala-vfs-fs`; `gpui-component` 1.0.0 | yes |
| `serde-saphyr` | 0.0.26 and 1.3.0 | `itala-note` (the workspace pins `=0.0.26`); `rust-i18n-support` 4.2.4, the kit's i18n | yes |
| `granit-parser` | 0.0.2 and 1.3.0 | `serde-saphyr` 0.0.26; `serde-saphyr` 1.3.0 | yes |
| `windows-targets` | 0.52.6 and 0.53.5 | `windows-sys` 0.52.0; `windows-sys` 0.60.2 | no |
| 8 `windows_*` crates, such as `windows_x86_64_msvc` | 0.52.6 and 0.53.1 | `windows-targets` 0.52.6; `windows-targets` 0.53.5 | no |
| `wit-bindgen` | 0.51.0 and 0.57.1 | `wasip3`; `wasip2` | no |

The last column comes from
`cargo +1.100.0 tree --locked --offline -e normal,build -i <crate>@<version>`,
run in the union directory on this host: it prints dependents for the
first four crates and "nothing to print" for the others.

Two of these matter for later tasks. The kit's ropey is a pre-release,
`2.0.0-beta.1`, while the engine's buffer runs on `ropey::Rope` 1.6.1. And
the workspace's `=0.0.26` pin on `serde-saphyr` has no comment next to it in
`Cargo.toml`, so the reason for the pin is not known to the spike.

The 43 groups of the kit-only tree, each version with one direct dependent:

```text
  ashpd: 0.13.13 <- gpui-base 1.0.0; 0.14.3 <- oo7 0.7.3
  base64: 0.22.1 <- reqwest 0.12.28; 0.23.1 <- hyper-util 0.1.22
  bitflags: 1.3.2 <- fluent-uri 0.1.4; 2.13.2 <- ashpd 0.14.3
  font-types: 0.11.3 <- read-fonts 0.37.0; 0.12.7 <- read-fonts 0.41.0
  fontdb: 0.23.0 <- cosmic-text 0.19.0; 0.24.0 <- usvg 0.49.0
  getrandom: 0.2.17 <- ring 0.17.14; 0.3.4 <- gpui 0.3.0; 0.4.4 <- ahash 0.8.17
  harfrust: 0.5.2 <- cosmic-text 0.19.0; 0.12.0 <- usvg 0.49.0
  hashbrown: 0.14.5 <- zed-xim 0.3.0; 0.16.1 <- accesskit_consumer 0.38.0; 0.17.2 <- indexmap 2.15.0
  heck: 0.4.1 <- cbindgen 0.28.0; 0.5.0 <- gpui-macros 0.3.0
  itertools: 0.11.0 <- rust-i18n-support 4.2.4; 0.14.0 <- gpui 0.3.0
  jiff: 0.2.46 <- gpui 0.3.0; 1.1.1 <- gpui-base 1.0.0
  jiff-core: 0.1.8 <- jiff 0.2.46; 1.1.1 <- jiff 1.1.1
  jiff-tzdb: 0.1.10 <- jiff-tzdb-platform 0.1.3; 1.0.0 <- jiff-tzdb-platform 1.0.0
  jiff-tzdb-platform: 0.1.3 <- jiff 0.2.46; 1.0.0 <- jiff 1.1.1
  miniz_oxide: 0.8.9 <- exr 1.74.3; 0.9.1 <- backtrace 0.3.77
  objc2: 0.5.3 <- accesskit_macos 0.26.3; 0.6.5 <- block2 0.6.2
  objc2-app-kit: 0.2.2 <- accesskit_macos 0.26.3; 0.3.2 <- gpui-base 1.0.0
  objc2-foundation: 0.2.2 <- accesskit_macos 0.26.3; 0.3.2 <- gpui-base 1.0.0
  phf: 0.11.3 <- markup5ever 0.12.1; 0.13.1 <- accesskit_atspi_common 0.19.1
  phf_generator: 0.11.3 <- phf_codegen 0.11.3; 0.13.1 <- phf_macros 0.13.1
  phf_shared: 0.11.3 <- phf 0.11.3; 0.13.1 <- phf 0.13.1
  r-efi: 5.3.0 <- getrandom 0.3.4; 7.2.0 <- getrandom 0.4.4
  rand: 0.8.8 <- phf_generator 0.11.3; 0.9.5 <- gpui 0.3.0
  rand_core: 0.6.4 <- rand 0.8.8; 0.9.5 <- rand 0.9.5
  read-fonts: 0.37.0 <- harfrust 0.5.2; 0.41.0 <- harfrust 0.12.0; 0.47.0 <- skrifa 0.50.0
  rustc-hash: 1.1.0 <- naga 31.0.1; 2.1.5 <- cosmic-text 0.19.0
  serde_spanned: 0.6.9 <- toml 0.8.23; 1.1.3 <- toml 1.2.3+spec-1.1.0
  skrifa: 0.40.0 <- cosmic-text 0.19.0; 0.44.0 <- usvg 0.49.0; 0.50.0 <- swash 0.2.11
  spin: 0.9.9 <- flume 0.12.0; 0.10.1 <- gpui 0.3.0
  syn: 2.0.119 <- cbindgen 0.28.0; 3.0.10 <- async-recursion 1.2.0
  thiserror: 1.0.69 <- filedescriptor 0.8.3; 2.0.21 <- gpu-allocator 0.28.0
  thiserror-impl: 1.0.69 <- thiserror 1.0.69; 2.0.21 <- thiserror 2.0.21
  toml: 0.8.23 <- cbindgen 0.28.0; 1.2.3+spec-1.1.0 <- embed-resource 3.0.12
  toml_datetime: 0.6.11 <- toml 0.8.23; 1.1.3+spec-1.1.0 <- toml 1.2.3+spec-1.1.0
  toml_edit: 0.22.27 <- toml 0.8.23; 0.25.21+spec-1.1.0 <- proc-macro-crate 3.5.0
  windows-link: 0.2.1 <- backtrace 0.3.77; 0.101.0 <- windows-registry 0.101.0
  windows-registry: 0.6.1 <- gpui_platform_windows 0.3.0; 0.101.0 <- hyper-util 0.1.22
  windows-result: 0.4.1 <- wgpu-hal 31.0.1; 0.101.0 <- windows-registry 0.101.0
  windows-strings: 0.5.1 <- windows-core 0.62.2; 0.101.0 <- windows-registry 0.101.0
  windows-sys: 0.52.0 <- ring 0.17.14; 0.61.2 <- async-io 2.6.0; 0.101.0 <- async-signal 0.2.15
  winnow: 0.7.15 <- toml_edit 0.22.27; 1.0.5 <- toml 1.2.3+spec-1.1.0
  zbus: 5.19.0 <- accesskit_unix 0.22.1; 6.6.0 <- ashpd 0.14.3
  zbus_macros: 5.19.0 <- zbus 5.19.0; 6.6.0 <- zbus 6.6.0
```

### G2.5 Proposed dispositions for D-8

Proposals only. None is applied: the workspace `deny.toml` and the scratch
copy are unchanged.

| # | Failure | Proposed disposition | If rejected |
|---|---|---|---|
| 1 | `0BSD`: `enum-iterator`, `enum-iterator-derive` | Add `"0BSD"` to `[licenses] allow` | The kit is unusable: `gpui-component` needs `enum-iterator` |
| 2 | `BSL-1.0`: `xxhash-rust` | Add `"BSL-1.0"` to `[licenses] allow` | The kit is unusable: `gpui-component` pins `notify` 9.0.0, which needs `xxhash-rust` |
| 3 | RUSTSEC-2024-0436: `paste` | An entry in `[advisories] ignore` | The kit is unusable until it replaces `paste` |
| 4 | RUSTSEC-2026-0192: `ttf-parser` | An entry in `[advisories] ignore` | The kit is unusable until `gpui` moves off `ttf-parser` 0.25 |
| 5 | RUSTSEC-2026-0370, RUSTSEC-2026-0371, RUSTSEC-2026-0372: `zvariant`, `zbus_names`, `zvariant_derive` | Three entries in `[advisories] ignore` | No Linux build: both windowing features of `gpui_platform_linux` pull these crates in |
| 6 | `serde_json`, `url` and `pin-project-lite` pins | No exception. In-range `cargo update` of the workspace lock, before FD-3 | The vulnerable and yanked versions stay in every build |
| 7 | Duplicate versions | No exception; the policy warns by design | Not applicable |

Items 1 and 2 are permissive licenses: the first asks nothing in return,
the second asks what MIT asks. Items 3 and 4 are unmaintained crates at the
base of the kit, on every platform. Item 5 is the one that needs a
judgment: three unmaintained crates in the Linux screen-reader path, with no
way to keep Linux windows without them. The proposal is to accept all five
ignores and to look at each again at every kit upgrade.

Two follow-ups are recorded for planning, outside D-8: moving `itala-note`
to ropey 2 would end the `ropey` duplicate, and revisiting the
`serde-saphyr` pin would end two more.

The entries above were checked once in a separate copy,
`evidence/g2-whatif-deny.toml`, so that the list is known to be complete.
The difference between the scratch `deny.toml` and that copy:

```diff
@@ -23,6 +23,10 @@
     "Unicode-3.0",
     "Unicode-DFS-2016",
     "CDLA-Permissive-2.0",
+    # 0BSD: enum-iterator, enum-iterator-derive (gpui-component 1.0.0 deps) - OSI-approved.
+    "0BSD",
+    # BSL-1.0: xxhash-rust (notify 9.0.0 dep, via gpui-component 1.0.0) - OSI-approved, FSF Free/Libre.
+    "BSL-1.0",
 ]
 confidence-threshold = 0.93

@@ -36,7 +40,14 @@
 [advisories]
 version = 2
 yanked = "deny"
-ignore = []
+ignore = [
+    # Unmaintained crates inside the gpui-kit 1.0.0 tree, each without an upgrade (spike G2).
+    { id = "RUSTSEC-2024-0436", reason = "paste, dependency of gpui-component" },
+    { id = "RUSTSEC-2026-0192", reason = "ttf-parser 0.25, dependency of gpui 0.3.0" },
+    { id = "RUSTSEC-2026-0370", reason = "zvariant, Linux screen-reader path of gpui_platform_linux" },
+    { id = "RUSTSEC-2026-0371", reason = "zbus_names, Linux screen-reader path of gpui_platform_linux" },
+    { id = "RUSTSEC-2026-0372", reason = "zvariant_derive, Linux screen-reader path of gpui_platform_linux" },
+]

 [sources]
 unknown-registry = "deny"
```

```text
$ cd $SPIKE && cargo +1.100.0 deny --config evidence/g2-whatif-deny.toml check    # what-if config: evidence/g2-whatif-deny.toml
...
advisories ok, bans ok, licenses ok, sources ok
# end: 2026-12-16T10:52:01Z exit=0

$ cd $SPIKE/evidence/g2-union && cargo +1.100.0 deny --config ../g2-whatif-deny.toml check    # what-if config: evidence/g2-whatif-deny.toml
... (5 errors: RUSTSEC-2026-0649, RUSTSEC-2026-0650, RUSTSEC-2026-0592, RUSTSEC-2026-0659, and the yanked pin-project-lite 0.2.17)
advisories FAILED, bans ok, licenses ok, sources ok
# end: 2026-12-16T10:52:02Z exit=1
```

With the copy, the kit-only tree passes all four checks, and the union
keeps exactly the 5 errors of the workspace lock. The duplicate warnings
stay at 43 and 57.

## Not verified here

- **Other platforms.** Every measurement is on Linux x86_64. The kit's
  minimum on macOS and on Windows (MSVC) is not measured here; `ui-platforms`
  carries it.
- **Rust 1.100.x beyond 1.100.0.** Only 1.100.0 was installed and tested.
- **Other kit versions.** Only `gpui-kit = "=1.0.0"` was checked. Whether a
  later kit release drops any crate G2 flags was not looked at.
- **Cost of the duplicate versions.** G2 counts them. What they add to
  compile time and binary size was not measured.

## Sources

- gpui-kit 1.0.0 crate sources from the cargo registry: `Cargo.toml`,
  `README.md`, `src/lib.rs` (crate-level example used for the scratch app).
- `Cargo.toml` of `gpui` 0.3.0, `gpui-base` 1.0.0, `gpui-component` 1.0.0,
  `gpui_platform` 0.3.0 and `gpui_platform_linux` 0.3.0 from the cargo
  registry (dependency and feature tables, read for G2), and the `LICENSE`
  files of `enum-iterator` 2.3.0 and `xxhash-rust` 0.8.21.
- Rust compiler and clippy output pasted above, from the toolchains listed
  in [Environment](#environment).
- `cargo deny` output from the RustSec advisory database as fetched on
  2026-12-16.
