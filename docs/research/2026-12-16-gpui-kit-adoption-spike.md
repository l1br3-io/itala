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
| G3 | Linux run | Green on this machine's Wayland session: window captured through the compositor, rendered with Mesa's Intel Vulkan driver over `i915`. The kit's dock example differs from the published crate in three places | [G3](#g3-linux-run) |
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
| Graphics drivers | Kernel `i915` for the Intel GPU and `nvidia` 595.104.02 (open kernel module) for the NVIDIA GPU. User space: Mesa 26.1.6 (`mesa-vulkan-drivers`, `libgl1-mesa-dri`, `libgbm1`), libwayland-client 1.26.0, libvulkan 1.3.280. Compositor `cosmic-comp` |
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

After every command in G1 to G3, `git status --short` was diffed against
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

## G3 Linux run

**Question:** does a window with a Dock, a Tree and an Editor open on the
dev session?

**Pass means:** such a window is observed on screen, the session type and
the graphics driver are recorded, and the scratch app builds from a clean
target directory on the toolchain G1 settled on, 1.100.0.

**Result: green on this machine's Wayland session.** The scratch app opens
a window that the compositor lists under the title "Itala spike: G3
workbench". A capture of that window, taken from the compositor, shows the
kit's title bar, a left dock tab "Notes" with the kit Tree, a center tab
"Editor" with the kit Editor, and the kit StatusBar. The app is a Wayland
client and renders with Mesa's Intel Vulkan driver over the `i915` kernel
driver. The clean build on 1.100.0 exits 0 with no warning. The run also
showed that the kit contacts the session bus and the accessibility status
service at startup, and that its own dock example differs from the
published crate in three places
([G3.5](#g35-what-the-run-showed-beyond-the-gate)).

### G3.1 What was built

SP-3 grew the G1 scratch app from one label into the slice's shape, in a
new `$SPIKE/src/workbench.rs`:

- a `DockArea` with the id `"workspace"` and schema version 1;
- a left dock, 260 px wide, holding one tab group with a Tree panel;
- a center tab group holding an Editor panel;
- the kit `TitleBar` on top and the kit `StatusBar` at the bottom, with a
  button that toggles the left dock.

The structure follows the kit's published dock example,
`examples/dock/src/main.rs` at tag v1.0.0 of
<https://github.com/longbridge/gpui-kit>, and the panel pattern of the
kit's own integration test `tests/integration/dock.rs` (gpui-kit 1.0.0).
The example builds its panels through `gpui-component-story`, which is not
published, so the two panels implement the kit's `Panel` traits directly,
as the integration test does. Three parts of the example are left out on
purpose: layout persistence, the right and bottom docks, and its extra
actions.

The scratch manifest gained one dependency, `log = "=0.4.35"`, which was
already in the kit's lock. `Cargo.lock` still resolves 804 packages. The
G1.5 listing predates the `license` line of SP-2 and this one; the current
manifest and both sources are in
[G3.7](#g37-scratch-sources-for-g3).

`main.rs` gained a `log` logger that prints records of level Info and
above to stderr. GPUI's platform and renderer layers report through `log`,
and nothing else in the scratch app installs a logger. The lines quoted in
G3.3 come from it.

The build, from an empty target directory, on 1.100.0:

```text
$ cd $SPIKE && cargo +1.100.0 build -j 16 --target-dir $SPIKE/target/g3-clean-1.100.0
... (compilation progress, log lines 1 to 516) ...
   Compiling gpui_platform v0.3.0
   Compiling gpui-kit v1.0.0
   Compiling itala-gpui-spike v0.0.0 (~/src/oss/l1br3/itala-gpui-spike)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 56.23s

real	0m56.268s
user	8m58.802s
sys	1m1.186s
exit=0
```

### G3.2 How it was run

The chunk's manual step, `cargo run`, was replaced by running the binary
from that build under a script, so that the environment and a trace of the
process are on record.

The shell that ran the script belongs to the agent harness, and it differs
from a desktop launch: it exports `LD_LIBRARY_PATH` into the harness's own
mount, an `XDG_DATA_DIRS` that starts there, `EGL_PLATFORM=wayland`, and a
`PATH` that lists the harness's directories. A first run in that
environment, whose log was discarded, showed the Vulkan loader probing
driver libraries inside the harness mount. Every run quoted below goes
through `$SPIKE/evidence/g3-run.sh`. The script reads each variable from
the desktop session's environment, the one `systemctl --user
show-environment` hands to launched apps, starts the app with `env -i`
under `strace` for 40 seconds, and captures the window meanwhile. It
prints every variable it passes:

```text
$ cd $SPIKE && ./evidence/g3-run.sh $SPIKE/target/g3-clean-1.100.0/debug/itala-gpui-spike g3-run 40 capture
date: 2026-12-16T20:17:13+08:00
host session, from the harness shell: XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=COSMIC DISPLAY=:1 WAYLAND_DISPLAY=wayland-1
binary: ~/src/oss/l1br3/itala-gpui-spike/target/g3-clean-1.100.0/debug/itala-gpui-spike
environment given to the app:
  HOME=~
  USER=jpt
  LOGNAME=jpt
  SHELL=/bin/bash
  PATH=~/.local/bin:~/.cargo/bin:~/.local/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/games:/usr/local/games:/snap/bin:~/.local/share/JetBrains/Toolbox/scripts:~/.local/share/JetBrains/Toolbox/scripts
  LANG=en_US.UTF-8
  TERM=dumb
  XDG_RUNTIME_DIR=/run/user/1000
  WAYLAND_DISPLAY=wayland-1
  DISPLAY=:1
  XDG_SESSION_TYPE=wayland
  XDG_CURRENT_DESKTOP=COSMIC
  DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus
  XDG_DATA_DIRS=~/.local/share/flatpak/exports/share:/var/lib/flatpak/exports/share:/usr/local/share:/usr/share:/var/lib/snapd/desktop
```

### G3.3 Session and graphics driver

Host facts, read by the commands named in the file:

```text
$ cat $SPIKE/evidence/g3-host-facts.txt
## $ uname -r
7.2.15-76070215-generic
## $ lspci -nnk (display controllers)
00:02.0 VGA compatible controller [0300]: Intel Corporation Raptor Lake-S UHD Graphics [8086:a788] (rev 04)
	DeviceName: VGA compatible controller
	Subsystem: CLEVO/KAPOK Computer Raptor Lake-S UHD Graphics [1558:66a6]
	Kernel driver in use: i915
	Kernel modules: i915, xe
--
01:00.0 VGA compatible controller [0300]: NVIDIA Corporation AD106M [GeForce RTX 4070 Max-Q / Mobile] [10de:2860] (rev a1)
	Subsystem: CLEVO/KAPOK Computer AD106M [GeForce RTX 4070 Max-Q / Mobile] [1558:66a6]
	Kernel driver in use: nvidia
	Kernel modules: nvidiafb, nouveau, nova_core, nvidia_drm, nvidia
## $ head -2 /proc/driver/nvidia/version
NVRM version: NVIDIA UNIX Open Kernel Module for x86_64  595.104.02  Release Build  (dvs-builder@U22-I3-H06-02-6)  Thu Sep 17 17:31:15 UTC 2026
GCC version:  gcc version 13.3.0 (Ubuntu 13.3.0-6ubuntu2~24.04.1)
## $ dpkg-query -W (display stack packages)
cosmic-comp 0.1~1796301118~24.04~2127b8b
libgbm1:amd64 26.1.6-1pop0~1787580452~24.04~a5619ea
libgbm1:i386 26.1.6-1pop0~1787580452~24.04~a5619ea
libgl1-mesa-dri:amd64 26.1.6-1pop0~1787580452~24.04~a5619ea
libvulkan1:amd64 1.3.280.0-1pop1~1722439676~24.04~a41a7d6
libwayland-bin 1.26.0-1pop1~1793805592~24.04~1e06939
libwayland-client0:amd64 1.26.0-1pop1~1793805592~24.04~1e06939
libwayland-client0:i386 1.26.0-1pop1~1793805592~24.04~1e06939
mesa-vulkan-drivers:amd64 26.1.6-1pop0~1787580452~24.04~a5619ea
nvidia-driver-595-open 595.104.02-1pop1~1794602632~24.04~a67073e
nvidia-utils-595 595.104.02-1pop1~1794602632~24.04~a67073e
xwayland 2:24.1.13-1pop1~1786712690~24.04~40c27b9
## $ loginctl show-session 3
Id=3
Remote=no
Desktop=COSMIC
Type=wayland
Class=user
State=active
## $ xdpyinfo (XWayland screen)
  dimensions:    1920x1200 pixels (508x317 millimeters)
```

The app's own log names the graphics path. Left out of `g3-run-stderr.log`
below: 25 lines of `zbus` handshake output, one repeated `zbus::proxy`
line, and 5 lines `[INFO] [tracing::span] read_command;` that appear only
beside them (log lines 1 to 4, 6 to 13, 15 to 19, 22, 34 to 39 and 41 to
47). The level in brackets is the record's own.

```text
$ cat $SPIKE/evidence/g3-run-stderr.log    # excerpts
[INFO] [gpui_platform_linux::linux::platform] Compositor GPU hint: vendor=0x8086, device=0xa788 (from dev 226:128)
...
[WARN] [gpui::text_system] failed to load font Font { family: "gpui-kit-font-that-is-not-installed", features: FontFeatures, fallbacks: None, weight: FontWeight(400.0), style: Normal }: requested font family contains no font matching the other parameters: no font found
...
[INFO] [gpui_platform_linux::linux::platform] activate is not implemented on Linux, ignoring the call
[INFO] [itala_gpui_spike::workbench] window size asked for: Size { 1600px × 1200px }
...
[INFO] [zbus::proxy] {}; task_name="org.freedesktop.portal.Settings proxy caching"
[WARN] [gpui::text_system] failed to load font Font { family: ".SystemUIFont", features: FontFeatures, fallbacks: None, weight: FontWeight(400.0), style: Normal }: requested font family contains no font matching the other parameters: no font found
[INFO] [gpui_component::theme::system_font] UI font ".SystemUIFont" resolves to "Ubuntu", naming it on the theme.
[INFO] [gpui_renderer_wgpu::wgpu_context] Found 4 GPU adapter(s):
[INFO] [gpui_renderer_wgpu::wgpu_context]   - Intel(R) Graphics (RPL-S) (vendor=0x8086, device=0xa788, backend=Vulkan, type=IntegratedGpu)
[INFO] [gpui_renderer_wgpu::wgpu_context]   - NVIDIA GeForce RTX 4070 Laptop GPU (vendor=0x10de, device=0x2860, backend=Vulkan, type=DiscreteGpu)
[INFO] [gpui_renderer_wgpu::wgpu_context]   - Mesa Intel(R) Graphics (RPL-S) (vendor=0x8086, device=0x0000, backend=Gl, type=IntegratedGpu)
[INFO] [gpui_renderer_wgpu::wgpu_context]   - llvmpipe (LLVM 20.1.2, 256 bits) (vendor=0x10005, device=0x0000, backend=Vulkan, type=Cpu)
[INFO] [gpui_renderer_wgpu::wgpu_context] Testing adapter: Intel(R) Graphics (RPL-S) (Vulkan)...
[INFO] [gpui_renderer_wgpu::wgpu_context] Selected GPU (passed configuration test): Intel(R) Graphics (RPL-S) (Vulkan)
[INFO] [gpui_renderer_wgpu::wgpu_context] Selected GPU adapter: "Intel(R) Graphics (RPL-S)" (Vulkan)
...
[INFO] [zbus::proxy] {}; task_name="org.a11y.Status proxy caching"
```

What the log and the trace establish:

- **Session.** `loginctl` reports `Type=wayland` and `Desktop=COSMIC` for
  the active local session, which matches `XDG_SESSION_TYPE=wayland` in the
  environment above.
- **Windowing backend.** The trace shows four connections to
  `/run/user/1000/wayland-1` and one to the X11 socket. `xwininfo` lists no
  X11 client named itala on the XWayland display, and the compositor's
  foreign toplevel list holds exactly one toplevel with the app's title
  (G3.4). The window is a Wayland toplevel. `libX11` and `libxcb` are
  mapped all the same: the kit's `x11` feature loads the X11 client
  library into a process that draws no X11 window, and which code makes
  the one X11 connection was not traced.
- **Graphics driver.** The platform layer asks the compositor which GPU it
  renders on and logs `vendor=0x8086, device=0xa788`, the Intel GPU, from
  device 226:128, which is `/dev/dri/renderD128`. The renderer then sorts
  the four adapters it finds so that this GPU comes first
  (`sort_adapters` in `gpui_renderer_wgpu-0.3.0/src/wgpu_context.rs`),
  tests the first one by configuring the surface, and selects it: Intel(R)
  Graphics (RPL-S) on Vulkan. That is Mesa's `libvulkan_intel.so`, the
  driver `intel_icd.json` names, from mesa-vulkan-drivers 26.1.6, over the
  `i915` kernel driver. The NVIDIA adapter, driver 595.104.02, is
  enumerated second and not used. The same sort honours the
  `GPUI_DEVICE_ID` environment variable ahead of the compositor hint; it
  was not exercised.
- **Device nodes.** Both render nodes and the NVIDIA device nodes are
  opened during startup, which is consistent with the enumeration of
  adapters and was not traced further.

The trace holds only `connect` and `openat` calls, so this is all it can
say:

```text
$ bash $SPIKE/evidence/g3-strace-summary.sh $SPIKE/evidence g3-run
$ grep -oE 'sun_path=@?"[^"]+"' g3-run-strace.log | sort | uniq -c
      1 sun_path="/run/dbus/system_bus_socket"
      3 sun_path="/run/user/1000/bus"
      4 sun_path="/run/user/1000/wayland-1"
      1 sun_path=@"/tmp/.X11-unix/X1"
      2 sun_path="/var/run/dbus/system_bus_socket"

$ grep -oE '"/dev/(dri|nvidia)[^"]*"' g3-run-strace.log | sort | uniq -c
     31 "/dev/dri"
      7 "/dev/dri/renderD128"
      6 "/dev/dri/renderD129"
      8 "/dev/nvidia0"
      6 "/dev/nvidiactl"
      1 "/dev/nvidia-modeset"

$ grep -oE '"/usr/share/vulkan/icd\.d/[^"]+"' g3-run-strace.log | sort | uniq -c
      4 "/usr/share/vulkan/icd.d/asahi_icd.json"
      4 "/usr/share/vulkan/icd.d/freedreno_icd.json"
      4 "/usr/share/vulkan/icd.d/gfxstream_vk_icd.json"
      4 "/usr/share/vulkan/icd.d/intel_hasvk_icd.json"
      4 "/usr/share/vulkan/icd.d/intel_icd.json"
      4 "/usr/share/vulkan/icd.d/lvp_icd.json"
      4 "/usr/share/vulkan/icd.d/nouveau_icd.json"
      4 "/usr/share/vulkan/icd.d/nvidia_icd.json"
      4 "/usr/share/vulkan/icd.d/radeon_icd.json"
      4 "/usr/share/vulkan/icd.d/virtio_icd.json"

$ grep -oE '"[^"]*libvulkan_[a-z0-9_]+\.so"' g3-run-strace.log | sort | uniq -c
      1 "/lib/x86_64-linux-gnu/libvulkan_asahi.so"
      1 "/lib/x86_64-linux-gnu/libvulkan_freedreno.so"
      1 "/lib/x86_64-linux-gnu/libvulkan_gfxstream.so"
      1 "/lib/x86_64-linux-gnu/libvulkan_intel_hasvk.so"
      1 "/lib/x86_64-linux-gnu/libvulkan_intel.so"
      1 "/lib/x86_64-linux-gnu/libvulkan_lvp.so"
      1 "/lib/x86_64-linux-gnu/libvulkan_nouveau.so"
      1 "/lib/x86_64-linux-gnu/libvulkan_radeon.so"
      1 "/lib/x86_64-linux-gnu/libvulkan_virtio.so"
      2 "/usr/lib/x86_64-linux-gnu/libvulkan_asahi.so"
      2 "/usr/lib/x86_64-linux-gnu/libvulkan_gfxstream.so"
      2 "/usr/lib/x86_64-linux-gnu/libvulkan_intel_hasvk.so"
      2 "/usr/lib/x86_64-linux-gnu/libvulkan_lvp.so"
      2 "/usr/lib/x86_64-linux-gnu/libvulkan_nouveau.so"
      2 "/usr/lib/x86_64-linux-gnu/libvulkan_virtio.so"

$ grep -c '/tmp/\.mount_' g3-run-strace.log    # paths inside the agent harness's mount
0

$ wc -l g3-run-strace.log
3717 g3-run-strace.log
```

Libraries mapped in the running process, read from `/proc/<pid>/maps` by
the run script 7 seconds after the launch (`g3-run-driver.log`, lines 21
to 38):

```text
      5 libdrm.so.2.134.0
      5 libgallium-26.1.6-1pop0~1787580452~24.04~a5619ea.so
      5 libgbm.so.1.0.0
      7 libGLX_nvidia.so.595.104.02
      8 libnvidia-glcore.so.595.104.02
      5 libvulkan_asahi.so
      5 libvulkan_freedreno.so
      5 libvulkan_gfxstream.so
      5 libvulkan_intel.so
      5 libvulkan_lvp.so
      5 libvulkan_nouveau.so
      5 libvulkan_radeon.so
      5 libvulkan.so.1.3.280
      5 libvulkan_virtio.so
      5 libwayland-client.so.0.26.0
      5 libwayland-server.so.0.26.0
      5 libX11.so.6.4.0
      5 libxcb.so.1.1.0
```

The compositor's registry, read with `$SPIKE/evidence/g3-wayland-globals.py`,
a read-only client that binds nothing. The list is input for later gates:
it has `zwp_text_input_manager_v3`, which an application uses for text
input and G9 depends on, `zwp_input_method_manager_v2` for input methods,
`xdg_wm_dialog_v1`, and the capture protocols used in G3.4. It has no
`wlr-screencopy`. G3 binds none of these.

```text
$ cd $SPIKE && python3 -I evidence/g3-wayland-globals.py
54 cosmic_a11y_manager_v1 version 2
3 cosmic_corner_radius_manager_v1 version 2
55 cosmic_session_lock_layer_manager_v1 version 1
38 ext_background_effect_manager_v1 version 1
41 ext_data_control_manager_v1 version 1
16 ext_foreign_toplevel_image_capture_source_manager_v1 version 1
50 ext_foreign_toplevel_list_v1 version 1
39 ext_idle_notifier_v1 version 2
17 ext_image_copy_capture_manager_v1 version 1
15 ext_output_image_capture_source_manager_v1 version 1
23 ext_session_lock_manager_v1 version 1
52 ext_workspace_manager_v1 version 1
21 org_kde_kwin_server_decoration_manager version 1
1 wl_compositor version 5
4 wl_data_device_manager version 3
60 wl_drm version 2
36 wl_fixes version 1
62 wl_output version 4
63 wl_seat version 9
18 wl_shm version 2
2 wl_subcompositor version 1
34 wp_alpha_modifier_v1 version 1
19 wp_cursor_shape_manager_v1 version 2
57 wp_drm_lease_device_v1 version 1
58 wp_drm_lease_device_v1 version 1
5 wp_fractional_scale_manager_v1 version 1
61 wp_linux_drm_syncobj_manager_v1 version 1
27 wp_pointer_warp_v1 version 1
12 wp_presentation version 2
30 wp_security_context_manager_v1 version 1
35 wp_single_pixel_buffer_manager_v1 version 1
20 wp_viewporter version 1
46 xdg_activation_v1 version 1
44 xdg_wm_base version 7
45 xdg_wm_dialog_v1 version 1
37 zcosmic_keyboard_layout_manager_v1 version 1
9 zcosmic_output_manager_v1 version 3
11 zcosmic_overlap_notify_v1 version 1
49 zcosmic_toplevel_info_v1 version 3
51 zcosmic_toplevel_manager_v1 version 4
14 zcosmic_workspace_image_capture_source_manager_v1 version 1
53 zcosmic_workspace_manager_v2 version 2
42 zwlr_data_control_manager_v1 version 2
43 zwlr_layer_shell_v1 version 5
8 zwlr_output_manager_v1 version 4
10 zwlr_output_power_manager_v1 version 1
40 zwp_idle_inhibit_manager_v1 version 1
31 zwp_input_method_manager_v2 version 1
6 zwp_keyboard_shortcuts_inhibit_manager_v1 version 1
59 zwp_linux_dmabuf_v1 version 6
26 zwp_pointer_constraints_v1 version 1
28 zwp_pointer_gestures_v1 version 3
13 zwp_primary_selection_device_manager_v1 version 1
56 zwp_relative_pointer_manager_v1 version 1
29 zwp_tablet_manager_v2 version 1
32 zwp_text_input_manager_v3 version 1
33 zwp_virtual_keyboard_manager_v1 version 1
22 zxdg_decoration_manager_v1 version 2
47 zxdg_exporter_v2 version 1
48 zxdg_importer_v2 version 1
7 zxdg_output_manager_v1 version 3
```

### G3.4 What the compositor shows for the window

No tool for capturing a Wayland window is installed here (`grim` is
absent). The compositor advertises `ext-image-copy-capture-v1` with
foreign-toplevel sources (registry names 16, 17 and 50 above), so a small
client was written for the spike: `$SPIKE/tools/wayland-shot`, on
`wayland-client 0.31.15` and `wayland-protocols 0.32.13`, the versions
already in the scratch lock. It finds the toplevel by app id or title,
asks the compositor for one frame into a shared-memory buffer, and writes
it as a PPM. It prints how many toplevels exist and how many match, never
another window's title, and records only the one window named on its
command line.

The run script calls it 7 seconds after the launch, then `xwininfo` on the
XWayland display (`g3-run-driver.log`, lines 39 to 99):

```text
--- Wayland capture of the toplevel ---
toplevels listed: 10, matching "Itala spike: G3 workbench": 1
constraints: size 1600x1168, 4 shm formats, 48 dmabuf formats
  shm format Abgr8888
  shm format Xbgr8888
  shm format Abgr2101010
  shm format Xbgr2101010
... (the 48 dma-buf formats, each with its modifiers, log lines 46 to 93) ...
wrote ~/src/oss/l1br3/itala-gpui-spike/evidence/g3-run-wayland-shot.ppm: 1600x1168, Abgr8888
wayland-shot exit: 0
--- X11 clients named itala (XWayland view) ---
none
./evidence/g3-run.sh: line 77: 277518 Killed                  env -i "${run_env[@]}" strace -f -e trace=connect,openat -o "$here/$name-strace.log" timeout -s KILL "$seconds" "$binary" > "$here/$name-stdout.log" 2> "$here/$name-stderr.log"
strace exit: 137
```

The PPM was converted with `convert -strip` and viewed. The picture is
committed beside this note as
`assets/2026-12-16-g3-workbench-window.png` (sha256
`b50821fe778945fcf46c49281f4b1cb0cac9676e191b2a89ede27d9bf46efa44`),
1600x1168 pixels:

![The G3 workbench window, captured from the compositor](assets/2026-12-16-g3-workbench-window.png)

It shows:

- the kit `TitleBar` reading "Itala spike: G3 workbench", with the
  minimize, maximize and close buttons at its right end;
- below it, the left dock: the tab "Notes" with a menu button, and the
  Tree with **Inbox** (Reading list.md, Ideas.md), **Projects** (Itala.md,
  Garden.md) and **Journal**, the items defined in `workbench.rs`;
- the center tab group: the tab "Editor" with a menu button, and the
  Editor with line numbers 1 to 8 and the fixture note, line 1 reading
  `# G3 workbench`;
- at the bottom the `StatusBar`, with the dock toggle button at its left
  end.

All 1,868,800 pixels of the capture have equal red, green and blue values
(244 distinct gray levels), so the picture would look the same with the
byte order of the capture reversed. The order was taken from the protocol
text: `abgr8888` is "[31:0] A:B:G:R 8:8:8:8 little endian"
(`wayland.xml` of `wayland-client 0.31.15`), so the bytes are R, G, B, A.

This is the compositor's copy of the toplevel. It shows what the window
held, not what the monitor showed: whether the window was on top, focused
or torn was not measured.

The layout the kit would persist, printed by the scratch app
(`g3-run-stdout.log`):

```text
DockAreaState {
    version: Some(
        1,
    ),
    center: PanelState {
        panel_name: "StackPanel",
        children: [
            PanelState {
                panel_name: "TabPanel",
                children: [
                    PanelState {
                        panel_name: "Editor",
                        children: [],
                        info: Panel(
                            Null,
                        ),
                    },
                ],
                info: Tabs {
                    active_index: 0,
                },
            },
        ],
        info: Stack {
            sizes: [
                100px,
            ],
            axis: 0,
        },
    },
    left_dock: Some(
        DockState {
            panel: PanelState {
                panel_name: "TabPanel",
                children: [
                    PanelState {
                        panel_name: "Notes",
                        children: [],
                        info: Panel(
                            Null,
                        ),
                    },
                ],
                info: Tabs {
                    active_index: 0,
                },
            },
            placement: Left,
            size: 260px,
            open: true,
        },
    ),
    right_dock: None,
    bottom_dock: None,
}
```

For the gate: `left_dock` holds a tab group with the panel `Notes` (the
Tree), `open: true` and 260 px wide; `center` holds a tab group with the
panel `Editor`; `version` is `Some(1)`.

### G3.5 What the run showed beyond the gate

1. **The example's window sizing does nothing on Wayland.** The example
   clamps the window to 85% of `cx.primary_display()`. On the Wayland
   backend `primary_display` is `None`
   (`gpui_platform_linux-0.3.0/src/linux/wayland/client.rs`); the X11
   backend builds the display from its screen. The log shows the result:
   `window size asked for: Size { 1600px × 1200px }` on a 1920x1200
   display. The compositor delivered a 1600x1168 buffer; the 32 px are not
   accounted for (a panel reserving the top of the screen would fit, but
   that is a guess). A shell that sizes its window against the display has
   to use `cx.displays()`, which lists the outputs on Wayland.
2. **One line of the example does not compile against the published
   crate.** The example reads `display.bounds.size`; in gpui-kit 1.0.0
   from crates.io `bounds` is a method of the `PlatformDisplay` trait, so
   the call has to be `display.bounds().size`. With point 1 and the
   example's unpublished `gpui-component-story` dependency, this example
   matches the kit's repository and differs from the release on crates.io
   in three places. For a fact about the kit, the crate source is the
   reference.
3. **Startup dependencies on the session.** The app connects to the
   session bus and to the system bus, and caches D-Bus proxies named
   `org.freedesktop.portal.Settings` and `org.a11y.Status`. By their
   names, one is the desktop portal's settings and the other the
   accessibility status service. What the kit does without a session bus
   was not tested; G10 measures the accessibility side.
4. **Linux gaps in the platform layer.** `cx.activate(true)` logs "activate
   is not implemented on Linux, ignoring the call".
5. **Fonts.** The kit probes a family named
   "gpui-kit-font-that-is-not-installed" at startup and logs the failure
   at Warn. Its UI font, `.SystemUIFont`, is not installed either, which
   is also logged at Warn; the kit resolves it to "Ubuntu" on this
   machine and says so on the theme.
6. **Two logging facades, and noisy Info output.** The platform and
   renderer layers report through `log`, and so does `zbus` for the kit's
   D-Bus connections: 25 lines of handshake detail and 3 proxy lines in
   this run, all at Info. An app that installs a `log` logger at Info
   sees them unless it filters by target. The kit's component layers
   report mostly through `tracing`, so seeing everything takes both a
   logger and a subscriber.
7. **Window chrome.** As in the example, the window is opened with
   `WindowBackgroundAppearance::Transparent` and
   `WindowDecorations::Client`, and the kit draws its own title bar with
   the window buttons. The compositor also advertises
   `zxdg_decoration_manager_v1`, unused here.
8. **Scale.** The buffer is 1600 px wide for a 1600 px logical request, so
   this window ran at scale 1. Other scale factors were not exercised.
9. **Screenshots by script are possible here.** The toplevel source
   offered four shared-memory formats (`Abgr8888`, `Xbgr8888`,
   `Abgr2101010`, `Xbgr2101010`) and 48 dma-buf formats. Later gates can
   capture windows the same way.
10. **The `Editor` element's module is hidden from rustdoc.**
    `gpui-component-1.0.0/src/input/mod.rs` has `#[doc(hidden)] mod editor;`
    followed by `pub use editor::Editor;`. The type is public all the same
    and is used here as `gpui_kit::component::input::Editor`.

### G3.6 What this means for the adoption decision

This is evidence for the owner's decision, not a recommendation.

1. The three components the shell slice is built from open together in
   one window on Wayland, rendered through Vulkan on the integrated GPU.
2. The shell inherits from the kit a contact with the session bus at
   startup and a query of the accessibility status service. What that
   means without a desktop session is for G5 and G10.
3. On Wayland the shell must size and place its own window.
4. The kit's published examples are a starting point, not a contract; the
   crate source at the pinned version is.
5. Not measured: X11 sessions, scale factors other than 1, several
   monitors, the discrete GPU as renderer, and any interaction with the
   window.

### G3.7 Scratch sources for G3

`$SPIKE/Cargo.toml`:

```toml
[package]
name = "itala-gpui-spike"
version = "0.0.0"
edition = "2024"
publish = false
# Same expression as [workspace.package] in the Itala workspace, so the
# scratch crate is judged the way a real workspace member would be.
license = "MIT OR Apache-2.0"

[dependencies]
gpui-kit = "=1.0.0"
# Already in the kit's lock: this only lets the app read what GPUI logs.
log = "=0.4.35"

# Own workspace root: the spike is deliberately outside the Itala workspace.
[workspace]
```

`$SPIKE/src/main.rs`:

```rust
//! The scratch app's entry point. G1 opened a single label; since G3 it
//! opens the workbench defined in `workbench.rs`.

mod workbench;

/// Prints `log` records of level Info and above to stderr, each with its
/// level, so a run leaves the kit's own startup and error messages in its
/// log. GPUI's platform and renderer layers log through `log`, and nothing
/// else installs a logger in the scratch app.
struct StderrLogger;

static LOGGER: StderrLogger = StderrLogger;

impl log::Log for StderrLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!(
                "[{}] [{}] {}",
                record.level(),
                record.target(),
                record.args()
            );
        }
    }

    fn flush(&self) {}
}

fn main() {
    let _ = log::set_logger(&LOGGER);
    log::set_max_level(log::LevelFilter::Info);

    // `Assets` bundles the icons components draw; without them they render blank.
    let app = gpui_kit::application().with_assets(gpui_kit::assets::Assets);
    app.run(move |cx| {
        workbench::init(cx);
        workbench::open(cx).detach();
    });
}
```

`$SPIKE/src/workbench.rs`:

```rust
//! The G3 workbench: a dock area ("workspace", schema 1) with a tree in the
//! left dock and an editor in the center.
//!
//! Structure and window options follow the kit's published dock example,
//! `examples/dock/src/main.rs` at tag v1.0.0 of
//! https://github.com/longbridge/gpui-kit. That example builds its panels
//! through `gpui-component-story`, which is not published, so the two panels
//! here implement the kit's panel traits the way the kit's own integration
//! test does (`tests/integration/dock.rs`, gpui-kit 1.0.0). The example's
//! layout persistence is left out: G3 asks only that the window open.

use gpui_kit::component::{
    IconName, Root, Sizable as _, TitleBar,
    button::{Button, ButtonVariants as _},
    dock::{
        BasePanel, ClosePanel, DockArea, DockLayout, DockPlacement, DockSkin, Panel, PanelEvent,
        ToggleZoom, panel_handle,
    },
    input::{Editor, EditorState},
    list::ListItem,
    status_bar::StatusBar,
    tree::{Tree, TreeItem, TreeState},
};
use gpui_kit::{
    App, AppContext as _, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _, Render, Styled as _,
    Task, Window, WindowBounds, WindowKind, WindowOptions, div, px, size,
};

/// The id and version of the persisted layout schema, paired as the example's
/// `DockAreaTab` pairs them.
const DOCK_AREA_ID: &str = "workspace";
const DOCK_AREA_VERSION: usize = 1;

const SAMPLE_NOTE: &str = "# G3 workbench\n\
     \n\
     This note is fixture text for the gpui-kit adoption spike.\n\
     \n\
     - The tree in the left dock is the kit Tree.\n\
     - This pane is the kit Editor.\n\
     - The status bar below is the kit StatusBar.\n";

pub fn init(cx: &mut App) {
    gpui_kit::init(cx);

    cx.bind_keys(vec![
        KeyBinding::new("shift-escape", ToggleZoom, None),
        KeyBinding::new("ctrl-w", ClosePanel, None),
    ]);

    cx.activate(true);
}

pub fn open(cx: &mut App) -> Task<()> {
    let mut window_size = size(px(1600.0), px(1200.0));
    // The display is logged because the compositor may give the window another
    // size than the one asked for here.
    if let Some(display) = cx.primary_display() {
        let bounds = display.bounds();
        log::info!("primary display bounds: {bounds:?}");
        window_size.width = window_size.width.min(bounds.size.width * 0.85);
        window_size.height = window_size.height.min(bounds.size.height * 0.85);
    }
    log::info!("window size asked for: {window_size:?}");

    let window_bounds = Bounds::centered(None, window_size, cx);

    cx.spawn(async move |cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(window_bounds)),
            window_min_size: Some(gpui_kit::Size {
                width: px(640.),
                height: px(480.),
            }),
            // On Linux the kit's title bar draws the frame, so the window
            // itself is transparent and client-decorated, as in the example.
            #[cfg(target_os = "linux")]
            window_background: gpui_kit::WindowBackgroundAppearance::Transparent,
            #[cfg(target_os = "linux")]
            window_decorations: Some(gpui_kit::WindowDecorations::Client),
            kind: WindowKind::Normal,
            ..TitleBar::window_options()
        };

        let (window, _) = cx
            .update(|cx| {
                gpui_kit::open_window(options, cx, |window, cx| {
                    cx.new(|cx| Workbench::new(window, cx))
                })
            })
            .await
            .expect("the workbench window opens");
        let window = window.downcast::<Root>().expect("kit window has a Root");

        window
            .update(cx, |_, window, cx| {
                window.activate_window();
                window.set_window_title("Itala spike: G3 workbench");
                // Closing this window ends the app, as in the example.
                cx.on_release(|_, cx| cx.quit()).detach();
            })
            .expect("failed to update window");
    })
}

pub struct Workbench {
    dock_area: Entity<DockArea>,
}

impl Workbench {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (dock_area, _skin) =
            DockSkin::dock_area(DOCK_AREA_ID, Some(DOCK_AREA_VERSION), window, cx);
        // The area keeps its skin alive through the renderer it was built with.

        let tree = cx.new(NoteTree::new);
        let editor = cx.new(|cx| NoteEditor::new(window, cx));

        let left = DockLayout::v_split()
            .child(DockLayout::tabs().panel_view(panel_handle(tree), cx), None);
        let center = DockLayout::tabs().panel_view(panel_handle(editor), cx);

        dock_area.update(cx, |area, cx| {
            area.set_center(center, window, cx);
            area.set_dock(DockPlacement::Left, left, window, cx);
            area.set_dock_size(DockPlacement::Left, px(260.), window, cx);
        });

        // The layout state the kit would persist: printed so a run leaves a
        // record of what the area holds, besides the pixels.
        println!("{}", format!("{:#?}", dock_area.read(cx).dump(cx)));

        Self { dock_area }
    }
}

impl Render for Workbench {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("workbench")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(TitleBar::new().child("Itala spike: G3 workbench"))
            .child(div().flex_1().min_h_0().child(self.dock_area.clone()))
            .child(
                StatusBar::new().left(
                    Button::new("toggle-left-dock")
                        .ghost()
                        .xsmall()
                        .icon(IconName::PanelLeft)
                        .tooltip("Toggle Left Dock")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.dock_area.update(cx, |area, cx| {
                                area.toggle_dock(DockPlacement::Left, window, cx);
                            });
                        })),
                ),
            )
    }
}

/// The tree in the left dock. Its items are fixtures; nothing reads a vault
/// yet.
struct NoteTree {
    tree: Entity<TreeState>,
}

impl NoteTree {
    fn new(cx: &mut Context<Self>) -> Self {
        let items = vec![
            TreeItem::new("inbox", "Inbox")
                .child(TreeItem::new("inbox/reading-list", "Reading list.md"))
                .child(TreeItem::new("inbox/ideas", "Ideas.md"))
                .expanded(true),
            TreeItem::new("projects", "Projects")
                .child(TreeItem::new("projects/itala", "Itala.md"))
                .child(TreeItem::new("projects/garden", "Garden.md"))
                .expanded(true),
            TreeItem::new("journal", "Journal")
                .child(TreeItem::new("journal/2026-12-16", "2026-12-16.md"))
                .child(TreeItem::new("journal/2026-12-15", "2026-12-15.md")),
        ];
        Self {
            tree: cx.new(|cx| TreeState::new(cx).items(items)),
        }
    }
}

impl BasePanel for NoteTree {
    fn panel_name(&self) -> &'static str {
        "Notes"
    }
}

impl Panel for NoteTree {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Notes"
    }
}

impl EventEmitter<PanelEvent> for NoteTree {}

impl Focusable for NoteTree {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.tree.read(cx).focus_handle(cx)
    }
}

impl Render for NoteTree {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(Tree::new(&self.tree, |ix, entry, selected, _, _| {
                ListItem::new(("note", ix))
                    .child(entry.item().label.clone())
                    .selected(selected)
            }))
    }
}

/// The editor in the center tab group, holding fixture text.
struct NoteEditor {
    state: Entity<EditorState>,
}

impl NoteEditor {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            state: cx.new(|cx| EditorState::new(window, cx).default_value(SAMPLE_NOTE)),
        }
    }
}

impl BasePanel for NoteEditor {
    fn panel_name(&self) -> &'static str {
        "Editor"
    }
}

impl Panel for NoteEditor {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Editor"
    }
}

impl EventEmitter<PanelEvent> for NoteEditor {}

impl Focusable for NoteEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.read(cx).focus_handle(cx)
    }
}

impl Render for NoteEditor {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(Editor::new(&self.state).size_full())
    }
}
```

`$SPIKE/evidence/g3-run.sh`:

```bash
#!/usr/bin/env bash
# Launch a spike binary on the desktop session for a few seconds under strace,
# then capture one of its toplevel windows while it is up.
#
# Usage: g3-run.sh <binary> <run-name> [seconds] [capture|nocapture] [window title]
#
# The app gets an explicit environment. The shell that runs this script is the
# agent harness's, which exports LD_LIBRARY_PATH, XDG_DATA_DIRS and
# EGL_PLATFORM of its own and lists its own mount in PATH. Every variable is
# instead read from the desktop session's environment, the one the user
# manager hands to launched apps, and falls back to a plain default. Every
# variable the app receives is printed.
set -u
binary=$1
name=$2
seconds=${3:-15}
mode=${4:-capture}
title=${5:-Itala spike: G3 workbench}
here=$(cd "$(dirname "$0")" && pwd)

session_env() {
  systemctl --user show-environment 2>/dev/null | grep -E "^$1=" | head -n 1 | cut -d= -f2-
}
from_session() {
  value=$(session_env "$1")
  printf '%s' "${value:-${2:-}}"
}

run_env=(
  "HOME=$HOME" "USER=${USER:-}" "LOGNAME=${LOGNAME:-}" "SHELL=${SHELL:-}"
  "PATH=$(from_session PATH /usr/local/bin:/usr/bin:/bin)"
  "LANG=$(from_session LANG C.UTF-8)" "TERM=dumb"
  "XDG_RUNTIME_DIR=$(from_session XDG_RUNTIME_DIR /run/user/$(id -u))"
  "WAYLAND_DISPLAY=$(from_session WAYLAND_DISPLAY)"
  "DISPLAY=$(from_session DISPLAY)"
  "XDG_SESSION_TYPE=$(from_session XDG_SESSION_TYPE)"
  "XDG_CURRENT_DESKTOP=$(from_session XDG_CURRENT_DESKTOP)"
  "DBUS_SESSION_BUS_ADDRESS=$(from_session DBUS_SESSION_BUS_ADDRESS)"
  "XDG_DATA_DIRS=$(from_session XDG_DATA_DIRS /usr/local/share:/usr/share)"
)

{
  echo "date: $(date --iso-8601=seconds)"
  echo "host session, from the harness shell: XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-} XDG_CURRENT_DESKTOP=${XDG_CURRENT_DESKTOP:-} DISPLAY=${DISPLAY:-} WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-}"
  echo "binary: $binary"
  echo "environment given to the app:"
  printf '  %s\n' "${run_env[@]}"
} | tee "$here/$name-env.txt"

# The app is killed after the given seconds; strace exits once its tracee has.
env -i "${run_env[@]}" \
  strace -f -e trace=connect,openat -o "$here/$name-strace.log" \
  timeout -s KILL "$seconds" "$binary" > "$here/$name-stdout.log" 2> "$here/$name-stderr.log" &
launcher=$!
sleep 7

# The binary name is 17 characters, past what pgrep matches without -f.
pid=$(pgrep -n -f "$binary")
echo "app pid: ${pid:-none}"
if [ -n "${pid:-}" ]; then
  echo "--- libraries mapped that name a display server or a GPU stack ---"
  grep -oE 'libwayland-[a-z]+\.so\.[0-9.]+|libX11\.so\.[0-9.]+|libxcb\.so\.[0-9.]+|libvulkan\.so\.[0-9.]+|libvulkan_[a-z]+\.so|libGLX_nvidia\.so\.[0-9.]+|libnvidia-glcore\.so\.[0-9.]+|libgallium[^ ]*|libgbm\.so\.[0-9.]+|libdrm\.so\.[0-9.]+' "/proc/$pid/maps" | sort | uniq -c
fi

if [ "$mode" = nocapture ]; then
  wait "$launcher"
  echo "strace exit: $?"
  exit 0
fi

echo "--- Wayland capture of the toplevel ---"
timeout 25s "$here/../tools/wayland-shot/target/debug/wayland-shot" "$title" "$here/$name-wayland-shot.ppm"
echo "wayland-shot exit: $?"
echo "--- X11 clients named itala (XWayland view) ---"
xwininfo -root -tree 2>/dev/null | grep -i 'itala' || echo "none"

wait "$launcher"
echo "strace exit: $?"
```

`$SPIKE/evidence/g3-strace-summary.sh`:

```bash
#!/usr/bin/env bash
# G3: count the sockets and device nodes in one run's strace log.
#
# Usage: g3-strace-summary.sh <evidence-dir> <run-name>
#
# The run script traces only the connect and openat calls, so this is the
# whole of what the trace can say about the display server and the GPU.
set -u
cd "$1" || exit 1
log="$2-strace.log"

# An abstract socket name is written with @ in place of its leading NUL byte.
echo "\$ grep -oE 'sun_path=@?\"[^\"]+\"' $log | sort | uniq -c"
grep -oE 'sun_path=@?"[^"]+"' "$log" | sort | uniq -c
echo
echo "\$ grep -oE '\"/dev/(dri|nvidia)[^\"]*\"' $log | sort | uniq -c"
grep -oE '"/dev/(dri|nvidia)[^"]*"' "$log" | sort | uniq -c
echo
echo "\$ grep -oE '\"/usr/share/vulkan/icd\.d/[^\"]+\"' $log | sort | uniq -c"
grep -oE '"/usr/share/vulkan/icd\.d/[^"]+"' "$log" | sort | uniq -c
echo
echo "\$ grep -oE '\"[^\"]*libvulkan_[a-z0-9_]+\.so\"' $log | sort | uniq -c"
grep -oE '"[^"]*libvulkan_[a-z0-9_]+\.so"' "$log" | sort | uniq -c
echo
echo "\$ grep -c '/tmp/\.mount_' $log    # paths inside the agent harness's mount"
grep -c '/tmp/\.mount_' "$log"
echo
echo "\$ wc -l $log"
wc -l "$log"
```

`$SPIKE/evidence/g3-wayland-globals.py`:

```python
"""List the globals the running Wayland compositor advertises.

Read-only: connects, binds nothing, rounds the registry once and exits.
ctypes is used against libwayland-client directly; `wl_proxy_get_registry`
is an inline function in the C header, so the registry request goes through
`wl_proxy_marshal_flags` with the library's own exported
`wl_registry_interface`. The listener's second slot (global_remove) is left
null because nothing is bound and the script exits after one roundtrip.
"""
import ctypes

wayland = ctypes.CDLL("libwayland-client.so.0")
wayland.wl_display_connect.argtypes = [ctypes.c_char_p]
wayland.wl_display_connect.restype = ctypes.c_void_p
wayland.wl_proxy_marshal_flags.restype = ctypes.c_void_p
wayland.wl_proxy_marshal_flags.argtypes = [
    ctypes.c_void_p,
    ctypes.c_uint32,
    ctypes.c_void_p,
    ctypes.c_uint32,
    ctypes.c_uint32,
]
wayland.wl_proxy_add_listener.argtypes = [
    ctypes.c_void_p,
    ctypes.POINTER(ctypes.c_void_p),
    ctypes.c_void_p,
]
wayland.wl_display_roundtrip.argtypes = [ctypes.c_void_p]
wayland.wl_display_roundtrip.restype = ctypes.c_int
wayland.wl_display_disconnect.argtypes = [ctypes.c_void_p]
wayland.wl_proxy_get_version.argtypes = [ctypes.c_void_p]
wayland.wl_proxy_get_version.restype = ctypes.c_uint32

globals_seen = []

# void (*global)(void *data, wl_registry *, uint32_t name, const char *interface, uint32_t version)
GLOBAL = ctypes.CFUNCTYPE(
    None, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint32, ctypes.c_char_p, ctypes.c_uint32
)


def on_global(_data, _registry, name, interface, version):
    globals_seen.append((name, interface.decode(), version))


# libwayland keeps the array's address, not a copy, so both it and the
# callback must outlive the dispatch.
on_global_cb = GLOBAL(on_global)
listener = (ctypes.c_void_p * 2)(ctypes.cast(on_global_cb, ctypes.c_void_p), None)

display = wayland.wl_display_connect(None)
assert display, "wl_display_connect failed"
# Mirrors the inline wl_proxy_get_registry in wayland-client-core.h:
# opcode WL_DISPLAY_GET_REGISTRY is 1, the version is the display's, no flags.
registry = wayland.wl_proxy_marshal_flags(
    display,
    1,
    # in_dll places the value at the symbol, so its address is the interface.
    ctypes.addressof(ctypes.c_void_p.in_dll(wayland, "wl_registry_interface")),
    wayland.wl_proxy_get_version(display),
    0,
)
wayland.wl_proxy_add_listener(registry, listener, None)
assert wayland.wl_display_roundtrip(display) >= 0, "roundtrip failed"
wayland.wl_display_disconnect(display)
for name, interface, version in sorted(globals_seen, key=lambda g: g[1]):
    print(name, interface, "version", version)
```

`$SPIKE/tools/wayland-shot/Cargo.toml`:

```toml
[package]
name = "wayland-shot"
version = "0.0.0"
edition = "2024"
publish = false

[dependencies]
# The versions the scratch app's lock already resolved, so this builds offline.
wayland-client = "=0.31.15"
wayland-protocols = { version = "=0.32.13", features = ["client", "staging"] }

# Own workspace root: the tool is evidence plumbing, not part of the spike crate.
[workspace]
```

`$SPIKE/tools/wayland-shot/src/main.rs`:

```rust
//! Capture one toplevel window through ext-image-copy-capture-v1 and write a PPM.
//!
//! This session's compositor offers no wlr-screencopy. It offers the
//! ext-image-copy-capture protocol with a foreign-toplevel source, which also
//! keeps the capture to the one window named on the command line, so nothing
//! else on the desktop is recorded.
//!
//! Usage: wayland-shot <app id, or a title substring> <output.ppm>

use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::os::fd::AsFd as _;
use std::os::unix::io::OwnedFd;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_buffer, wl_registry, wl_shm, wl_shm_pool},
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1::{self, ExtForeignToplevelHandleV1},
    ext_foreign_toplevel_list_v1::{self, ExtForeignToplevelListV1},
};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1,
    ext_image_capture_source_v1::ExtImageCaptureSourceV1,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1::{self, ExtImageCopyCaptureFrameV1},
    ext_image_copy_capture_manager_v1::{self as copy_manager, ExtImageCopyCaptureManagerV1},
    ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
};

const WAIT: Duration = Duration::from_secs(10);

struct Toplevel {
    handle: ExtForeignToplevelHandleV1,
    app_id: Option<String>,
    title: Option<String>,
    closed: bool,
}

#[derive(Default)]
struct State {
    toplevels: Vec<Toplevel>,
    shm_formats: Vec<wl_shm::Format>,
    dmabuf_formats: Vec<(u32, Vec<u64>)>,
    size: Option<(i32, i32)>,
    constraints_done: bool,
    stopped: bool,
    transform: u32,
    ready: bool,
    failed: bool,
}

/// The registry only matters for `registry_queue_init`, which manages it.
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

wayland_client::delegate_noop!(State: ignore ExtImageCaptureSourceV1);
wayland_client::delegate_noop!(State: ignore ExtForeignToplevelImageCaptureSourceManagerV1);
wayland_client::delegate_noop!(State: ignore ExtImageCopyCaptureManagerV1);
wayland_client::delegate_noop!(State: ignore wl_shm::WlShm);
wayland_client::delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
wayland_client::delegate_noop!(State: ignore wl_buffer::WlBuffer);

impl Dispatch<ExtForeignToplevelListV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ExtForeignToplevelListV1,
        event: ext_foreign_toplevel_list_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } = event {
            state.toplevels.push(Toplevel {
                handle: toplevel,
                app_id: None,
                title: None,
                closed: false,
            });
        }
    } // A `toplevel` event creates the handle object as it arrives.
    wayland_client::event_created_child!(State, ExtForeignToplevelListV1, [
        ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ExtForeignToplevelHandleV1, ()> for State {
    fn event(
        state: &mut Self,
        handle: &ExtForeignToplevelHandleV1,
        event: ext_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(entry) = state.toplevels.iter_mut().find(|t| handle == &t.handle) else {
            return;
        };
        match event {
            ext_foreign_toplevel_handle_v1::Event::AppId { app_id } => entry.app_id = Some(app_id),
            ext_foreign_toplevel_handle_v1::Event::Title { title } => entry.title = Some(title),
            ext_foreign_toplevel_handle_v1::Event::Closed => entry.closed = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ExtImageCopyCaptureSessionV1,
        event: ext_image_copy_capture_session_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_image_copy_capture_session_v1::Event::BufferSize { width, height } => {
                state.size = Some((width as i32, height as i32));
            }
            ext_image_copy_capture_session_v1::Event::ShmFormat { format } => {
                if let WEnum::Value(format) = format {
                    state.shm_formats.push(format);
                }
            }
            ext_image_copy_capture_session_v1::Event::DmabufFormat { format, modifiers } => {
                state.dmabuf_formats.push((
                    format,
                    modifiers.chunks_exact(8).map(|m| u64::from_ne_bytes(m.try_into().unwrap())).collect(),
                ));
            }
            ext_image_copy_capture_session_v1::Event::Done => state.constraints_done = true,
            ext_image_copy_capture_session_v1::Event::Stopped => state.stopped = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ExtImageCopyCaptureFrameV1,
        event: ext_image_copy_capture_frame_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_image_copy_capture_frame_v1::Event::Transform { transform } => {
                state.transform = transform.into_result().map_or(u32::MAX, |t| t as u32);
            }
            ext_image_copy_capture_frame_v1::Event::Ready => state.ready = true,
            ext_image_copy_capture_frame_v1::Event::Failed { reason: _ } => state.failed = true,
            _ => {}
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [needle, out] = &args[..] else {
        return Err("usage: wayland-shot <app id or title substring> <output.ppm>".into());
    };

    let conn = Connection::connect_to_env().map_err(|e| format!("connect: {e}"))?;
    let (globals, mut event_queue) =
        registry_queue_init(&conn).map_err(|e| format!("registry: {e}"))?;
    let qh = event_queue.handle();

    // Bound and kept alive to the end: dropping the list stops the enumeration.
    let _list: ExtForeignToplevelListV1 =
        globals.bind(&qh, 1..=1, ()).map_err(|e| e.to_string())?;
    let sources: ExtForeignToplevelImageCaptureSourceManagerV1 =
        globals.bind(&qh, 1..=1, ()).map_err(|e| e.to_string())?;
    let capture: ExtImageCopyCaptureManagerV1 =
        globals.bind(&qh, 1..=1, ()).map_err(|e| e.to_string())?;
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).map_err(|e| e.to_string())?;

    let mut state = State::default();
    event_queue
        .roundtrip(&mut state)
        .map_err(|e| format!("roundtrip: {e}"))?;

    // Only the count is printed: the other windows' titles are not ours to log.
    let toplevels: Vec<Toplevel> = std::mem::take(&mut state.toplevels);
    let open: Vec<&Toplevel> = toplevels.iter().filter(|t| !t.closed).collect();
    let matches: Vec<&Toplevel> = open
        .iter()
        .copied()
        .filter(|t| {
            t.app_id.as_deref() == Some(needle.as_str())
                || t.title
                    .as_deref()
                    .is_some_and(|title| title.contains(needle))
        })
        .collect();
    eprintln!(
        "toplevels listed: {}, matching {needle:?}: {}",
        open.len(),
        matches.len()
    );
    let [toplevel] = matches[..] else {
        return Err("expected exactly one matching toplevel".into());
    };
    let handle = toplevel.handle.clone();
    drop(toplevels);

    let source = sources.create_source(&handle, &qh, ());
    let session = capture.create_session(&source, copy_manager::Options::empty(), &qh, ());
    event_queue
        .roundtrip(&mut state)
        .map_err(|e| format!("roundtrip: {e}"))?;
    if state.stopped {
        return Err("the capture session stopped before its constraints".into());
    }
    if !state.constraints_done {
        return Err("the compositor sent no buffer constraints".into());
    }
    let (width, height) = state.size.ok_or("no buffer size in the constraints")?;
    eprintln!(
        "constraints: size {width}x{height}, {} shm formats, {} dmabuf formats",
        state.shm_formats.len(),
        state.dmabuf_formats.len()
    );
    for format in &state.shm_formats {
        eprintln!("  shm format {format:?}");
    }
    for (format, modifiers) in &state.dmabuf_formats {
        eprintln!(
            "  dmabuf format {format:#06x}: {} modifiers, linear: {}",
            modifiers.len(),
            modifiers.contains(&0)
        );
    }
    // The first format the compositor offers wins, whatever it is, as long as
    // it is one of the 32-bit formats this tool can decode. Per wayland.xml,
    // argb8888 and xrgb8888 are "[31:0] A:R:G:B little endian", so their bytes
    // in memory are B, G, R, A; abgr8888 and xbgr8888 are "[31:0] A:B:G:R
    // little endian", so their bytes are R, G, B, A.
    let format = state
        .shm_formats
        .iter()
        .copied()
        .find(|f| {
            matches!(
                f,
                wl_shm::Format::Argb8888
                    | wl_shm::Format::Xrgb8888
                    | wl_shm::Format::Abgr8888
                    | wl_shm::Format::Xbgr8888
            )
        })
        .ok_or("the compositor offers none of the four 32-bit RGB shm formats")?;
    let bgra = matches!(format, wl_shm::Format::Argb8888 | wl_shm::Format::Xrgb8888);

    let stride = width as usize * 4;
    let size = stride * height as usize;
    // /dev/shm is tmpfs, so an ordinary file there is shared memory.
    let shm_path = format!("/dev/shm/wayland-shot-{}.rgb", std::process::id());
    // Read-write, not `File::create`: a write-only file cannot be mapped with
    // read permission, and the compositor maps the pool read-write.
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&shm_path)
        .map_err(|e| format!("create {shm_path}: {e}"))?;
    file.set_len(size as u64)
        .map_err(|e| format!("size {shm_path}: {e}"))?;
    let fd: OwnedFd = OwnedFd::from(file.try_clone().map_err(|e| e.to_string())?);
    let pool = shm.create_pool(fd.as_fd(), size as i32, &qh, ());
    let buffer = pool.create_buffer(0, width, height, stride as i32, format, &qh, ());

    let frame = session.create_frame(&qh, ());
    frame.attach_buffer(&buffer);
    frame.damage_buffer(0, 0, width, height);
    frame.capture();

    // `dispatch_pending` handles only events already read from the socket, so
    // the wait is a series of roundtrips: each one flushes the requests and
    // returns as soon as the compositor answers the sync request, whether or
    // not it produced the frame.
    let deadline = Instant::now() + WAIT;
    while !state.ready && !state.failed && !state.stopped && Instant::now() < deadline {
        event_queue
            .roundtrip(&mut state)
            .map_err(|e| format!("roundtrip while waiting for the frame: {e}"))?;
        if !state.ready && !state.failed && !state.stopped {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    if state.failed {
        return Err("the compositor failed the frame".into());
    }
    if !state.ready {
        return Err("no frame arrived before the deadline".into());
    }
    if state.transform != 0 {
        return Err(format!(
            "frame transform {} is not handled",
            state.transform
        ));
    }

    let mut pixels = vec![0u8; size];
    use std::os::unix::fs::FileExt as _;
    file.read_exact_at(&mut pixels, 0)
        .map_err(|e| format!("read: {e}"))?;
    drop(frame);
    drop(pool);
    let _ = std::fs::remove_file(&shm_path);

    let mut ppm = File::create(out).map_err(|e| format!("create {out}: {e}"))?;
    write!(ppm, "P6\n{width} {height}\n255\n").map_err(|e| e.to_string())?;
    for px in pixels.chunks_exact(4) {
        let rgb = if bgra {
            [px[2], px[1], px[0]]
        } else {
            [px[0], px[1], px[2]]
        };
        ppm.write_all(&rgb).map_err(|e| e.to_string())?;
    }
    eprintln!("wrote {out}: {width}x{height}, {format:?}");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("wayland-shot: {e}");
            ExitCode::FAILURE
        }
    }
}
```

## Not verified here

- **Other platforms.** Every measurement is on Linux x86_64. The kit's
  minimum on macOS and on Windows (MSVC) is not measured here; `ui-platforms`
  carries it.
- **Rust 1.100.x beyond 1.100.0.** Only 1.100.0 was installed and tested.
- **Other kit versions.** Only `gpui-kit = "=1.0.0"` was checked. Whether a
  later kit release drops any crate G2 flags was not looked at.
- **Cost of the duplicate versions.** G2 counts them. What they add to
  compile time and binary size was not measured.
- **X11 sessions.** G3 ran only on this machine's Wayland session. Whether
  the window opens on an X11 session, or through XWayland with
  `WAYLAND_DISPLAY` unset, was not tested.
- **The physical display.** The G3 picture is the compositor's copy of the
  window. Layer, focus, tearing and what the monitor showed were not
  measured.
- **Interaction, scale, monitors, the discrete GPU.** G3 opened the window
  and captured it. Nothing was typed, dragged, resized or toggled; the
  window ran at scale 1 on one monitor, on the Intel adapter only.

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
- gpui-kit 1.0.0 from the cargo registry, for G3: `examples/dock/src/main.rs`
  at tag v1.0.0 of the kit's repository (a downloaded copy, read only),
  `tests/integration/dock.rs`, `tests/integration/collections.rs` and
  `tests/integration/input/editor.rs`; `gpui-component 1.0.0` `src/dock/panel.rs`,
  `src/dock/mod.rs`, `src/title_bar.rs`, `src/input/mod.rs` and
  `src/input/editor.rs`; `gpui-base 1.0.0` `src/dock/state.rs` and
  `src/dock/dock_area.rs`; `gpui 0.3.0` `src/platform.rs` and `src/app.rs`;
  `gpui_platform_linux 0.3.0` `src/linux/platform.rs`,
  `src/linux/wayland/client.rs` and `src/linux/x11/client.rs`;
  `gpui_renderer_wgpu 0.3.0` `src/wgpu_context.rs`.
- `wayland.xml` and `src/event_queue.rs` of `wayland-client 0.31.15`, and the
  staging protocol XML for `ext-foreign-toplevel-list-v1`,
  `ext-image-capture-source-v1` and `ext-image-copy-capture-v1` in
  `wayland-protocols 0.32.13`.
- The scratch app's own stdout and stderr, the strace log, the compositor's
  registry listing, the window capture and the host facts, each produced by
  a command quoted in G3.
