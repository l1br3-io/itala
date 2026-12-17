# ADR-0010 — Desktop renderer: GPUI via gpui-kit

- **Status:** Accepted
- **Date:** 2026-12-17
- **See also:** [ADR-0008](./0008-pure-rust-platforms-and-mobile-ffi.md)
  (its point 3 left the desktop renderer open),
  [ADR-0009](./0009-tree-sitter-exception.md) (the form of an exception
  with a containment rule),
  [spike findings](../research/2026-12-16-gpui-kit-adoption-spike.md)

## Context

ADR-0008 point 3 left the desktop renderer open, to be decided "at MVP-β
kickoff via editor prototype spikes between **iced** and **GPUI**", with a
Rust-authored webview shell as the recorded fallback. The `ui-spike`
initiative ran that spike for one candidate: `gpui-kit = "=1.0.0"` with
default features, which select the official `gpui = "=0.3.0"` backend. It
answered twelve gates, G1 to G12, on one machine (Linux x86_64, a Wayland
session, hybrid graphics) on 2026-12-16 and 2026-12-17, in a scratch crate
outside the workspace. The run changed no tracked build configuration;
what changed after the owner's decisions is in the note's
[Closing the record](../research/2026-12-16-gpui-kit-adoption-spike.md#closing-the-record).
The [findings note](../research/2026-12-16-gpui-kit-adoption-spike.md) holds
every gate's command and output; what the machine could not exercise is
under [Not verified there](../research/2026-12-16-gpui-kit-adoption-spike.md#not-verified-here)
and is marked green nowhere.

Two limits of the evidence come first. iced was not spiked, so the
comparison ADR-0008 called for is one-sided: this record argues for GPUI
on the kit's own numbers, not against a measured alternative. And every
measurement is from one Linux machine: nothing was run on macOS or on
Windows, on an X11 session, with a real input method, or with a screen
reader.

During the spike the owner asked whether `nsh.dev` could carry the other
platforms, and closed the question the same day in favour of staying with
gpui-kit. NSH was not evaluated.

## Spike findings

Each row links to the gate's section in the findings note, where the
command and its output are.

| Gate | As the record stands | Evidence |
|---|---|---|
| G1 Toolchain | Green since 2026-12-17, after the 66 clippy findings were closed in code with no allowance and the lock was updated in range: `just ci` exits 0 on 1.100.0 with no file changed. The kit's minimum is 1.100.0 exactly. Red as measured on 2026-12-16: 66 clippy findings in existing code, and 17 advisories and 1 yanked crate in the lock, which failed on 1.93.0 too | [G1](../research/2026-12-16-gpui-kit-adoption-spike.md#g1-toolchain), [G1.7](../research/2026-12-16-gpui-kit-adoption-spike.md#g17-closing-g1-on-2026-12-17) |
| G2 Dependency policy | Green since 2026-12-17, with the seven `deny.toml` entries approved (D-8) and applied: the kit's tree passes all four checks, on its own and joined with the workspace's crates. `bans` and `sources` passed before them. Red as measured: 2 license ids and 5 advisories for unmaintained crates | [G2](../research/2026-12-16-gpui-kit-adoption-spike.md#g2-dependency-policy), [G2.6](../research/2026-12-16-gpui-kit-adoption-spike.md#g26-closing-g2-on-2026-12-17) |
| G3 Linux run | Green on this machine's Wayland session, rendered through Mesa's Intel Vulkan driver | [G3](../research/2026-12-16-gpui-kit-adoption-spike.md#g3-linux-run) |
| G4 Editor contract | Green on the kit's test platform: 18 window tests and 6 unit tests keep the engine's text and the kit's equal through typing, programmatic deltas, undo and redo. The kit's own history is the undo stack | [G4](../research/2026-12-16-gpui-kit-adoption-spike.md#g4-editor-contract) |
| G5 Headless tests | Green: the suite runs, and builds from an empty target directory, without a display and offline | [G5](../research/2026-12-16-gpui-kit-adoption-spike.md#g5-headless-tests) |
| G6 Lint posture | Green with no allowance: 29 findings in 12 lints, each closed by an ordinary edit | [G6](../research/2026-12-16-gpui-kit-adoption-spike.md#g6-lint-posture) |
| G7 Threading | Green: a tokio runtime on a thread of its own runs the vault and the answer reaches the foreground, in six headless tests and in a window | [G7](../research/2026-12-16-gpui-kit-adoption-spike.md#g7-threading) |
| G8 Budgets | 149 ms to the first frame warm and 438 ms evicted; a keystroke to `apply` at p50 0.733 ms and p99 2.173 ms on a 10 KB note, inside the design targets; 8.473 ms at a mebibyte; 1.95 s on a start that wakes the discrete GPU. Memory was not measured | [G8](../research/2026-12-16-gpui-kit-adoption-spike.md#g8-budgets) |
| G9 IME | Green on the test platform: the preedit is silent and the commit is one edit, and that edit covers the whole note, about 5 ms on a mebibyte. No real input method was driven | [G9](../research/2026-12-16-gpui-kit-adoption-spike.md#g9-ime) |
| G10 Accessibility tree | Observed from a headless query: the Editor, Tree rows and a Button write role, name and states; seven gaps are listed | [G10](../research/2026-12-16-gpui-kit-adoption-spike.md#g10-accessibility-tree) |
| G11 Native dialogs | Not verified on the desktop's own session, where no answer came in 20 s twice; a stand-in portal returned a folder and `Ok(None)` for a dismissal and a failure alike | [G11](../research/2026-12-16-gpui-kit-adoption-spike.md#g11-native-dialogs) |
| G12 Note round-trip | Measured over the engine's 14 fixtures and 70 probes; the owner's vault was not censused, and the census was skipped by the owner's decision on 2026-12-17 | [G12](../research/2026-12-16-gpui-kit-adoption-spike.md#g12-note-round-trip) |

The spec's rule is that GO needs G1 to G4 and G7 green and no unapproved
dependency exception. At the end of the run G3, G4 and G7 were green, and
G1 and G2 were red on items that were the owner's to approve or work to
do, none of them a failure of the kit on this machine. The owner approved
the items, the work was done on 2026-12-17, and G1, G2, G3, G4 and G7 are
green with no unapproved exception, so the rule is met.

## Decision

Accepted by the owner on 2026-12-17. The go/no-go was given as GO once
G1 and G2 were green, and both were closed the same day.

1. **The desktop shell is authored on GPUI through gpui-kit**, pinned
   exactly: `gpui-kit = "=1.0.0"` with default features, which select
   `gpui = "=0.3.0"`. This takes the GPUI branch of ADR-0008 point 3.
2. **ADR-0008's platform stance stands unchanged**: pure Rust everywhere
   except mobile, native mobile shells through `itala-ffi`, the plugin
   runtime as a port, and the renderer-agnostic render IR, of which the
   shell keeps one concrete renderer.
3. **Containment:** the kit is a dependency of the desktop shell crates
   alone, and no kit type appears in a public API of the kernel, a
   context, the engine or an adapter. The shell reaches the core through
   the ports it already has, on a runtime of its own
   ([G7](../research/2026-12-16-gpui-kit-adoption-spike.md#g7-threading)),
   and keeps the engine's text and the kit's equal through a bridge of
   the shell's own
   ([G4](../research/2026-12-16-gpui-kit-adoption-spike.md#g4-editor-contract)).
4. **The toolchain moves to 1.100.0** (D-1: 1.100.0 everywhere) and the
   workspace accepts seven `deny.toml` exceptions (D-8: all seven), both
   as recorded below. The exceptions are applied; the pin is the first
   task of `ui-found`.

### Toolchain (D-1, decided 2026-12-17: 1.100.0 everywhere)

- **Exact channel:** `1.100.0`, in `rust-toolchain.toml`, with the
  components and targets it names today.
- **Measured minimum:** 1.100.0 exactly. The kit's crate-level example
  builds on 1.100.0 and fails on 1.99.1, 1.98.1, 1.95 and 1.93.0
  ([G1.5](../research/2026-12-16-gpui-kit-adoption-spike.md#g15-the-scratch-app-bracket)).
  Below 1.100 the blocker is `gpui-macros 0.3.0`, which calls
  `str::trim_prefix` with a `char`; on 1.93.0 the build stops earlier,
  because `oo7 0.7.3` requires 1.95. Neither the kit nor `gpui` declares a
  `rust-version`, so an older toolchain fails only after about 350 crates
  have built. Later 1.100.x releases and 1.101 were not installed and not
  tested.
- **`rust-version`:** raised to 1.100.0 with the pin, so that one
  toolchain builds and tests everything. The other way, 1.93.0 kept on the
  crates that do not use the kit and 1.100.0 declared on the shell alone,
  keeps a lower minimum for consumers of the core and was not chosen: it
  has to be checked by a second build on 1.93.0 or it is a claim nobody
  tests.
- **What the bump costs in code:** 66 clippy findings in 8 lints across 7
  crates ([G1.3](../research/2026-12-16-gpui-kit-adoption-spike.md#g13-clippy-11000-findings-on-the-existing-code)),
  closed in code on 2026-12-17 with no allowance, two of them in
  production code ([G1.7](../research/2026-12-16-gpui-kit-adoption-spike.md#g17-closing-g1-on-2026-12-17)).
  They are warnings by default, so none belongs to clippy's correctness
  group, which it denies by default. `just test` and `just doc` passed on
  1.100.0 unchanged.
- **CI implications:**
  - `just ci` is green on 1.100.0 and on 1.93.0 since 2026-12-17: the
    lock was updated in range for 17 advisories and 1 yanked crate
    ([G1.4](../research/2026-12-16-gpui-kit-adoption-spike.md#g14-security-advisories-in-the-locked-dependencies),
    [G1.7](../research/2026-12-16-gpui-kit-adoption-spike.md#g17-closing-g1-on-2026-12-17)),
    and the 66 findings are closed.
  - `.github/workflows/ci.yml` installs `dtolnay/rust-toolchain@stable`.
    By rustup's precedence, `rust-toolchain.toml` outranks the default
    toolchain and yields only to `RUSTUP_TOOLCHAIN` and the `+toolchain`
    shorthand. The spike did not run on the hosted runner. The workflow
    should name the channel in its `toolchain` input when the file
    changes, so that the two cannot drift.
  - The `justfile`'s wasm recipes name their crates: `check-wasm` checks
    `itala-kernel` and `itala-note`, and `build-plugins` the plugin guests,
    both for `wasm32-unknown-unknown`, so they do not reach a shell crate.
    Whether the kit builds for a wasm target was not tried. A build of the
    whole workspace for one, and a target gate on the shell's dependency on
    the kit, stay open for `ui-found`, which adds the shell crate.
  - On Linux the binary links `libxkbcommon`, `libxkbcommon-x11` and
    `libxcb-xkb`, and no webkit library. Which packages a fresh runner
    needs was not established.
  - The kit's graph is 804 packages. The debug binary is large: 853 MB
    for the kit's example alone and 900,940,192 bytes for the scratch
    crate, whose 1.100.0 target directory was 4.9 GB, against a release
    binary of 65,727,968 bytes. The cache and the runner's disk need that
    budget.
  - The shell's tests ran without a display and offline on this machine
    ([G5](../research/2026-12-16-gpui-kit-adoption-spike.md#g5-headless-tests));
    a virtual display is not expected on the runner, and that was not
    tried there.
  - `Cargo.lock` as cargo 1.100.0 resolves it is of format version 4.

### Exceptions and allowances (D-8, decided 2026-12-17: all seven approved)

All seven are approved and applied in the workspace `deny.toml` since
`734c147`, each with its reason and each to be looked at again at every
kit upgrade. With them the kit's tree passes all four checks, on its own
and joined with the workspace's crates
([G2.6](../research/2026-12-16-gpui-kit-adoption-spike.md#g26-closing-g2-on-2026-12-17)).
The what-if run of the spike
([G2.5](../research/2026-12-16-gpui-kit-adoption-spike.md#g25-proposed-dispositions-for-d-8))
had the same entries.

| Failure | Disposition, approved | Had it been rejected |
|---|---|---|
| `0BSD`: `enum-iterator`, `enum-iterator-derive` | Add `"0BSD"` to `[licenses] allow` | The kit is unusable: `gpui-component` needs `enum-iterator` |
| `BSL-1.0`: `xxhash-rust` | Add `"BSL-1.0"` to `[licenses] allow` | The kit is unusable: `gpui-component` pins `notify` 9.0.0 |
| RUSTSEC-2024-0436: `paste` (unmaintained) | An entry in `[advisories] ignore` | The kit is unusable until it replaces `paste` |
| RUSTSEC-2026-0192: `ttf-parser` 0.25 (unmaintained) | An entry in `[advisories] ignore` | The kit is unusable until `gpui` moves off `ttf-parser` 0.25 |
| RUSTSEC-2026-0370, -0371, -0372: `zvariant`, `zbus_names`, `zvariant_derive` (unmaintained) | Three entries in `[advisories] ignore` | No Linux build: both windowing features of `gpui_platform_linux` pull them in |
| Duplicate versions (43 warnings in the kit's tree when measured, 50 on 2026-12-17; 57 with the workspace) | No exception; the policy warns by design | Not applicable |
| Clippy | No allowance: idiomatic kit code drew none under the workspace's lints ([G6](../research/2026-12-16-gpui-kit-adoption-spike.md#g6-lint-posture)) | Not applicable |

The five ignored crates are unmaintained, with no upgrade available.
`paste` and `ttf-parser` sit at the base of the kit on every platform;
`zvariant`, `zbus_names` and `zvariant_derive` are in the Linux
screen-reader path, and both windowing features of `gpui_platform_linux`
pull them in. Each is to be looked at again at every kit upgrade. The
kit's `test-support` feature is a dev-dependency and adds 53 packages to
the development graph alone. The 18 errors that the workspace's own lock
carried at the end of the run (17 advisories and 1 yanked crate,
[G1.4](../research/2026-12-16-gpui-kit-adoption-spike.md#g14-security-advisories-in-the-locked-dependencies)),
of which 5 reached the joined tree, were not an exception and not the
kit's: one in-range `cargo update` closed them on 2026-12-17
([G1.7](../research/2026-12-16-gpui-kit-adoption-spike.md#g17-closing-g1-on-2026-12-17)).

## Consequences

- **Positive:** one language across the product's surfaces, as ADR-0008
  set out, with an editor that keeps the engine's text equal to its own
  through typing, deltas, undo and redo; a test platform that runs the
  shell's tests headless and offline; a first frame inside 150 ms warm and
  a keystroke under a millisecond at the median on a 10 KB note, on this
  machine.
- **Positive:** the core stays free of the kit. The decision is
  reversible where the shell meets the ports, and the render IR keeps the
  recorded fallback within reach.
- **Negative:** the toolchain moves seven minor versions and the minimum
  is exact: a kit upgrade can move it again, and nothing older builds the
  kit with default features.
- **Negative:** five unmaintained crates enter the graph, with no upgrade
  available, and the graph is large.
- **Negative, for the editor's design:** the kit reports an IME commit as
  one edit over the whole note, and the bridge's conversion grows with the
  note (0.080 ms at 10 KB, 7.526 ms at a mebibyte, on the release build).
  Both are costs to carry into `ui-edit`, with a mebibyte as the size at
  which they were measured.
- **Negative, for accessibility:** seven gaps. The application can close
  six of them, three of which the spike showed closed; the seventh, two
  unnamed buttons in the kit's dock tab bar, is the kit's own
  ([G10.6](../research/2026-12-16-gpui-kit-adoption-spike.md#g106-the-gaps-and-who-can-close-them)).
- **Negative:** the evidence is from one machine and one session type.
  macOS, Windows, X11, a real input method and a screen reader are not
  measured, and the desktop's own folder dialog was not answered here.
- **Follow-ups:** the go/no-go, D-1 and D-8 are decided and recorded in
  `SPEC.md`, the 66 clippy findings are closed and the workspace lock
  updated, and `ui-found` starts at FD-1 with the toolchain pin. The
  census of the owner's vault
  ([G12.6](../research/2026-12-16-gpui-kit-adoption-spike.md#g126-the-owners-vault))
  was skipped by the owner's decision, so D-4 is to be decided at
  `ui-edit` ED-0 on the fixtures' record. Carry into `ui-edit` the
  frontmatter findings and the undo design, into `ui-vault` the naming
  rule for D-5, and into `ui-platforms` every line under "Not verified
  here" as a check.
