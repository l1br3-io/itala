# M5 dogfooding gate — runbook

> The M5 milestone gate (ROADMAP): install real plugins from a
> locally-hosted **signed index** into a real vault, exercise tool /
> exporter / command / renderer end-to-end, watch a budget-exhausting
> plugin die typed, and confirm capability denial without the grant.
> Expected outputs are what the binary prints; the executed pass record
> lives under Pass criteria.

## 0. Mint and serve the index

The proving plugins double as the catalog's contents. `mint-index`
signs them with fixed **rehearsal keys** (never the itala root pin — a
real index signs with held keys).

```sh
just build-plugins   # committed proving components, if not already built
cargo run -p itala-plugin-host --example mint-index -- \
  crates/itala-wasmtime/tests/fixtures /tmp/itala-index 8765
```

The example prints the vault config verbatim. Serve:

```sh
python3 -m http.server -d /tmp/itala-index 8765 &
```

## 1. Vault + config

```sh
itala init /tmp/df-vault
cat > /tmp/df-vault/.itala/config.toml <<'EOF'
[plugins]
index = "http://127.0.0.1:8765/catalog.json"
root_key = "<root_key hex printed by mint-index>"
EOF
```

Plain `http` is loopback-only by design (the dogfooding hatch);
everywhere else the client refuses non-HTTPS.

## 2. Search and install by name

```sh
itala plugin search --vault /tmp/df-vault word
# word-count  0.1.0  tool
itala plugin install word-count --vault /tmp/df-vault --yes
# publisher fingerprint: …   (the catalog's pin, TOFU-recorded)
itala plugin install export-txt --vault /tmp/df-vault --yes
itala plugin install cmd-outline --vault /tmp/df-vault --yes
itala plugin install render-box --vault /tmp/df-vault --yes
```

`itala plugin list --vault /tmp/df-vault` shows the four, with
`vault.read` granted to `cmd-outline` only.

## 3. The four surfaces

```sh
itala plugin run word-count --vault /tmp/df-vault \
  --input "the dogfooding gate rehearses the whole chain"
# words: 7 …

itala notes create Demo --body "# Title

See [the docs](https://example.com/docs) and [[notes/other|Other]].

## Sub
" --vault /tmp/df-vault
# created: Notes/demo-<ULID>.md (id: <ULID>)   (use that vault-relative path below)

itala export export-txt Notes/demo-<ULID>.md --vault /tmp/df-vault
# stdout is the artifact (Title / See the docs and Other. / Sub);
# the status line goes to stderr

itala plugin exec --vault /tmp/df-vault outline Notes/demo-<ULID>.md
# Title
#   Sub

printf '# Box demo\n\n```box\nhello from the index\n```\n\nplain\n' \
  > /tmp/df-vault/boxnote.md
itala doc render /tmp/df-vault/boxnote.md --vault /tmp/df-vault
# the ```box block renders as the plugin's ASCII frame; everything
# else takes the built-in styling
```

## 4. Capability denial without the grant

`cmd-outline-bare` is the same component published with an empty grant
set — the minting set carries it for exactly this check. Command names
resolve per installed plugin, so swap the pair rather than installing
both:

```sh
itala plugin install cmd-outline-bare --vault /tmp/df-vault --yes
itala plugin uninstall cmd-outline --vault /tmp/df-vault
itala plugin exec --vault /tmp/df-vault outline Notes/demo-<ULID>.md
# outline: denied — capability 'vault.read' denied for plugin 'cmd-outline-bare'
# exit 1 — typed, audited, the CLI survives
```

## 5. Budget-exhausting plugin dies typed

A claimed block too big to frame inside the sandbox budgets:

```sh
python3 -c 'print("```box\n" + "a"*(40*1024*1024) + "\n```\n")' > /tmp/huge.md
itala doc render /tmp/huge.md --vault /tmp/df-vault
# exit 0 — rendering never fails because a plugin did; the block
# degrades to built-in styling and stderr warns:
# warning: renderer for `box` failed (guest exhausted its fuel budget); using built-in styling
```

The adapter's `limits` suite (`crates/itala-wasmtime/tests/limits.rs`)
pins the same typed deaths for the loop and memory-hog guests directly
at the engine boundary.

## Pass criteria

> **Passed 2026-11-07** against the shipped CLI, immediately after the
> review-blocker fixes (row-strict catalog parsing, the transport-gate
> test matrix, the shared consent path, and a default root key that is
> a valid curve point). Every install's registry record carries an
> `index:http://127.0.0.1:8765/…` source; the denial named
> `vault.read` for `cmd-outline-bare` at exit 1 with the CLI intact;
> the 40 MiB box block degraded to built-in styling at exit 0 with the
> fuel-budget warning; the kill-switch produced the typed
> `fetch failed` with nothing written.

- [x] All installs came from the served index; `plugin list` shows the
      records with `index:` sources.
- [x] Tool, exporter, command, and renderer each produced their
      expected output end-to-end.
- [x] The denial is the guest's typed report (names the capability),
      not a crash.
- [x] The budget death is a typed degradation with a warning naming the
      tag and cause.
- [x] (Optional kill-switch check) Stop the server; `itala plugin
      search --vault /tmp/df-vault x` fails typed (`fetch failed`,
      exit 1) with nothing written.
