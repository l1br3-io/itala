# Research: Desktop shell UI/UX patterns (Obsidian / VS Code / Logseq / Joplin) and the gpui-kit 1.0 component mapping for Itala's MVP-β shell

- **Date:** 2026-12-16
- **Question:** What UI/UX patterns do industry-standard markdown knowledge-management
  desktop apps use (Obsidian, VS Code-class workbench, Logseq, Joplin, Typora,
  Zed — first three plus VS Code prioritized), and how should Itala's MVP-β
  desktop shell apply them on GPUI via gpui-kit — which gpui-kit components
  cover which patterns, what is missing, and what is the recommended shell
  information architecture and interaction model for the first slice?
- **Depth note:** Builds directly on three prior notes and does not re-do them:
  `2026-11-01-pure-rust-feasibility.md` (framework table, iced-vs-GPUI verdict),
  `2026-11-01-obsidian-style-editor-in-rust.md` (CM6 identification, routes
  A/B/C, licensing), `2026-11-07-markdown-editor-core-plugin-survey.md`
  (live-preview mechanics, gpui-kit 0.x-era facts, Zed live-preview gap, the
  "source mode first, live preview as decoration layer" sequencing). This pass
  is the UI/UX layer above those verdicts plus refreshed gpui-kit 1.0 facts.
  All web claims were fetched 2026-12-16 from primary sources unless marked
  **[secondary]** or carried as (in-repo). GPUI facts prior to 1.0 are the
  11-07 note's; everything gpui-kit here is 1.0-era.

## Verdict

1. **The industry skeleton converges hard.** Every app in scope shares one
   workbench shape: a left navigation pane (file tree / notebooks / journals),
   a central multi-tab editor area with splittable tab groups, document-context
   tools on the right or as linked views (backlinks, outline, graph), a status
   bar, and two palette surfaces — command palette (Ctrl+P-class, runs
   commands) and quick open (Ctrl+O-class, fuzzy-finds files). Editing modes
   are **view state over one markdown document**, never separate documents.
   Obsidian and Joplin both prove "source-first, rendered or previewed
   alongside" as the durable pattern; Typora and Logseq are the divergence
   endpoints (pure single-view WYSIWYG; block-outliner).
2. **gpui-kit 1.0 (2026-12-14) covers the workbench skeleton almost
   completely.** Dock (splittable/zoomable/serializable PaneTree with panel
   registry and schema versioning), Tree, Tabs, VirtualList, Command palette,
   Menu/PopupMenu, StatusBar, Dialog/Sheet/Popover/Tooltip/Notification,
   a search-enabled Settings UI, semantic-token theming (light/dark/custom),
   Lucide icons, AccessKit built into the interaction layer, headless test
   harness plus a scriptable window driver, and wasm32-unknown-unknown support
   — all doc- or source-verified this pass. Pin: `gpui-kit`/`gpui-component`
   1.0.0, `gpui =0.3.0`, Apache-2.0, MSRV Rust 1.100.
3. **What the kit does not cover is exactly Itala's differentiator list:**
   the kit's Editor is source-code editing with its own buffer (tree-sitter
   markdown grammar available as a feature, but buffer hosting is not
   separable; `DisplayMap` is read-only); TextView is **render-only**
   ("TextView does not change its own text: the application owns the source");
   there is **no live-preview editing** anywhere in the kit — the same gap the
   11-07 note found in Zed. Command matching is substring, not fuzzy. i18n is
   rust-i18n YAML, not Fluent. The `EditorSurface` implementation, the Fluent
   layer, wikilink grammar, and (later) the decoration pipeline over the M2
   RenderTree remain ours.
4. **Recommended first slice:** single DockArea workbench — left dock = file
   explorer (Tree), center = editor tab group hosting a gpui Editor wrapped in
   the frozen `EditorSurface` contract (source mode only, M2 engine owns
   truth), bottom-right StatusBar, palette + quick switcher on the Command
   component (custom fuzzy matcher via `on_query`), settings via the Settings
   component, layout persisted through `DockAreaState` dump/load. Reading
   view, backlinks, outline, graph, live preview: deferred in that order.
5. **Top risks:** exact `gpui =0.3.0` pin couples upgrades to kit minors; the
   kit Editor's buffer/undo ownership must be reconciled with the contract's
   "surface owns undo stack"; Linux IME and screen-reader end-to-end behavior
   are unverified in fetched sources; README perf numbers (200K lines, 120
   FPS) are marketing-README and the §8 budgets (<16 ms keystroke) must be
   benchmarked on our pipeline, not the kit's.

---

## A. The shared workbench skeleton (sub-question 1)

### A.1 Obsidian (help docs, obsidianmd/obsidian-help, fetched 2026-12-16)

- **Workspace anatomy.** "The workspace is the main container for all the
  components that make up the Obsidian interface." Desktop items: a Ribbon
  "running vertically on the left side of the app, when turned on", "Sidebars
  on the left and right side (can be collapsed)", sidebar "Tab groups (can be
  split vertically)", central tab groups that "can be split vertically or
  horizontally", a "More options menu in the upper-right corner of each note",
  and a "Status bar in the bottom right corner" [21a].
- **Sidebars hold plugin views.** "Sidebars hold tabs created by plugins, such
  as Backlinks, Outgoing links, and the File explorer"; "On desktop, you can
  also drag notes into the sidebar to keep them visible alongside your main
  editor" [21b].
- **Tabs and splits.** "Right-click a tab and select Split right or Split down
  to create a new tab group with that tab"; "Every tab belongs to a tab group.
  You can drag and drop tabs to rearrange them"; "As you drag a tab, drop
  zones—areas onto which you can move the tab—become highlighted." Tab
  shortcuts: `Ctrl+Tab` next, `Ctrl+Shift+Tab` previous, `Ctrl+1..9` by
  position [21c].
- **Linked views** are Obsidian's term for document-context tools: "Linked
  views are tabs that reference a different tab. When the content of the
  referenced tab changes, the linked view changes as well" — named examples:
  Graph view (local), Backlinks, Outline [21c].
- **Backlinks pane.** "The Backlinks plugin displays the backlinks for the
  active tabs"; "Linked mentions are backlinks to the notes that contain an
  internal link to the active note. Unlinked mentions are backlinks to any
  unlinked occurrence of the name of the active note"; it lives as a "tab in
  the right sidebar" [21j].
- **Outline.** "Lists the headings in the active note"; "To navigate to that
  section in the note, click on the heading in the outline"; headings can be
  dragged to rearrange sections [21k].
- **Graph view.** "Circles represent notes, or nodes"; "Lines represent
  Internal links between two nodes"; "The more nodes that reference a given
  node, the bigger it gets." Local graph "shows you notes connected to the
  active note" with adjustable depth. Interaction: "Click a note in the graph
  to open that note" — the graph is a visualization, not an editor [21l].
- **Status bar.** "The status bar shows small bits of information in the
  bottom right corner of the window... information about the backlinks
  present, the current editor view, and the current word and character count";
  "Status items are added both by core plugins and community plugins. Some
  items are interactive but some are purely informational" [21d].
- **Settings dialog.** Organized as "Options — Core application settings
  including General, Editor, Files and links, Appearance, Interface, and
  Hotkeys", plus "Core plugins" and "Community plugins" sections; each core
  plugin has a toggle, a hotkeys icon, and a settings icon, with a search bar
  to filter plugins [21e].
- **Hotkeys.** "Hotkeys are customizable keyboard shortcuts for Obsidian
  commands"; assignable per command in Settings → Hotkeys, with multiple
  combinations per command ("You can assign multiple hotkey combinations to a
  single command"); the command palette shows a command's hotkey when set;
  "Hotkeys are displayed as they would appear on a US keyboard layout" [21f].

### A.2 VS Code (official docs, fetched 2026-12-16; userinterface page footer 12/15/2026)

- **Workbench areas.** The current doc lists **six** areas: Editor ("The main
  area to edit your files. You can open as many editors as you like side by
  side vertically and horizontally"), Primary Side Bar ("Contains different
  views like the Explorer"), Secondary Side Bar ("By default, contains the
  Chat view"), Status Bar ("Information about the opened project and the files
  you edit"), Activity Bar ("Lets you switch between views"), and Panel ("By
  default, it contains output, debug information, errors and warnings, and an
  integrated terminal") [22].
- **Palette-first navigation.** "The most important key combination to know is
  ⇧⌘P (Windows, Linux Ctrl+Shift+P), which brings up the Command Palette";
  "⌘P (Windows, Linux Ctrl+P) enables you to navigate to any file or symbol by
  typing its name" (Quick Open) [22].
- **Settings scopes.** "Settings values are stored in a settings.json file";
  "You can set options either globally through user settings, or per
  project/folder through workspace settings. Workspace settings override user
  settings" [22].
- **Keybindings.** Rules have "key", "command", optional "when"; "Chords (two
  separate keypress actions) are described by separating the two keypresses
  with a space. For example, Ctrl+K Ctrl+C"; customization via a Keyboard
  Shortcuts editor and "VS Code keeps track of the keyboard shortcuts you have
  customized in the keybindings.json file"; "Rules are evaluated from bottom
  to top"; there is a printable PDF reference under Help > Keyboard Shortcut
  Reference [23].

### A.3 Logseq and Joplin (and the two divergence endpoints)

- **Logseq** diverges structurally: pages are stacks of blocks, not files.
  Its docs describe a left sidebar, a right sidebar (search results can open
  there: "Pressing `Shift-Enter` will open the search result in the sidebar")
  and a unified search modal: "Search pages, blocks, files and commands by
  clicking on the search bar in the top left or press `Cmd-k` (macOS)/`Ctrl-k`
  (Windows and Linux)"; "On Desktop, there is full text search which searches
  across multiple blocks and also matches on search terms that are out of
  order" [27]. Note: the sidebar-content pages I fetched from the docs repo
  returned only front matter — sidebar contents are **unverified** (see
  Unverified).
- **Joplin** keeps the classic three-region layout: notebooks sidebar, note
  list, and an editor/viewer pair. Its docs confirm the format posture
  ("The notes are in Markdown format"; "Joplin is 'offline first', which means
  you always have all your data on your phone or computer") [24], and the Rich
  Text editor page confirms markdown-canonical truth: "At its core, Joplin
  stores notes in Markdown format"; "in Joplin, notes, even when edited with
  this Rich Text editor, are still Markdown under the hood"; "you can switch
  at any time between Markdown and Rich Text editor" — with lossy-conversion
  warnings (reference links inlined, HTML may be lost) [25]. Layout details
  (editor-only / viewer-only / split; `Ctrl+L` toggle; "Go to Anything"
  `Ctrl+G`) could not be verified on joplinapp.org (the desktop help page is
  a stub) and come from official-forum threads and a third-party shortcut
  list **[secondary]** [26].
- **Typora** is the far divergence endpoint for editing: "It removes the
  preview window, mode switcher, syntax symbols of markdown source code";
  "Instead, it provides a real live preview feature to help you concentrate on
  the content itself"; themes are "fully configurable by CSS" [30]. Its model
  is single-view WYSIWYG with no first-class source mode in the marketing
  docs — the opposite trade from Itala's markdown-canonical architecture
  (ADR-0006).
- **Zed** (carried from the 11-07 note, in-repo): GPUI proof and editor craft,
  but "no single-view live preview editing" (open issue #15066) — it is not a
  pattern source for the shell beyond confirming GPUI viability [31].

### A.4 Convergence vs divergence

| Concern | Obsidian | VS Code | Logseq | Joplin | Typora |
|---|---|---|---|---|---|
| Left pane | File explorer, ribbon | Explorer + Activity Bar | Favorites/journals sidebar | Notebooks/tags sidebar | none (hidden) |
| Center | Tabs in split-able groups | Editor groups | Block outliner page | Editor + viewer split | Single WYSIWYG view |
| Right/context | Linked views: backlinks, outline, local graph | Secondary Side Bar (Chat), panel | Right sidebar | Viewer pane | none |
| Palette surfaces | Cmd palette (Ctrl+P) + Quick switcher (Ctrl+O) | Command Palette (Ctrl+Shift+P) + Quick Open (Ctrl+P) | Ctrl+K unified search | Go to Anything (Ctrl+G) **[secondary]** | minimal |
| Status bar | yes (mode, counts, plugin items) | yes | minimal | yes | minimal |
| Doc truth | one markdown buffer, modes = views | buffer per file | block graph | markdown canonical, editor/viewer/rich-text as faces | WYSIWYG over markdown |

The **shared skeleton** Itala should follow: left nav pane + central
tab-group editor + status bar + command palette + quick open. The **per-app
divergences** (block outliner, WYSIWYG-only, ribbon-centric) are all bigger
structural bets than a note-file app needs at MVP-β.

### A.5 Modes are view state over one document

Obsidian's help is explicit and is the model to copy: "Views toggle between
reading and editing your notes. Modes control how Markdown appears while
you're editing"; "Reading view shows your note without Markdown syntax";
"Live Preview shows formatted text inline while hiding most Markdown syntax.
When your cursor enters formatted content, the underlying syntax becomes
visible for editing"; "Source mode displays all Markdown syntax exactly as
written." Defaults are settings: "By default, Obsidian opens new tabs in
editing mode... Settings → Editor → Default view for new tabs"; "By default,
editing view is set to Live Preview... Settings → Editor → Default editing
mode." Switching: "press `Ctrl+E`", the status bar icon, or the view switcher;
and "In many cases, Live Preview can eliminate the need to switch to Reading
view" [21g]. The 11-07 note already established the mechanism (CM6
decorations over one buffer) and the sequencing lesson: **ship source mode
first, live preview as an incremental decoration layer** (in-repo).

---

## B. gpui-kit 1.0 — facts and component mapping (sub-question 2)

### B.1 Release identity and packaging (crates.io + GitHub releases, fetched 2026-12-16)

- `gpui-component` 1.0.0 published **2026-12-14T09:27:14Z**; description:
  "GPUI Component: the styled component library of GPUI Kit, with 60+ desktop
  UI components for GPUI." Apache-2.0. 1,285,738 total downloads. 43 versions
  since 0.5.x; weekly cadence since Sep 2026: 0.9.0 (11-02), 0.9.1 (11-09),
  0.10.0 (11-16), 0.11.0 (11-23), 0.12.0 (11-30), 0.13.0 (12-07), 1.0.0
  (12-14). 0.6.5 is the only yanked version [2].
- `gpui-kit` 1.0.0 published **2026-12-14T09:29:00Z**; description: "GPUI Kit:
  one dependency for building desktop applications with GPUI, GPUI Base, GPUI
  Component and default assets." It is an umbrella crate (created 2026-09-03)
  that depends on gpui-component via the `component` feature — not a rename
  [3]. (Count conflict to record: README says "75+ documented components and
  primitives"; crates.io says "60+ desktop UI components" — primitives vs
  components counting, both marketing-page numbers [1][2].)
- **1.0.0 release notes** (tag v1.0.0, published 2026-12-14T09:42:34Z):
  "GPUI Kit 1.0.0 is the first stable release"; the Kit's public API follows
  semver with "no breaking changes in 1.x"; "Default backend moves from
  `gpui-pre =0.3.16` to official `gpui = "=0.3.0"`" with `gpui-fast` 0.1.23
  as the optional backend ("Two backends, one API"); new `gpui_kit::driver`
  for "driving real windows from a script/socket (debug builds only, gated by
  `GPUI_KIT_DRIVER`)"; accessibility labels for ToggleGroup, Combobox,
  ListDelegate; dock `set_center_min_size` / `set_center_emptiable`;
  test-support `try_focused`, `numeric_value`, `try_find_all`; editor fixes
  (multi-cursor, CRLF, "word selection for Korean/Greek/Devanagari");
  "translations added for Spanish, Arabic, Ukrainian, Danish, French (13
  languages total)" [5].
- **gpui-component 1.0.0 dependency facts** (crates.io dependencies API —
  source-verified): `gpui =0.3.0` (optional normal; dev with
  `test-support`,`bench-support`); `rust-i18n ^4.2.0` non-optional;
  `markdown ^1.0.0` (wooorm's markdown-rs, serde feature) non-optional;
  `ropey =2.0.0-beta.1`; `gpui-base ^1.0.0` non-optional; optional
  `tree-sitter ^0.27.2` with per-language grammar features including
  `md ^0.5.4`; optional `syntect ^5.3.0`; `lsp-types ^0.97.0`; `notify ^9.0.0`.
  Linux dev-dependency `gpui_platform =0.3.0` with `font-kit, wayland,
  runtime_shaders, x11` features confirms the X11/Wayland backends at the
  gpui layer [4].

### B.2 The catalog relevant to a workbench (docs site component index, fetched 2026-12-16)

The site groups components under **Basic / Form / Layout / Advanced**. The
ones a workbench needs, with the index's own descriptions:

| Component | Path | Index description (quote) |
|---|---|---|
| Dock | /component/dock | "Production-ready dock layouts with tabs, splits, and persistent state" [10] |
| Tree | /component/tree | "Hierarchical tree data display" [10] |
| List / VirtualList | /component/list, /component/virtual-list | VirtualList: "Render only the visible range" (README: "including lists whose items have different sizes") [1][10] |
| DataTable | /component/data-table | "High-performance data tables" [10] |
| Tabs | /component/tabs | standalone TabBar/Tab [10] |
| Command | /component/command | "Command palette for search and quick actions" [10] |
| Menu | /component/menu | "Menu and context menu and dropdown menu" [10] |
| StatusBar | /component/status-bar | "Bottom status bar with left/center/right regions" [10] |
| Resizable | /component/resizable | "Resizable panels and containers" [10] |
| Dialog / Sheet / Popover / Tooltip / Notification | /component/dialog etc. | "Dialog and modal windows"; "Slide-in panel from edges"; "Floating content display"; "Helpful hints on hover"; "Toast notifications" [10] |
| Settings | /component/settings | "The Settings component provides a UI for managing application settings" [17] |
| Sidebar | /component/sidebar | "A flexible sidebar component that provides navigation structure" [18] |
| TextView | /component/text-view | "Markdown and HTML text rendering" [10] |
| Editor | /component/editor | "Source-code editing with highlighting, gutter, and folding" [10] |
| Input / Textarea / Select / Combobox | /component/input etc. | form layer [10] |
| Kbd / Icon / Theme / Root / Scrollable / Toolbar | — | primitives and chrome [10] |

README-level capability claims (marketing-README unless re-stated in doc
pages): "Dock Layout: Resizable panels, draggable tabs, nested splits, and
edge docks — all serializable"; "Code Editor: Stable performance at 200K lines
with Tree-sitter highlighting and LSP diagnostics"; "AccessKit roles, names,
states, relationships, and actions are built into the interaction layer and
covered by tests"; "Render real components in headless windows, drive pointer
and keyboard input, and assert state, focus, layout, and accessibility";
"Run applications and the same component showcases on the web with
wasm32-unknown-unknown"; default assets bundle "the Lucide icon set as
gpui-kit-assets"; license "Software source and documentation code examples:
Apache-2.0" (docs prose CC BY 4.0) [1].

### B.3 Dock — the workbench engine (doc-verified deep dive)

- Layering: "Dock builds application workspaces from draggable tab groups,
  nested splits, and collapsible left, right, and bottom docks"; "gpui-base
  owns the data model, layout calculation, and drag-and-drop behavior.
  gpui-component supplies the polished controls" [11].
- **The layout is a value, not a widget tree.** "The layout is not a tree of
  views. It is a value — a PaneTree — that you can build, compare, serialize,
  and edit without a Window or an App in sight." Two container shapes only:
  Split ("Other containers, along one axis", per-child optional fixed size)
  and Tabs ("Panels, one displayed at a time", carries displayed index). Four
  regions: "the center, plus an optional left, right and bottom dock. Each is
  one independent PaneTree." "There is no leaf variant, so a panel can only
  ever live inside a Tabs." Normalization is idempotent:
  "normalize(normalize(t)) == normalize(t)" [12].
- **Serialization** is first-class: `area.dump(cx)` → `DockAreaState` →
  `serde_json::to_string`; restore via `serde_json::from_str` +
  `area.load(state, window, cx)`. `DockArea::new("workspace", Some(1), ...)`
  carries a layout schema version — "Increase it when your application can no
  longer restore an older layout." Panel rebuild goes through a registry
  keyed by the required `panel_name()`
  (`register_panel(cx, "FilesPanel", |state, window, cx| ...)`); unregistered
  panels become placeholders that carry state forward rather than being
  dropped. "Dock state retains compatibility with layouts saved by earlier
  releases" [11][12].
- **Events for persistence:** DockArea `LayoutChanged` — "Fires on every edit
  — debounce before writing to disk" [12].
- **Resizing:** split handles default to "base's one-pixel line"; dock edges
  resize via `area.dock_size(DockPlacement::Left)` /
  `set_dock_size(placement, px(280.), ...)`; programmatic `resize_to()` on
  DockContext [12].
- **Zoom:** "Dock zoom is a stateful layout operation that makes one tab
  group fill the DockArea while keeping the container chrome and the way back
  out" [6][12].
- **Custom rendering is optional and clean:** "Nothing in gpui_kit::base::dock
  paints a color, a border, or a size" — implement `DockAreaRenderer` +
  `TabGroupRenderer`, and "A renderer never sees a drag event or a mouse
  position. Base attaches drag sources, drop hit-testing, focus and keyboard
  handling" [12].
- Runnable reference: `cargo run -p example-dock` — "a complete workspace with
  edge docks, runtime panel operations, layout persistence, and keyboard
  actions" [11].

**Answer to the standing question: yes — resizable, splittable, serializable,
with schema versioning and a panel registry.**

### B.4 Editor — and what it does NOT give us (doc-verified deep dive)

- Positioning: "Source-code editing with highlighting, gutter, and folding"
  [10]. The site home adds "Rope-backed text that stays stable at 200K lines,
  with Tree-sitter highlighting and LSP diagnostics, completion and hover"
  [6] — the 200K claim is README/home marketing [1][6].
- **Highlighting engines, both off by default:** tree-sitter — "parses a
  syntax tree, which also drives folding and syntax-aware editing. Each
  language is a grammar feature... all of them together add tens of megabytes
  to an application"; syntect — "highlights about 200 languages with regular
  expressions for a few megabytes. It builds no syntax tree." Markdown is
  available: "Enable the matching Cargo feature, such as tree-sitter-rust or
  tree-sitter-markdown." Language config is replaceable at runtime:
  `set_language_config("rust", rules, cx)` [13].
- **LSP is provider-shaped, not a client:** "Base clients can install their
  own service with set_language_provider"; completions via `ShowCompletions` /
  `state.show_completions(window, cx)`, hover via `ShowHover` [13].
- **Buffer hosting is not separable.** The docs expose only a read-only
  projection: "EditorState::display_map() returns &DisplayMap, a read-only
  reference to the editor-owned text projection" for "custom minimaps,
  synchronized views, or buffer/display coordinate conversions" [13]. The
  buffer is editor-owned; there is no "bring your own buffer" API documented.
- **Change plumbing (what we would drive):** `state.value()`,
  `state.set_value(new_source, window, cx)` ("set_value is silent"),
  `InputEvent::Change`, and `InputEditsEvent` — "Each event carries its own
  ordered edits and the document after each edit." Selection APIs are UTF-8
  byte offsets [13]. This maps naturally onto Itala's `DocumentDelta
  { base_rev, edits }` (in-repo contract).
- **Decorations exist internally:** editor decorations "use an interval index
  and skip folded buffer spans; they do not scan every decoration per frame";
  line decorations are provider-based ("the provider is asked again on every
  frame") — but no public markdown live-preview decoration API is documented
  [13].
- **IME-adjacent evidence:** "Disabled/readonly editors, editors without a
  provider, and IME preedit do not issue a request"; "After committing IME
  text, the command is available again"; release notes list word-selection
  fixes for Korean/Greek/Devanagari [5][13].

**Absence, stated plainly: there is no live-preview markdown editing in
gpui-kit 1.0.** The Editor is a code editor; TextView is render-only (next
section). This matches the Zed gap the 11-07 note documented (in-repo).

### B.5 TextView — the render-only markdown/HTML view (doc-verified deep dive)

- "Markdown and HTML text rendering" [10]. Constructors:
  `markdown("# Hello...")`, `TextView::markdown("preview", markdown_source)`,
  `TextView::html(...)`; stateful `TextViewState::markdown(source, cx)` with
  `.hit_testable(true)`; streaming with `.stream_fade(true)` and `push_str`/
  `set_text` [14][15].
- **Render-only, app-owned source:** "TextView does not change its own text:
  the application owns the source, replaces the marker and renders the new
  text" [14]. This is exactly the boundary Itala's M2 engine wants.
- **Feature set:** tables, headings, lists, blockquotes, inline code, links
  (`on_link_click` with resolved URL), task lists ("show a checkbox that is
  not interactive by default. Use on_task_toggle" — the event carries
  `checked()`, `item_range()`, `marker_range()`), images via GPUI's img
  element with an app-supplied `ImageCache`, opt-in YAML frontmatter
  (`FrontmatterPlugin`), default math parsing, and custom syntax:
  "custom Markdown plugins for project-specific syntax" via
  `MarkdownPlugin` with `parse(&markdown_ast::Node, ...)` returning
  `Option<MarkdownNode>` and `render` / `render_inline` hooks [14][15].
- **Syntax highlighting is app-supplied:** "gpui-base does not enable syntax
  highlighting and has no tree-sitter language dependency"; set
  `code_block_highlighter` — it "receives a CodeBlock and returns byte ranges
  paired with GPUI HighlightStyle values" [15].
- **Selection and hit-testing:** "TextView is selectable by default and uses
  the shared window selection engine from gpui-base"; with
  `hit_testable(true)`, `source_offset_for_point` / `bounds_for_source_offset`
  map point↔source offsets, and `reveal_range` scrolls a range into view —
  the hooks an outline/backlinks jump feature would use [14][15].
- **Re-render behavior:** no incremental re-parse claim; "The tracker compares
  rendered text rather than source bytes, so a set_text whose text extends the
  current one counts as an append"; streaming cost warning: "each append
  parses and measures the whole surface again, so streaming a long one costs
  time quadratic in its length" [15].
- **No wikilinks** anywhere on the page — `[[...]]` would be a
  `MarkdownPlugin`/grammar-extension job (ours) [14].

### B.6 Command palette, Tree, Settings, Sidebar, Tabs, VirtualList (doc-verified)

- **Command** — "A command palette is a filtered list of commands with
  groups, Action-derived keybinding hints, and keyboard navigation."
  Import: `gpui_kit::component::command::{Command, CommandEntry,
  CommandGroup, CommandItem, CommandState}`; hosted via "the existing
  WindowExt::open_dialog API" (no `window.open_command_palette()` shortcut).
  **Matching is substring, not fuzzy:** "Command uses a case-insensitive
  substring match against each item's label and keywords" — with
  `on_query` + `state.set_loading(...)` as the escape hatch for custom search.
  Keyboard: "↑ / ↓ — Move the highlight, wrapping around and skipping
  disabled items"; "Enter — Confirm the highlighted item"; "Escape — In a
  searchable palette, clear a non-empty query; otherwise call on_cancel."
  Keybinding hints are Action-derived: "CommandItem::action provides both the
  executable behavior and, for the default row, the displayed binding";
  actions registered via the `actions!` macro and `cx.bind_keys` with a
  `"Command"` key scope [16].
- **Tree** — no `TreeDelegate`; `tree(state, render_item)` with
  `TreeState/TreeItem/TreeEntry`; render closure returns a `ListItem`.
  Single selection built-in (`set_selected_item`, `selected_entry`);
  multi-select is a documented DIY pattern (HashSet of ids). Lazy children:
  `state.update_item_children(&item_id, children, cx)`. Keyboard: ↑/↓ select,
  ← collapse/parent, → expand, "Enter Toggle expand/collapse for folders",
  Space for a custom action; custom actions via `.key_context("MyTree")` +
  `.on_action(...)`. No built-in context menu on the page (PopupMenu exists
  separately) [19].
- **Settings** — "The Settings component provides a UI for managing
  application settings... grouped setting items and pages"; search "by title,
  description, and custom keywords"; `SettingsState` external control with
  `reveal_item("font-size", cx)` ("selects the page holding the item, scrolls
  the item into view, and tints it"). Fields: switch/checkbox/input/dropdown/
  number_input/render/element. **No persistence** — "no persistence mechanism
  is documented"; callbacks receive values for you to store [17].
- **Sidebar** — `Sidebar/SidebarGroup/SidebarMenu/SidebarMenuItem/
  SidebarFooter/SidebarToggleButton`; collapses to `sidebar::COLLAPSED_WIDTH`;
  source-list keyboard model ("Up and Down move between visible, enabled items
  across its groups"). **No Dock integration documented and no drag-resizing**
  — for a resizable sidebar, the Dock's edge panels are the mechanism [18].
  Notably, its file-explorer example "nests `src` → `components`/`utils`/
  `main.rs` with folder/file icons — effectively a file tree, but built from
  nested `SidebarMenuItem`s, not a dedicated Tree API" [18].
- **Tabs (standalone)** — `TabBar/Tab` with variants (Underline, Pill,
  Folder...), overflow scrolling ("Scrolling is automatically enabled when
  tabs overflow"), `context_menu(fn)` for per-tab menus ("Close, Close Others
  and Close to the Right"). **No close or drag API built in:** "the basic Tab
  component doesn't include closeable functionality, you can create closeable
  tabs using suffix elements"; "The dock system provides advanced closeable
  tab functionality for complex layouts" [20]. Keyboard: focus ≠ selection
  ("Moving focus does not change the selection; the selection follows
  activation") [20].
- **VirtualList** — function API `v_virtual_list(view, "id", item_sizes,
  |view, visible_range, _, cx| ...)` with `Rc<Vec<Size<Pixels>>>` per-item
  sizes; "VirtualList is a high-performance component designed for efficiently
  rendering large datasets by only rendering visible items"; variable item
  heights supported ("Unlike uniform lists, VirtualList supports variable
  item sizes"); `scroll_to_item(index, ScrollStrategy::Top)` [32].

### B.7 Theming, i18n, testing, accessibility (doc-verified)

- **Theming.** "Light, dark and custom themes driven by semantic tokens
  instead of endless style fields" (tags: Theme, ThemeColor, ActiveTheme)
  [6]. The base doc is precise: base `Theme` holds `SemanticThemeTokens`
  ("colors, radius, spacing, typography, and shadows" plus scrollbar and
  resizable defaults); "Semantic tokens describe roles and scales, never
  component names. They do not automatically style base controls";
  "gpui-component projects its active theme into the base theme during
  initialization"; token records are `#[non_exhaustive]` so adding fields
  isn't breaking. Layering rule: "Dependencies point downward. gpui-base must
  not import gpui-component themes, assets, or façade types" [7b]. The docs
  site itself ships preset themes (Catppuccin, Gruvbox, Tokyo Night,
  Solarized...) [6].
- **i18n — rust-i18n, not Fluent.** "This feature requires rust-i18n 4.2 or
  later" (dependency-verified as `rust-i18n ^4.2.0` non-optional [4]).
  Built-in strings live in "crates/component/locales/ui.yml"; apps create
  their own `locales/ui.yml` with `_version: 2`, register with
  `rust_i18n::i18n!("locales", fallback = "en");` and
  `rust_i18n::extend!(gpui_component);` before `gpui_kit::init(cx);`, and
  look up with `t!("Calendar.month.February")`. "Your application owns its
  own copy, locale policy, and formatting"; overrides deep-merge with
  built-ins under the `gpui_component` namespace, app values taking priority;
  `set_locale("fr")` requires `cx.notify()`/`cx.refresh_windows()` afterward;
  "set_locale does not format dates, numbers, currencies, units, or plurals
  for your domain data"; and "GPUI Kit does not expose an application-wide
  RTL layout switch through this locale API" [9]. Release notes: 13
  languages [5].
- **Testing.** README: "Render real components in headless windows, drive
  pointer and keyboard input, and assert state, focus, layout, and
  accessibility" [1]. Doc corpus: `TestAppContext` tests,
  `VisualTestContext` for "focus, keyboard, pointer, layout, and rendered
  state"; lifecycle tests via `cargo test -p gpui-kit --features
  test-support`; guidance to test "through the accessibility tree by role,
  label, value, enabled state, focus, and selection" [6b]. v1.0.0 adds
  `gpui_kit::driver` — "driving real windows from a script/socket (debug
  builds only, gated by `GPUI_KIT_DRIVER`)" [5].
- **Accessibility.** README: "AccessKit roles, names, states, relationships,
  and actions are built into the interaction layer and covered by tests"
  [1]. The base architecture doc treats it as invariant: "Accessibility is
  behavior, not optional decoration" — with one honest caveat at the editor
  boundary: "native accessibility text ranges" need demonstrated requirements
  before being promised [7b]. v1.0.0 release notes record a large batch of
  a11y fixes ("named controls, focusable buttons, state reporting, disabled
  marking") [5].

### B.8 Platform and toolchain facts (doc-verified)

- **Linux:** run in "a graphical Wayland or X11 session with a working Vulkan
  driver; installing libvulkan1 alone does not install a GPU driver." Docs'
  apt line (matching `script/install-linux.sh`): `sudo apt install -y gcc g++
  clang libfontconfig-dev libwayland-dev libwebkit2gtk-4.1-dev
  libxkbcommon-x11-dev libx11-xcb-dev libssl-dev libzstd-dev libasound2-dev
  vulkan-validationlayers libvulkan1` ("libasound2-dev (ALSA) is needed only
  by the speech feature"). Wayland-only builds documented:
  `default-features = false, features = ["component", "assets"]` "can start
  without libxkbcommon-x11"; "If you already disable default features and
  need X11, add \"x11\"" [8].
- **macOS:** "macOS 15 or later" + Xcode CLT. **Windows:** "Windows 10 or
  later", VS 2022 Build Tools with MSVC (not GNU), CMake on PATH [8].
- **MSRV:** Rust 1.100 or later — "gpui-pre-macros 0.3.16 calls
  str::trim_prefix, which became stable in Rust 1.100, so older toolchains
  fail with E0658" [8].
- **WASM:** "WebAssembly builds use the nightly toolchain"; wasm support
  claim is wasm32-unknown-unknown [1][8]. Caveat for our grammar needs:
  "the tree-sitter grammars need a C toolchain that targets wasm32, and eight
  of them are not available yet" [13].
- **Dev profile:** docs recommend `opt-level = 3` overrides for gpui-pre,
  gpui-kit, taffy, rustybuzz in the root Cargo.toml to speed debug runtime
  [8].

### B.9 Marketing-README vs doc/source-verified

| Claim | Status |
|---|---|
| gpui =0.3.0 pin, rust-i18n ^4.2, ropey 2.0.0-beta.1, tree-sitter grammars, gpui_platform wayland/x11 | **source-verified** (crates.io deps API) [4] |
| 1.0.0 on 2026-12-14, Apache-2.0, umbrella-crate structure, weekly cadence | **source-verified** (crates.io APIs) [2][3] |
| 1.0 semver commitment, backend switch, gpui_kit::driver, 13 languages | **source-verified** (GitHub release notes) [5] |
| Dock serialization/PaneTree/panel registry/normalization | **doc-verified** [11][12] |
| Editor engines/grammars/DisplayMap/edits events/IME | **doc-verified** [13] |
| TextView render-only, MarkdownPlugin, app-supplied highlighter | **doc-verified** [14][15] |
| Command substring matching, Tree/Settings/Sidebar/Tabs/VirtualList APIs | **doc-verified** [16]-[20][32] |
| Linux apt line, Wayland/X11+Vulkan, MSRV 1.100, macOS 15+ | **doc-verified** [8] |
| "Stable performance at 200K lines", "120 FPS", "75+ components", "Used to build Longbridge Pro from day one", 23.0k stars | **marketing-README** — not benchmarked or independently verified [1][6] |
| AccessKit end-to-end with screen readers on Linux | **claimed + unit-tested only** [1] — see Risks |

---

## C. Interaction standards to adopt (sub-question 3)

### C.1 Palette-first navigation

- VS Code: "The most important key combination to know is ⇧⌘P... which brings
  up the Command Palette"; Quick Open Ctrl+P for files [22].
- Obsidian: Command palette "lets you run any command directly from your
  keyboard" (`Ctrl+P`) with "fuzzy matching" ("typing 'scf' will find the
  **S**ave **c**urrent **f**ile command"), recent commands prioritized
  (1.8.3+), and pinnable commands; Quick switcher (`Ctrl+O`) "lets you search
  and open notes using only your keyboard", fuzzy ("File suggestions match
  letters in order, even if you skip some. For example, `dn` can match
  `Daily notes`"), empty query shows recents ("the Quick switcher shows the
  most recent notes" — enabling note-to-note toggle with ↓ + Enter), and
  unmatched text creates a note (Shift+Enter forces exact-name creation)
  [21h][21i].
- Logseq merges both surfaces into one Ctrl+K modal over "pages, blocks,
  files and commands" [27].
- **Kit gap and fix:** the kit's Command component matches substrings
  [16]. Itala should keep the two-surface convention (commands vs files) but
  route both through Command with `on_query` supplying a fuzzy matcher
  (Obsidian's "letters in order" rule) and recents for empty queries. Logseq's
  one-modal pattern is a viable simplification for MVP-β if the second
  surface costs too much.

### C.2 Keyboard model

- Every app is keyboard-first with customizable bindings: VS Code chords and
  keybindings.json [23]; Obsidian per-command hotkeys with multiple bindings
  per command and US-layout display [21f]; the kit has `actions!` +
  `cx.bind_keys` + `key_context`/`on_action`, focusable components with
  documented arrow/Enter/Escape semantics (Command [16], Tree [19], Tabs
  [20], Sidebar [18]). Kit-specific gotcha from the corpus: "cx.bind_keys
  before cx.set_menus (shortcuts are baked at menu-build time)" [6b].
- Escape semantics are consistent (clear query, else cancel) [16] — adopt as
  a shell-wide rule.
- Focus-visible chrome: kit components are single-tab-stop with
  roving focus (Tabs [20], Sidebar [18]) — matches desktop conventions and
  feeds AccessKit.

### C.3 IME

The kit shows IME-awareness in the editor's hot paths (preedit suppresses
completion requests; caret behavior during input [13]) and multi-script
selection fixes (Korean/Greek/Devanagari [5]). What no fetched source claims
is Linux IME correctness end-to-end (X11/Wayland) — the pure-Rust note's IME
risk (in-repo §E) stays open until the spike tests CJK input on both
backends. ARCHITECTURE §7.5 makes Fluent (.ftl) mandatory for all
user-facing strings (in-repo).

### C.4 Accessibility expectations

- Desktop baseline: named controls, state reporting, focus visibility — the
  kit's v1.0.0 a11y batch addresses exactly this class [5], and testing
  "through the accessibility tree by role, label, value, enabled state,
  focus, and selection" is the documented method [6b].
- Itala's half is already contractual: "the plugin renderer contract exposes
  accessibility metadata (roles, labels) so extensions stay screen-reader
  compatible" (ARCHITECTURE §7.5, in-repo). Kit AccessKit coverage gives the
  shell its half; the gap is editor text ranges — gpui-base itself says
  native accessibility text ranges are not yet promised [7b].

### C.5 Theming and settings organization

- Adopt the kit's semantic-token system as the carrier for Itala design
  tokens: "Light, dark and custom themes driven by semantic tokens" [6];
  tokens are roles/scales, "never component names" [7b] — matches Itala's
  first-party-token intent from the pure-Rust note §E (in-repo).
- Settings: copy the convergence — Obsidian's "General, Editor, Files and
  links, Appearance, Interface, and Hotkeys" grouping [21e], VS Code's
  user-vs-workspace scoping ("Workspace settings override user settings"
  [22]) for the later per-vault settings story. The kit Settings component
  covers the UI (pages, search, reveal) but persistence is ours [17].
- Fluent layer: fluent-rs is the mandated stack (fluent umbrella crate,
  fluent-bundle "for a single locale", fluent-syntax, fluent-resmgr "for
  managing resource files and returning locale bundles"; Apache-2.0/MIT
  dual-licensed [33][34]). Fluent's design goal — "Translators should be able
  to use the entire expressive power of their language without asking
  developers for permission" — and "Translations are isolated; locale-specific
  logic doesn't leak to other locales" [33] justify keeping .ftl authorship
  out of the kit's YAML system: our components read Fluent, kit-internal
  strings (which arrive via rust-i18n) are either accepted as-is or
  deep-merged over via the documented `gpui_component` namespace override
  [9].

---

## D. Synthesis for Itala's MVP-β first slice (sub-question 4)

### D.1 First-slice information architecture (vault-open → file tree → open/edit/save in source mode)

Following the A.4 skeleton, scoped hard:

- **Window = one DockArea** named e.g. "workspace", schema version `Some(1)`
  from day one [11][12]. Center: one tab group hosting the note editor panel.
  Left dock: file explorer panel (resizable, collapsible — this is the
  Obsidian-sidebar/VS Code-primary-sidebar pattern). No ribbon (Obsidian's
  ribbon exists for plugin actions; MVP-β has none). No bottom dock (panel
  placeholder for later Search/Backlinks).
- **File explorer panel:** kit Tree over the VFS; context menu via PopupMenu
  (new note, rename, delete — File-explorer parity [21m]); lazy children for
  large vaults [19].
- **Editor panel:** gpui Editor wrapped as the shell's `EditorSurface`
  implementation (SPEC-editor-contract.md, in-repo): `open(doc)` loads
  canonical markdown into the editor state; keystrokes flow
  `InputEvent::Change` / `InputEditsEvent` (ordered edits + doc after each
  edit [13]) into `DocumentDelta`s applied through the M2 engine (hot path
  synchronous, off the event bus per ARCHITECTURE §6.4/§8, in-repo);
  `apply_delta` from the engine updates the buffer. Engine owns document
  truth (ADR-0006); no GPUI types cross into kernel crates. Source mode only
  — Obsidian's own sequence and the 11-07 note's recommendation (in-repo).
- **Status bar:** kit StatusBar with mode indicator ("source"), save state,
  vault name, cursor position — Obsidian parity ("current editor view...
  word and character count" [21d]).
- **Command palette (Ctrl+P)** for commands, **quick switcher (Ctrl+O)** for
  notes, both on the Command component; quick switcher uses `on_query` for a
  fuzzy vault-name matcher and recents on empty query (A.5/C.1 behavior);
  Enter-creates-note deferred.
- **Persistence:** on quit/open, `dump(cx)`/`load(state)` the DockAreaState
  through the panel registry; debounce `LayoutChanged` before writing [12].
- **Settings:** minimal native window hosting the kit Settings component
  (Appearance: theme; Editor: font/tab behavior; Vault: open/switch);
  persistence to our own store [17].
- **Menu bar:** minimal native menus (File/Edit/View/Help) via
  `cx.set_menus` for discoverability; every menu item is also a palette
  command (VS Code/Obsidian convention).
- **Deferred in order:** reading view (TextView over canonical markdown +
  RenderTree), backlinks/outline panes (need index queries + reveal_range
  [14][15]), search panel, graph view (fully custom render, no kit fit),
  live-preview editing (decoration spike per 11-07 note), pop-out windows
  (Obsidian pop-outs [21c]; kit has multi-window docs [6b] — later).

### D.2 Mapping table (pane/interaction → industry pattern → gpui-kit component → take/custom/defer)

| Pane / interaction | Industry pattern | gpui-kit component | Take / custom / defer |
|---|---|---|---|
| Workbench frame, splits, edge docks | Obsidian workspace [21a]; VS Code six areas [22] | DockArea/DockLayout/DockSkin + base PaneTree [11][12] | **take** |
| Workspace persistence | VS Code workspace state; Obsidian restores layout | DockAreaState dump/load + panel registry, schema version [12] | **take** |
| File explorer | Obsidian File explorer [21m]; VS Code Explorer | Tree + PopupMenu (multi-select DIY) [19] | **take** (glue custom) |
| Editor tabs + drag/drop | Obsidian tab groups, drop zones [21c] | Dock tab groups (TabGroup drag) [12] | **take** |
| Note editor (source mode) | Obsidian Source mode [21g]; VS Code text editor | Editor component [13] | **custom wrap** — `EditorSurface` impl, delta bridge to M2, undo-ownership decision |
| Live-preview editing | Obsidian Live Preview [21g] | none (Editor=source, TextView=render-only) [13][14] | **defer** (decoration spike on RenderTree) |
| Reading view | Obsidian Reading view [21g] | TextView markdown mode [14][15] | **defer** slice 2; **take** now for help/about |
| Command palette | VS Code Ctrl+Shift+P [22]; Obsidian Ctrl+P [21h] | Command [16] | **take** + custom fuzzy matcher |
| Quick switcher (fuzzy file open) | Obsidian Quick switcher Ctrl+O [21i] | Command + `on_query` [16] | **take** + custom matcher/recents |
| Status bar | Obsidian status bar [21d] | StatusBar (left/center/right) [10] | **take** |
| Settings window | Obsidian Settings dialog [21e]; VS Code scopes [22] | Settings component [17] | **take** (persistence custom) |
| Theming | VS Code color themes; Obsidian themes | Theme/ThemeColor semantic tokens [6][7b] | **take**; Itala tokens on top |
| User-facing strings | — | kit rust-i18n YAML [9] | **custom** Fluent layer (.ftl); override `gpui_component` keys where kit chrome leaks |
| Icons | Obsidian uses Lucide [21m] | gpui-kit-assets Lucide [1] | **take** |
| Dialogs/toasts/popovers/tooltips | — | Dialog/Sheet/Popover/Tooltip/Notification [10] | **take** |
| Backlinks pane | Obsidian Backlinks (right sidebar, linked/unlinked) [21j] | (none needed directly: Tree/List + TextView snippets) | **defer** |
| Outline pane | Obsidian Outline [21k] | (Tree + TextView `reveal_range`) [14][15] | **defer** |
| Search panel | Obsidian Search core plugin | — | **defer** (M4 index) |
| Graph view | Obsidian Graph [21l] | — (no fit; custom GPUI render) | **defer** |
| Virtualized note lists | VS Code lists; Obsidian note list (Joplin-style) | VirtualList [32] | **take when needed** |
| Wikilink chips + `[[` suggest | Obsidian EditorSuggest (11-07 note, in-repo) | — | **custom** (grammar + editor provider) |
| A11y | VS Code/Obsidian platform baseline | AccessKit built-in [1][5] | **take**; verify end-to-end |
| Headless UI tests | — | test-support, VisualTestContext, gpui_kit::driver [1][5][6b] | **take** |

### D.3 Build vs take vs defer (consolidated)

- **Take (kit):** Dock workbench + persistence, Tree, Tabs-in-dock, Command,
  StatusBar, Settings, Dialog/Popover/Tooltip/Notification, Menu/PopupMenu,
  VirtualList, TextView (for render-only surfaces), Theme/tokens, Lucide
  assets, headless test harness + driver.
- **Custom (ours):** (1) `EditorSurface` implementation wrapping the kit
  Editor — delta bridge (InputEditsEvent ↔ DocumentDelta), undo-ownership
  reconciliation with the contract ("surface owns undo stack", in-repo),
  focus/decoration plumbing; (2) the Fluent layer (fluent-rs + .ftl resource
  organization; override kit chrome keys via the `gpui_component`
  rust-i18n namespace where they surface) [9][33][34]; (3) wikilink/Itala
  markdown syntax as grammar-level extensions (tree-sitter-markdown feature
  exists for highlighting [13]; Itala-flavored syntax is ours per the 11-07
  note's grammar-seam rule, in-repo); (4) fuzzy matcher for palette/quick
  switcher [16]; (5) later: live-preview decorations over the M2 RenderTree,
  driven by `DecorationContributor` (SPEC-editor-contract.md, in-repo) —
  nobody ships this in Rust yet (Zed gap, 11-07 note, in-repo); (6) settings
  persistence with user-vs-vault scoping (VS Code model [22]).
- **Defer:** reading view on notes, backlinks/outline/search panes, graph
  view, pop-out windows, ribbon, WASM/web target (nightly toolchain + grammar
  C-toolchain caveats make it post-MVP anyway [8][13]).

### D.4 Risks (each with its primary-source basis)

1. **Kit churn / pin coupling.** 43 versions of gpui-component since Feb
   2026, weekly releases since Sep, and the default backend moved in 1.0.0
   itself [2][5]. The exact `gpui =0.3.0` pin means GPUI upgrades ride kit
   minors ("GPUI upgrades land only in minor releases and are documented"
   [5]). Mitigation: pin `=1.0.0`, review release notes monthly, keep shell
   code against kit APIs not gpui internals.
2. **Editor buffer/undo ownership.** The kit Editor owns its buffer
   (`display_map` read-only [13]) and has its own undo behavior ("disabled/
   read-only inputs clear undo history" [5]); the Itala contract says the
   surface owns undo and the engine owns truth (in-repo). The bridge is
   designed but not proven — this is the spike's first test.
3. **Substring-only palette matching** [16] — below the fuzzy bar Obsidian
   and VS Code set [21h][21i]; custom matcher required (plan, not risk once
   scheduled).
4. **IME on Linux unverified.** IME-aware code paths and multi-script fixes
   are evidenced [5][13], but no fetched source claims Linux IME correctness
   on X11/Wayland; test CJK in the spike on both backends.
5. **Screen-reader end-to-end unverified.** AccessKit is built in and unit
   tested [1][5][7b], but no fetched source demonstrates Orca/AT-SPI on
   Linux, and editor text ranges are explicitly un-promised [7b]. Budget an
   a11y pass in the spike; the plugin-renderer a11y contract (ARCHITECTURE
   §7.5, in-repo) depends on it.
6. **Perf claims are marketing.** "200K lines", "120 FPS" [1][6] are
   unbenchmarked; ARCHITECTURE §8 budgets (<16 ms keystroke including parse,
   60 fps scroll, <500 ms cold start, in-repo) must be measured on our
   pipeline (Editor + M2 delta + tree-sitter), not on kit demos.
7. **Fluent/rust-i18n duplication.** Kit chrome strings ship via rust-i18n
   YAML [9]; Itala's mandate is Fluent-only for our strings (ARCHITECTURE
   §7.5, in-repo). Two i18n systems will coexist; the documented namespace
   override mitigates but adds a maintenance seam.
8. **WASM caveats for the editor path.** Grammar features need a C toolchain
   for wasm32 and "eight of them are not available yet" [13]; irrelevant to
   desktop MVP-β, blocking only the future web shell's editor parity.
9. **Joplin layout specifics rest on secondary sources** [26] — the shared
   skeleton does not depend on them, but per-key claims are flagged.

---

## Sources

Web sources fetched 2026-12-16 unless noted. In-repo sources cited as
(in-repo).

1. gpui-kit GitHub README — https://github.com/longbridge/gpui-kit — what the
   kit is, component claims (dock/markdown/editor), AccessKit, headless
   testing, wasm32, Lucide, license, examples, marketing numbers.
2. crates.io API for gpui-component — https://crates.io/api/v1/crates/gpui-component —
   1.0.0 date/description/license/downloads, weekly version cadence, yank.
3. crates.io API for gpui-kit — https://crates.io/api/v1/crates/gpui-kit —
   umbrella-crate structure, 1.0.0, distinct-from-gpui-component fact.
4. crates.io dependencies API for gpui-component 1.0.0 —
   https://crates.io/api/v1/crates/gpui-component/1.0.0/dependencies —
   gpui =0.3.0 pin, rust-i18n ^4.2.0, markdown ^1.0.0, ropey pin, tree-sitter
   grammar features (incl. md), gpui_platform Linux features (wayland/x11).
5. GitHub releases API, tag v1.0.0 — https://api.github.com/repos/longbridge/gpui-kit/releases —
   1.0.0 notes: semver commitment, backend switch, gpui_kit::driver, a11y
   fixes, dock/test additions, editor multi-script fixes, 13 languages.
6. gpui-kit.com docs site home — https://gpui-kit.com — dock zoom/
   serialization summary, editor rope/200K claim, semantic-token theming
   quote, test tags (gpui_kit::test, TestWindowExt), theme presets.
   (Fetched 2026-12-16.)
7. gpui-kit docs: (a) getting-started — https://gpui-kit.com/docs/getting-started —
   application()/open_window/init(cx), WASM nightly note; (b) coding-guides
   content via llms-full.txt excerpt — https://gpui-kit.com/llms-full.txt —
   TestAppContext/VisualTestContext, bind_keys-before-set_menus, dock zoom
   rule, a11y-tree testing guidance. (Note: llms-full.txt was truncated in
   fetch; used only for the sections it contained.)
8. gpui-kit.com/docs/installation — Linux Wayland/X11+Vulkan requirements and
   apt line, macOS 15+, Windows MSVC, MSRV 1.100 (E0658 rationale), crate
   features (x11, wayland-only combo, gpui-fast), dev-profile opt-level tip.
9. gpui-kit.com/docs/i18n — rust-i18n 4.2 requirement, YAML ui.yml
   organization, i18n!/extend!/t! macros, set_locale mechanics, namespace
   override, RTL limitation.
10. gpui-kit.com/component — full component index (Basic/Form/Layout/
    Advanced) with one-line descriptions.
11. gpui-kit.com/component/dock — DockArea/DockSkin/panel API, schema
    version, runtime ops, dump/load serialization, panel registry,
    example-dock.
12. gpui-kit.com/base/dock — PaneTree value model, split/tabs shapes, four
    regions, normalization law, DockAreaState shape, LayoutChanged debounce
    note, drag/drop model, renderer traits, resize APIs.
13. gpui-kit.com/component/editor — highlighting engines, tree-sitter-markdown
    feature, wasm grammar caveat, LSP provider hooks, DisplayMap read-only,
    InputEditsEvent/ordered edits, IME statements, decoration interval index.
14. gpui-kit.com/component/text-view — markdown/HTML modes, render-only
    ownership quote, feature set (task toggles, links, images, frontmatter,
    plugins), selection/hit-testing, streaming, wikilink absence.
15. gpui-kit.com/base/text-view — gpui-base owns canonical implementation,
    no tree-sitter dependency, code_block_highlighter callback,
    MarkdownExtensions/MarkdownPlugin hooks, re-render tracker, streaming
    cost warning.
16. gpui-kit.com/component/command — palette API, substring-matching quote,
    on_query escape hatch, keyboard/Escape semantics, actions!/bind_keys
    integration, open_dialog hosting.
17. gpui-kit.com/component/settings — pages/groups/items/search/reveal API,
    field variants, no-persistence fact.
18. gpui-kit.com/component/sidebar — Sidebar/SidebarMenu API, collapse width,
    source-list keyboard model, no dock integration/no drag resize,
    nested-menu file-tree example.
19. gpui-kit.com/component/tree — TreeState/TreeItem/TreeEntry API, single
    selection, DIY multi-select, lazy children, keyboard model, custom
    actions, no built-in context menu.
20. gpui-kit.com/component/tabs — TabBar/Tab API, no built-in close/drag,
    dock relation quote, overflow/context menu/keyboard semantics.
21. Obsidian Help (raw source, obsidianmd/obsidian-help@master, fetched
    2026-12-16): (a) en/User interface/Workspace.md; (b) en/User
    interface/Sidebar.md; (c) en/User interface/Tabs.md; (d) en/User
    interface/Status bar.md; (e) en/User interface/Settings.md; (f) en/User
    interface/Hotkeys.md; (g) en/Editing and formatting/Views and editing
    mode.md; (h) en/Plugins/Command palette.md; (i) en/Plugins/Quick
    switcher.md; (j) en/Plugins/Backlinks.md; (k) en/Plugins/Outline.md;
    (l) en/Plugins/Graph view.md; (m) en/Plugins/File explorer.md.
22. VS Code official docs — User interface —
    https://code.visualstudio.com/docs/getstarted/userinterface — six
    workbench areas, Command Palette/Quick Open quotes, settings scopes
    (page footer dated 12/15/2026).
23. VS Code official docs — Key Bindings —
    https://code.visualstudio.com/docs/getstarted/keybindings — chords,
    keybindings.json, rules evaluation, printable PDF.
24. Joplin help home + Using Joplin — https://joplinapp.org/help/ ,
    https://joplinapp.org/help/apps/ — markdown format, offline-first,
    sidebar mention, sync/E2EE context (copyright 2016-2026).
25. Joplin readme/apps/rich_text_editor.md (raw, laurent22/joplin@dev) —
    "still Markdown under the hood", switch-anytime, lossy-conversion
    warnings.
26. **[secondary]** Joplin forum threads + third-party shortcut list —
    Ctrl+L "Toggle editor layout" (discourse.joplinapp.org/t/shortcut-toggle-between-editor-modes/33295),
    Ctrl+G "Go to Anything" (discourse.joplinapp.org/t/49718;
    tutorialtactic.com/blog/joplin-shortcuts) — official help pages for
    these were not locatable/fetchable (desktop.md stub, 404s).
27. Logseq official docs repo (raw, logseq/docs@master, pages/Search.md) —
    Ctrl+K unified search over pages/blocks/files/commands, Shift-Enter to
    sidebar, desktop full-text search.
28. Project Fluent — https://projectfluent.org/ — what Fluent is, selector/
    term/variable concepts, "Translations are isolated", Fluent Syntax 1.0
    (April 2019), Apache-2.0 + CC BY-SA content.
29. fluent-rs README — https://github.com/projectfluent/fluent-rs — crate
    set (fluent umbrella, fluent-bundle, fluent-syntax, fluent-resmgr),
    dual Apache-2.0/MIT.
30. Typora — https://typora.io/ — "It removes the preview window, mode
    switcher, syntax symbols of markdown source code"; "real live preview";
    CSS themes (divergence endpoint).
31. In-repo prior notes (verdicts carried, not re-verified):
    docs/research/2026-11-01-pure-rust-feasibility.md (§A/§E risks),
    docs/research/2026-11-01-obsidian-style-editor-in-rust.md (routes,
    EditorSurface sketch), docs/research/2026-11-07-markdown-editor-core-plugin-survey.md
    (Obsidian live-preview mechanics, source-mode-first sequencing, Zed
    gap #15066, gpui-kit 0.x facts now superseded by this pass).
32. gpui-kit.com/component/virtual-list — v/h_virtual_list API, per-item
    sizes, visible_range-only rendering, scroll_to_item.
33. Mozilla l10n docs — Using Fluent with Rust —
    https://mozilla-l10n.github.io/documentation/getting_started/with_rust.html —
    404 on this pass (recorded; not load-bearing — Fluent facts carried from
    [28]/[29] instead).

---

## Unverified

- **Joplin `Ctrl+G` "Go to Anything" and `Ctrl+L` layout toggle** — official
  help could not be fetched (readme/apps/desktop.md is a stub on the site and
  in-repo; keyboard_shortcuts page 404s). Claims rest on official-forum
  threads and a third-party shortcut list **[secondary]** [26]. Directionally
  safe (Joplin does have both features), but exact keys need the app or the
  official shortcuts page before being cited in a spec.
- **Logseq sidebar contents** — docs-repo pages "Left sidebar.md" /
  "Right sidebar.md" fetched only front matter this pass; sidebar item lists
  are unverified from a primary source. Ctrl+K search facts are verified [27].
- **gpui-kit marketing numbers** — "stable performance at 200K lines", "120
  FPS", "75+ documented components", "23.0k stars", "Used to build Longbridge
  Pro from day one" [1][6]: README/site text only, not benchmarked or
  independently confirmed. The crates.io "60+ desktop UI components" count
  disagrees with the README's "75+" (components vs components+primitives
  counting); both recorded.
- **MSRV 1.100** — verified as the installation page's stated rationale
  (E0658 from gpui-pre-macros [8]); no rust-toolchain.toml from the repo was
  fetched to cross-check, and the docs do not state a formal MSRV policy.
- **tree-sitter markdown grammar on wasm32** — grammars need a C toolchain
  for wasm32 and "eight of them are not available yet" [13]; which eight, and
  whether `md` is among them, is unstated. Desktop-only relevance.
- **Linux IME end-to-end** (X11 and Wayland) — code paths and multi-script
  selection fixes evidenced [5][13]; no fetched source claims or tests CJK
  IME correctness on Linux desktop. Spike item.
- **Screen-reader end-to-end on Linux (Orca/AT-SPI)** — AccessKit
  integration claimed and unit-tested [1][5], but no OS-level demonstration
  fetched; gpui-base explicitly withholds "native accessibility text ranges"
  [7b]. Spike item.
- **Kit editor undo semantics vs doc-model undo algebra** — release notes
  show undo-related behavior changes [5], but the fetched editor docs do not
  document undo ownership/customization; the contract mapping (surface owns
  undo) is design-level until the spike inspects `EditorState`.
- **llms-full.txt truncation** — the full-text corpus fetch omitted the
  component-library section; pages for List, DataTable, Menu, Resizable,
  Dialog, Notification, Scrollable, and the I18N-adjacent Shell docs were not
  individually fetched. Their catalog presence is verified via the index page
  [10]; their detailed APIs are not quoted here.
- **Obsidian help page dates** — pages are the repo source for
  help.obsidian.md (master branch, fetched 2026-12-16); the repo carries no
  per-page dates, so currency is inferred from the master branch state.
- **Fluent-with-Rust doc** [33] — the Mozilla l10n page 404'd this pass;
  Fluent facts carried from projectfluent.org and the fluent-rs README
  instead. Per-locale .ftl directory organization (e.g. `locales/<lang>/*.ftl`
  vs flat files) is convention, not verified against a fetched primary page.
