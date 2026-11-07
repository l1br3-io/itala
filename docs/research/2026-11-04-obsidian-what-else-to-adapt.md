# Research: What else Itala can adapt from Obsidian (beyond editor & search)

- **Date:** 2026-11-04
- **Question:** The editor (CM6) and search sides are already covered by prior notes
  and shipped milestones (M2 Write, M3 Connect, M4 Find). Reverse-engineering the
  shipped Obsidian desktop app with REA tooling — plus the user's real vault config
  and primary-source docs — what *else* is worth adapting, and how does each
  candidate map onto Itala's existing crates and roadmap?
- **Method note:** Two passes, merged. (1) Static binary analysis with the REA MCP
  toolchain: Flatpak Obsidian **1.14.4**, `obsidian.asar` sha256 `146ef847…`
  inventoried + extracted (369 files), grep-level triage over `app.js` (3.9 MB),
  `main.js`, `worker.js`, `sim.js`, `index.html`, `package.json`; nothing executed.
  (2) Web pass against primary sources: obsidian.md/help read verbatim from its
  source repo (obsidianmd/obsidian-help), the full `obsidian.d.ts` (11,539 lines),
  docs.obsidian.md, obsidian.md/changelog, obsidianmd/obsidian-releases, staff
  forum threads — plus the user's live `~/kulapoo/.obsidian` config (config JSONs
  only, never note contents). Every non-trivial claim carries a source; binary
  claims cite the bundle, doc claims cite URLs. Unverifiable items are **[open]**.

## A. What the shipped app actually is (verified in binary)

Target: Flatpak `md.obsidian.Obsidian` — renderer `app.js` self-identifies
`"1.14.4"`; `package.json` pinned `1.14.4`; bootstrap `main.js` reports `1.14.2`.

| Artifact | SHA-256 (prefix) | Role |
|---|---|---|
| `resources/obsidian.asar` | `146ef847…` | The real app: 369 files / 28 dirs |
| `resources/app.asar` | `2b50b52d…` | Flatpak shim (73 KB; `btime`/`get-fonts` native addons) |

Bundle composition (the feature surface in one table):

| File | Size | What it tells us |
|---|---|---|
| `app.js` | 3.9 MB | Entire renderer: core plugins, workspace, graph, canvas, bases, sync client |
| `main.js` | 204 KB | Thin bootstrap — real Electron main is baked into the patched binary (only `vault:open` IPC visible) |
| `worker.js` | 240 KB | **Markdown tokenize + index pipeline as a Web Worker** (marked-derived parser; `tokenize` ×24, `index` ×92) |
| `sim.js` | 17 KB | Graph physics: force simulation + **rbush quadtree** spatial index |
| `lib/pixi.min.js` | — | Graph rendered on GPU via PixiJS |
| `lib/codemirror/*` + `vim.js` | — | CM5 kept only as the *legacy* editor + vim mode |
| `lib/defuddle.full.js` | 750 KB | Reader-mode extraction (web-clipper pipeline) |
| `lib/turndown.js` | — | HTML→Markdown (paste-as-markdown) |
| `lib/scrypt.js` | — | Sync E2EE key derivation (renderer; main uses node `crypto.scrypt`) |
| `lib/mathjax/*`, `i18next.min.js`, `moment.min.js` | — | Math; i18n runtime + per-locale `.txt` catalogs + `mapping.txt`; dates |
| `quicklook.js` | 679 KB | macOS Quick Look preview renderer |
| `starter.js` + `sandbox/` | 461 KB + demo vault | Embedded onboarding vault + sandbox sample notes shipped inside the app |

## B. Feature mechanics (binary string-level + official docs)

1. **File recovery** — core plugin, `defaultOn: true`. Binary: storage is
   **IndexedDB**, store `"backups"` with a `"path"` index; snapshots force-added
   around saves; UI is a snapshot list + **diff view** (`file-recovery-diff`).
   Docs: full snapshots ≥5 min apart, **7-day retention** (both configurable),
   **delta storage** (only changed files), kept **outside the vault** in global
   settings, keyed by absolute path (device-specific).
   https://obsidian.md/help/Plugins/File+recovery
2. **Typed properties** — canonical types: `text`, `list` (`multitext` in
   `types.json`), `number`, `checkbox`, `date`, `datetime`, plus `tags` (exclusive
   to the `tags` property). Type is per property *name*, vault-wide; registry
   persisted as `types.json`; frontmatter position tracked
   (`frontmatterPosition`). Bases goes further: typed property *editors* for
   `tags`, `file`, `folder`, `multitext`, and relational `property`, plus system
   properties `file.name`, `file.path`, `file.ctime`, `file.file` with
   sort/groupBy/filter serialization.
   https://obsidian.md/help/Editing+and+formatting/Properties
3. **Search operators** — `path:`, `file:`, `line:`, `block:`, `tag:`,
   `property:` (doc syntax `[key:value]`), `section:`, `list:`, `task:` plus
   toggles (`match-case`, `showAttachments`, `showExistingOnly`); embeddable
   saved queries via ` ```query ` code blocks.
   https://obsidian.md/help/Plugins/Search
4. **Bases** — `.base` **YAML** files (extension verified in binary; the plugin
   id is "bases"); **Formulas**; filter algebra `==,!=,<,>,<=,>=` (numeric-only
   subset for comparisons); **views**: table, list, cards, kanban, map — layouts
   extensible by plugins; functions library shared by filters+formulas, also
   plugin-extensible; defaults to every file in the vault (no `from:`).
   https://obsidian.md/help/Bases/Bases+syntax
5. **Link metadata** — `metadataCache` (161 refs in binary) maintaining per-file
   `resolvedLinks` / `unresolvedLinks` maps; `getFirstLinkpathDest` /
   `generateMarkdownLink` (shortest-unique-path generation; default of three
   link-generation modes). https://obsidian.md/help/Linking+notes+and+files/Internal+links
6. **Canvas** — `.canvas` files using the open **JSON Canvas** spec
   (jsoncanvas.org); node types `file` / `text` / `link` / `group`; text cards
   convertible to files (and invisible to backlinks until converted).
   https://obsidian.md/help/Plugins/Canvas
7. **Bookmarks** — typed targets: `file`, `folder`, `graph`, `search`,
   `heading`, `block`, `link`; groups; drag-reorder; `bookmarks.json`.
   https://obsidian.md/help/Plugins/Bookmarks
8. **Sync (commercial)** — scrypt-derived E2E keys (binary: renderer
   `window.scrypt` + main-process `crypto.scrypt`), E2EE by default
   (https://obsidian.md/help/Obsidian+Sync/Security+and+privacy), per-file
   version history with diff UI (`sync-history-diff`), selective sync,
   `sync-exclude-folder`.
9. **Trash** — system trash (default) / in-vault `.trash` / permanent; delete
   prompt (`promptDelete`). https://obsidian.md/help/Files+and+folders/Manage+notes
10. **Deep links** — `obsidian://` actions: `open`, `new`, `daily`, `unique`,
    `search`, `choose-vault`, `show-plugin` (binary). Plugins can register more
    (`registerObsidianProtocolHandler`). https://obsidian.md/help/Extending+Obsidian/Obsidian+URI
11. **Hover / preview protocol** — `hover-link` event protocol (15 refs) +
    `page-preview` core plugin; plugins register hover sources
    (`registerHoverLinkSource`). Embeds render with `embed-title`.
12. **Note composer** — `note-composer:merge-file`, `note-composer:split-file`,
    `note-composer:extract-heading` (binary); merges (end/start/new) and
    extraction with automatic link rewriting; template vars `{{content}}`,
    `{{fromTitle}}`. https://obsidian.md/help/Plugins/Note+composer
13. **Workspace** — `workspace.json` auto-persists layout (+ `workspace-mobile.json`);
    the *workspaces* core plugin saves **named** layouts (`workspaces.json`);
    official docs recommend gitignoring both.
14. **Plugin data conventions** — per-plugin `data.json`; vault-level
    `community-plugins.json`, `community-plugin-stats.json`,
    `community-plugin-deprecation.json`, `community-css-themes.json`,
    `versions.json` (plugin → minAppVersion map), `core-plugins.json` +
    `core-plugins-migration.json`; install = manifest.json + main.js + styles.css
    from a GitHub release; no auto-updates. Config folder name itself is
    overridable (profiles). https://docs.obsidian.md/Reference/Manifest ;
    github.com/obsidianmd/obsidian-releases
15. **i18n** — i18next runtime, per-locale `.txt` catalogs (≈40 locales) +
    `mapping.txt`, loaded beside the bundle, not compiled in.
16. **Tool-style handler registry (slash-command/CLI/AI surface)** — binary:
    `registerHandler("property:set", "Set a property on a file", {name: {…},
    value: {…}})` — machine-readable id + description + typed argument specs;
    also `property:remove`, `property:read`. Docs: `registerCliHandler` lets
    plugins extend the **Obsidian CLI** (1.12+: `daily`, `search`, `read`,
    `tasks`, `create --template=`, `tags`, `diff`, `plugin:reload`, `eval` —
    explicitly aimed at agentic tools). https://obsidian.md/help/Extending+Obsidian/Obsidian+CLI

## C. `.obsidian/` interop format map

One small JSON per feature (merge-friendly but the most sync-conflict-prone
files in practice — see §D). Key files and what an Itala importer should do:

| File | Purpose | Import action |
|---|---|---|
| `app.json` | attachmentFolderPath, newFileLocation/newFileFolderPath, alwaysUpdateLinks, userIgnoreFilters, propertiesInDocument, livePreview | **Read** (the four behavioral settings) |
| `types.json` | Property-name → type registry | **Read** — the properties-interop file |
| `bookmarks.json` | `{items:[{type: file\|folder\|graph\|search\|heading\|block, path, title?, ctime}]}` | **Read** |
| `daily-notes.json`, `templates.json`, `graph.json` | Daily-notes folder/format/template; template folder; graph filters/colorGroups/forces/viewport | **Read** |
| `core-plugins.json` (30 keys = full core-plugin census) | Which core features are on | Read as feature-usage manifest |
| `community-plugins.json` + `plugins/*/manifest.json` | Enabled community plugins + metadata | Signal only |
| `hotkeys.json` | Command-id → binding; ids are `plugin-id:command-id` | Namespace scheme worth copying |
| `workspace.json`, `workspaces.json` | Layout (contains file paths; volatile) | **Skip** |
| `appearance.json`, `themes/`, `snippets/` | Theme + CSS customization surface | Later (Theme plugin type) |

Link-resolution interop facts: bare `[[Name]]` resolves by filename vault-wide
(path only to disambiguate); generation modes are shortest-unique-path (default) /
relative / absolute; block ids `^id` (`[A-Za-z0-9-]`); `[[##h]]` / `[[^b]]`
heading/block search; aliases feed unlinked mentions; frontmatter links must be
quoted (`link: "[[Note]]"`). Folder-notes are **not** core — plugin convention
only **[open]**. 1.14+ can open single Markdown files outside any vault.

## D. Usage signal from the user's real vault (`~/kulapoo/.obsidian`)

- **Core plugins on (19):** file-explorer, global-search, switcher, graph,
  backlink, **canvas**, outgoing-link, tag-pane, properties, page-preview,
  daily-notes, command-palette, editor-status, bookmarks, markdown-importer,
  outline, word-count, workspaces, file-recovery.
  **Off (11):** core templates (replaced by **Templater**), note-composer,
  slash-command, zk-prefixer (though configured! `YYYYMMDDHHmmss-` prefix),
  random-note, slides, audio-recorder, publish, sync, webviewer, footnotes,
  bases (newest flagship — likely just not adopted yet).
- **Community plugins (11 enabled):** cmdr, **dataview**, templater-obsidian,
  settings-search, excalidraw, tag-wrangler, hover-editor, importer,
  mermaid-popup, pdf-plus, style-settings.
- **Properties actively used** (`types.json`): aliases/cssclasses/tags, several
  datetime props (birthDate, schedule, startDate/endDate), ordinal (number),
  contact-style multitext props, ~20 excalidraw-* — plugin-defined types
  accumulate in the shared vault registry.
- **Hotkeys:** quick switcher → Mod+P, command palette → Mod+Shift+P,
  Templater new-note-from-template → Mod+N. Mobile actively used
  (`workspace-mobile.json`, customized mobile toolbar, pull action = palette).
- **Sync pain, observed:** 18+ `*.sync-conflict-YYYYMMDD-HHMMSS-*.json` files
  (Syncthing convention) all over `.obsidian/`. Volatile app state + folder-sync
  tools collide constantly.

Signal reading: this user lives in **backlink/graph/outline/daily-notes/
canvas/properties/bookmarks**, wants **programmable templates** (Templater) and
**queryable notes** (dataview — which Bases replaces), cares about hover/preview
navigation, PDF annotation, tagging discipline, and migration paths (importer);
does not pay for Sync/Publish and their sync tool fights the config dir. Mobile
matters.

## E. Delta vs Itala (ARCHITECTURE.md / ROADMAP.md / code)

| Obsidian capability | Itala today | Verdict |
|---|---|---|
| Backlinks + unlinked mentions | `itala-graph` (M3) | ✅ shipped (alias-driven mentions need aliases support) |
| Global search + quick switcher | `itala-search` (M4): phrases/prefixes/field filters, BM25, fuzzy quick-open | ✅ shipped; parity check for `tag:`/`property:` grammars |
| File recovery | `history` port + snapshot-on-save (M1); CLI `history {list,show,restore}` (F10) | ◑ missing **diff**, retention policy, delta storage; storage-location decision (in-vault vs global) worth an explicit call |
| Trash | `delete_note` → hard `Vfs::remove` (`crates/itala-vault/src/notes.rs`) | ❌ gap |
| Typed properties | YAML frontmatter parsed; no type registry/validation | ❌ gap (feeds `property:` search, future views, import) |
| Bookmarks / outline / tags-pane | indexes exist (M2 headings, M4 tags); no surfaces | ❌ gap (cheap) |
| Daily notes + templates | nothing | ❌ gap (trivial over existing primitives) |
| Note composer (merge/extract/split) | nothing — but `LinkOccurrenceLookup` + move-rewrite machinery (M1/M3) is exactly what it needs | ❌ high-leverage gap |
| Embeds | M2 parses embeds; asset/PDF/query embed rendering absent | ◑ renderer work |
| Canvas | future direction per ROADMAP | ⏳ JSON Canvas is an open spec — read/view interop cheap now |
| Bases | nothing (maps to Studio/future) | ⏳ model recorded §B.4; user runs dataview (its replacement) |
| Sync | future direction; CRDT deferred by design | ⏳ E2EE-default + version-history spec is the bar |
| Hover preview / embeds | MVP-β editor scope | ⏳ `hover-link` protocol worth copying as plugin API |
| Workspace persistence | nothing (CLI-first) | ⏳ MVP-β input |
| Deep links / CLI automation | `itala-cli` exists; no `itala://` scheme | ◑ Obsidian's 1.12 CLI + `eval` validates Itala's CLI-first bet; add URI scheme later |
| `.obsidian` import | nothing | ❌ migration path; user runs Importer themselves |
| Plugin security | M5 target: WASM + capabilities | ✅ differentiator — Obsidian officially documents it "cannot reliably restrict plugins" (https://obsidian.md/help/Extending+Obsidian/Plugin+security) |

## F. Ranked adaptation candidates (merged binary + docs + user signal)

Sizing: S ≤ days, M ≤ a milestone chunk, L/XL = own effort.

1. **Trash semantics** (system trash / `.trash` / permanent + delete prompt).
   Pure `itala-vault`/VFS work; migrants' baseline expectation. *(gap, S)*
2. **Recovery parity: `history diff` + retention/delta policy.** Storage and
   list/show/restore already ship; add snapshot↔snapshot / snapshot↔current diff,
   a retention window, delta-only snapshots, and an explicit decision on
   recovery-store location (Obsidian deliberately keeps it *outside* the vault).
   *(S–M)*
3. **Daily notes + minimal core templates** (`{{title}}`, `{{date}}`, `{{time}}`,
   folder + date-format config incl. subfolder patterns). The user's most-used
   workflow; scope-box now, Templater-class power belongs to Studio tools. *(gap, S)*
4. **Note composer (merge/extract/split with link rewriting).** The hard part —
   occurrence lookup + rewrite — already shipped for moves (M1/M3); reuse the
   property tests. Obsidian's most-beloved structural-editing feature. *(gap, M)*
5. **Typed property registry** (`types.json` analog; advisory validation only —
   Obsidian doesn't hard-validate either). Unlocks property-search UX, future
   views, and import fidelity. *(gap, S–M)*
6. **Cheap panes over existing indexes: outline, tags-with-counts, bookmarks.**
   Bookmarks' typed target set (incl. saved searches, headings, blocks) is the
   data model to copy; CLI subcommands can land before any UI. *(S each)*
7. **One command registry, many surfaces** (palette/slash/hotkeys/URI/CLI —
   Obsidian's single most reusable architectural pattern; `plugin-id:command-id`
   namespacing) **+ `itala://` scheme** mirroring the proven actions
   (`open`, `new`, `daily`, `search`). *(M, mostly shell UX; registry design now)*
8. **Hover-link protocol + tool-handler registry as plugin-API shapes, decided
   before code.** `registerHoverLinkSource` and Obsidian's new
   `registerHandler(id, description, typed-args)` / `registerCliHandler` are the
   seams Itala's M5 command surface and Studio "plugin-as-tool" direction should
   adopt from day one. *(design input, zero code now)*
9. **`.obsidian` importer** (per §C table): notes + attachments + the six
   read-worthy config files; the user's own vault is the test case. Proves the
   M5 plugin contract on a real workload. *(M)*
10. **Embed rendering parity** (image sizing `|640x480`, PDF `#page=N`, and
    ` ```query ` search-embeds that showcase M4). *(M)*
11. **Canvas: JSON Canvas read-interop first.** Open spec; a viewer/link
    extractor makes Obsidian vaults fully legible to Itala without building an
    editor; board editing stays post-launch per ROADMAP. *(viewer M, editor XL)*
12. **Bases-like table views over properties** — table + filter/sort/group first,
    formulas later, **plugin-extensible layouts/functions from day one** (as
    Obsidian did). The user's dataview usage says the demand is real.
    *(L, post-launch candidate; record now)*
13. **Graph: data-first, local-graph first.** Community evidence shows
    full-vault graph rendering dies first at scale; M3 data is ready, so ship
    local-graph-with-depth before any global render, filters first-class.
    *(M–L, MVP-β)*
14. **Sync (opt-in plugin, E2EE-by-default + version history)** — read Obsidian's
    spec when this starts; correctly sequenced last. *(XL)*

Explicitly **not** recommended: Publish (static-site Exporter plugin instead),
Web viewer, Web Clipper (separate tool writing into the vault), core AI
(Obsidian's only documented AI is clipper-side Interpreter — matches Itala's
VISION stance), the CM5 legacy editor, Sync/Publish reimplementations now.

## G. Performance & security evidence (for design targets)

1. **Metadata cache is the core perf structure** — persisted (IndexedDB),
   incremental, user-rebuildable; official docs tie it to "a fast experience".
   Matches Itala's rebuildable-derived-state split (ADR-0004).
2. **Persistence cost is real:** staff-documented mobile incident — IndexedDB
   cache persistence failing past ~9.8k notes on Android → ~40-min reindexes at
   98k files (fixed 1.8.8; "no browsers support readwriteflush"); ~1k files ≈ 7 s
   reindex. https://forum.obsidian.md/t/88470 — Itala's JSON-on-Vfs stores should
   be benchmarked at 10k+ notes and journaled incrementally, not rewritten
   wholesale (the M4 discard-and-rederive stance is right; keep writes bounded).
3. **Large-vault lag is the recurring changelog theme** (1.14 "input lag in
   large vaults"; 1.15.1 startup paint, Reading mode, search relevance sort +
   large result sets) — validates Itala's explicit perf budgets (ARCHITECTURE §8).
4. **No Markdown-inside-HTML rendering**, officially a deliberate perf/complexity
   choice — the same call Itala's parser should make explicitly.
5. **Obsidian indexes markdown in a Worker and renders the graph via quadtree +
   GPU** (binary §A) — when the desktop shell lands: index maintenance off the UI
   thread, spatial-index culling for graph draw.
6. **Security posture gap Obsidian documents about itself:** "cannot reliably
   restrict plugins to specific permissions"; Restricted Mode is the only
   barrier. Itala's WASM + capability design (M5, ADR-0005) is a genuine
   differentiator — keep it.

## H. Open questions

- Exact `workspace.json` leaf/tab schema — inspect the live file before MVP-β
  layout design (not read this pass; contains file paths). **[open]**
- Full JSON Canvas edge/portal details — pull a real `.canvas` file from the
  user's vault when the whiteboard effort starts (content not read this pass).
  **[open]**
- Whether Obsidian's `property:` *search* grammar supports comparisons (Bases
  filters demonstrably do). Settled when typed-property search is specced.
  **[partial — §B.4]**
- Official max-vault-size statement — none exists; community evidence only.
  **[open]**

## Sources

- Binary (static, primary): `obsidian.asar` sha256 `146ef8470d8c…`, `app.asar`
  sha256 `2b50b52ddab2…` — Flatpak `md.obsidian.Obsidian/x86_64/stable`
  (Obsidian 1.14.4). REA inventory/extract; grep triage over `app.js`, `main.js`,
  `worker.js`, `sim.js`, `index.html`, `package.json`.
- Live vault config: `~/kulapoo/.obsidian/*` (config JSONs + plugin manifests
  only; no note contents).
- Docs (primary): obsidian.md/help (via github.com/obsidianmd/obsidian-help
  `en/`, sparse clone 2026-11-04); docs.obsidian.md (Manifest reference, plugin
  anatomy); github.com/obsidianmd/obsidian-api (`obsidian.d.ts`, `canvas.d.ts`,
  11,539 lines); github.com/obsidianmd/obsidian-releases; obsidian.md/changelog
  (read 2026-11-04, through 1.15.1); forum.obsidian.md staff threads
  (t/88470 mobile cache persistence; t/106287 graph scale).
- Project baseline: `docs/ROADMAP.md`, `docs/ARCHITECTURE.md`, `docs/VISION.md`,
  `docs/adrs/`, `apps/itala-cli/src/main.rs`, `crates/itala-vault/src/notes.rs`.
- Prior notes: `2026-11-01-obsidian-style-editor-in-rust.md`,
  `2026-11-01-pure-rust-feasibility.md`.

## Appendix: plugin-API capability groups (the shape to model `itala-plugin-api` on)

From `obsidian.d.ts` (8 groups, each mapped to its Itala analog):

1. **Commands** — `addCommand {id, name, icon, mobileOnly, repeatable,
   callback|checkCallback|editorCallback}`; one registry consumed by palette,
   hotkeys, mobile toolbar, slash commands, URI, CLI. *Itala: M5 Command type —
   one registry, many surfaces (§F.7).*
2. **UI surfaces** — ribbon icons, status bar, Modals +
   `SuggestModal`/`FuzzySuggestModal`, Notices, Menus, settings tabs + declarative
   `SettingDefinition` family, component kit. *Itala: desktop-shell extension
   contract, post-MVP.*
3. **Views & workspace** — `registerView(type, factory)` +
   `registerExtensions(exts, viewType)` (**file-type ownership**);
   leaves/splits/tabs; ViewState serialization; workspace events. *Itala:
   view-type registry = the MVP-β shell's extension seam.*
4. **Vault file access** — CRUD + `cachedRead`, `trash(file, system)`,
   `process`; create/modify/delete/rename events; `DataAdapter` with
   FileSystemAdapter (desktop) + CapacitorAdapter (mobile). *Itala: kernel Vfs
   port already; add `trash` per §F.1.*
5. **Metadata cache / links** — `getFileCache` (frontmatter, tags, headings,
   sections, links, embeds, listItems, blockCache, footnotes);
   `resolvedLinks`/`unresolvedLinks`; resolve/resolved/changed events;
   `getFirstLinkpathDest`. *Itala: expose M3 graph + M2 extraction as a
   first-class plugin-visible query surface.*
6. **Editor extensions** — `registerEditorExtension` (CM6), EditorSuggest
   autocomplete, `registerMarkdownPostProcessor` /
   `registerMarkdownCodeBlockProcessor` (**the proven render-time extension
   seam** — ```query ``` embeds ride it), `registerHoverLinkSource`. *Itala:
   editor contracts are future plugin types; decide the post-processor seam
   early (§F.8).*
7. **Platform/protocol integration** — `registerObsidianProtocolHandler`,
   `registerCliHandler`, requestUrl, `SecretStorage`, `isDesktopOnly` gating.
   *Itala: capability-gated equivalents; network stays behind `network.outbound`.*
8. **Bases integration** — `registerBasesView`, QueryController, FormulaContext,
   typed Value system; plugins add layouts + formula functions. *Itala: if
   Bases-like views happen (§F.12), extension points from day one.*
