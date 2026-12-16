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
| G2 | Dependency policy | Not run yet | |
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

After every command in G1, `git status --short` was diffed against this
snapshot and the diff was empty.

## G1 Toolchain

**Question:** does the existing workspace stay green on Rust 1.100.x, and
what is the kit's real minimum?

**Pass means:** `RUSTUP_TOOLCHAIN=1.100.0 just ci` exits 0 with no file
changes; the scratch app builds, or fails with the error recorded, on each
installed toolchain.

**Result: red as specified.** `just ci` exits 101 on 1.100.0, for two
independent reasons: clippy 1.100.0 reports 66 findings on the existing code,
and `cargo deny` reports 17 security advisories in the locked dependencies.
The advisory failure also occurs on the pinned 1.93.0, so it is not caused by
the toolchain. `just test` and `just doc` pass on 1.100.0. No file changed.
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

Not caused by the toolchain: `just deny` reports the same 17 advisories on
1.93.0 and on 1.100.0, against the same `Cargo.lock`. Bans, licenses and
sources pass. Each advisory names a patched release inside the version range
the workspace already uses.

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
3. `just deny` fails on both toolchains for 17 advisories. This is separate
   from the toolchain and is red today.
4. The scratch dependency graph has 804 packages, resolved by cargo 1.100.0
   into a lock file of format version 4.

## Not verified here

- **Other platforms.** Every measurement is on Linux x86_64. The kit's
  minimum on macOS and on Windows (MSVC) is not measured here; `ui-platforms`
  carries it.
- **Rust 1.100.x beyond 1.100.0.** Only 1.100.0 was installed and tested.

## Sources

- gpui-kit 1.0.0 crate sources from the cargo registry: `Cargo.toml`,
  `README.md`, `src/lib.rs` (crate-level example used for the scratch app).
- Rust compiler and clippy output pasted above, from the toolchains listed
  in [Environment](#environment).
- `cargo deny` output from the RustSec advisory database as fetched on
  2026-12-16.
