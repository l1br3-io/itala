# Research: The markdown editor as a core plugin — survey of open-source editors and how Obsidian did it

- **Date:** 2026-11-07
- **Question:** Survey the open-source markdown editors applicable to Itala
  (CodeMirror, Monaco, ProseMirror/Tiptap/Milkdown, others incl. other
  languages), determine what is best, and study primarily **how Obsidian did
  it**, to inform a proper Rust port of the editor as a core plugin.
- **Depth note:** Builds directly on three prior notes — do not re-read what
  they cover: `2026-11-01-pure-rust-feasibility.md` (stack verdict),
  `2026-11-01-obsidian-style-editor-in-rust.md` (CM6 identification, routes
  A/B/C, Rust building blocks, §D existence proofs, licensing incl. the
  CodeMirror→Forgejo move), `2026-11-04-obsidian-what-else-to-adapt.md`
  (Obsidian 1.14.4 binary surface incl. `worker.js` tokenize/index worker, CM5
  as legacy, plugin-API capability groups). This pass: (1) closes the prior
  note's `[open: re-verify]` on codemirror.net (reachable this time — guide,
  reference, and Forgejo source docstrings all primary-verified), (2) resolves
  prior open items on Velotype's license and Zed's markdown scope, (3) adds
  the missing Obsidian timeline and Live-Preview mechanics from primary
  sources. All web claims verified 2026-11-07 unless marked **[open]**.

## Verdict

**Adapt CodeMirror 6's architecture, Obsidian's plugin seams, and a
Rust-native surface; skip Monaco and the ProseMirror document model.**

1. **Obsidian's editor is a CM6 decoration pipeline, not a secret.** The app
   itself is closed, but every mechanism is public API: Live Preview =
   CM6 **mark/widget/replace/line decorations** driven by the syntax tree,
   with markdown syntax hidden around the cursor ("When your cursor enters
   formatted content, the underlying syntax becomes visible for editing").
   The CM5→CM6 migration took ~2.5 years (new engine 0.13, Dec 2021; legacy
   CM5 editor removed in v1.5, 2023) — evidence that this is a long-horizon
   migration that must be planned as such.
2. **The port template is CodeMirror 6 (MIT)** — immutable state +
   transactions, StateField/StateEffect reducers, facet-based extension
   composition, viewport-only rendering, four decoration classes, atomic
   ranges, incremental Lezer parsing, and `@lezer/markdown`'s
   `MarkdownExtension` as the grammar seam for wikilinks/frontmatter/GFM.
   This maps one-to-one onto the Rust design already sketched in the 11-01
   note §F (kernel truth vs surface truth vs `register_editor_extension`
   seam). codemirror.net was unreachable on 2026-11-01; verified this pass,
   and development continues on Haverbeke's self-hosted Forgejo.
3. **Monaco is the wrong tool** (IDE-scale VS Code extraction, worker-based
   services, Monarch-only tokenization, no mobile browsers, no
   decoration-driven live-preview story). ProseMirror/Tiptap/Milkdown are
   *document-model* WYSIWYG editors — a different paradigm from Itala's
   markdown-canonical architecture (ADR-0006); their ideas (schema-checked
   transactions) inform, but their code does not port.
4. **Biggest new signal since 11-01: `gpui-kit` now ships a tree-sitter code
   editor component** (claims stable perf at 200k lines, AccessKit a11y,
   WASM support, Apache-2.0) — the strongest native-Rust editor building
   block yet for Route A; Zed still has **no** single-view live preview
   editing (open issue #15066 confirms the gap); **Velotype is Apache-2.0**
   (license resolved) and still the live experiment to watch.
5. **For the editor path, no Rust markdown parser is incremental.**
   pulldown-cmark (events), comrak (AST), markdown-rs (mdast) all re-parse;
   the incremental option is tree-sitter-markdown (git dep). For a live-
   preview decoration pipeline, port the CM6 model: incremental parse →
   syntax-tree query → decoration set, or bounded paragraph-level re-parse.

## A. How Obsidian did it (primary ask)

### A.1 Editor timeline (CM5 → CM6 → CM5 removal)

| Date | Event | Source |
|---|---|---|
| 2021-07 | New editor ("WYSIWYG") announced for insider testing, built on CM6 by Obsidian's own editor dev (Licat); CM6-era vim discussion begins | [1][2] |
| 2021 (0.13.x) | **New editor engine ships.** Blog (2021-12-15): "Obsidian 0.13 introduces a brand new editor engine"; Live Preview is "a new editor mode that lets you preview your notes in the same view that you're writing them in," "delivering a cleaner writing experience by only displaying Markdown syntax around the cursor." Changelog: "To switch to the old CodeMirror 5 based editor, toggle the 'Legacy Editor' option. You can now set the default editing mode to Live Preview or Source Mode." | [3][4] |
| 2022-10 (v1.0) | Redesign; the new editor is the standard; CM5 survives only as the legacy option | [5] |
| 2023-11-02 | "Goodbye legacy editor": "In the upcoming Obsidian v1.5, the legacy editor will be removed from the app"; "we will be completely removing CodeMirror 5"; source mode stays | [6] |

Reading: Obsidian kept **two full editor stacks side by side for ~2 years**
and shipped Live Preview as a *mode*, not a rewrite of the reading pipeline.
The `obsidian.d.ts` `Editor` interface "bridges the gap between CodeMirror 5
and CodeMirror 6" (11-01 note §A) is the API-level consequence. For Itala:
budget the same duality (render-tree preview vs editable surface) as
transitional, not permanent.

### A.2 The three rendering architectures (not one editor)

| Mode | What it is | Mechanism |
|---|---|---|
| **Reading view** | "shows your note without Markdown syntax" — full render pipeline | HTML render + `registerMarkdownPostProcessor` ("to change how the document looks in reading mode") + `registerMarkdownCodeBlockProcessor` (fenced-code handler that "takes care of removing the `<pre><code>`" and hands your plugin a `<div>`) [7][8][9] |
| **Source mode** | "displays all Markdown syntax exactly as written" | plain-text CM6 buffer + syntax highlighting [7] |
| **Live Preview** | "shows formatted text inline while hiding most Markdown syntax" | CM6 view plugins + decorations over the syntax tree; syntax revealed at the cursor [3][7][10] |

Official cursor behavior quote: "When your cursor enters formatted content,
the underlying syntax becomes visible for editing" [7] — i.e. per-line reveal
(the HyperMD trick, re-implemented on CM6). Live Preview is
view state, not a separate document: the changelog's 1.15.0 note that
"Closing formatting tokens now include a `formatting-*-end` segment in their
syntax-tree node names" shows a first-class runtime syntax tree feeding both
rendering and editing [4].

In CM6 terms (docstrings verified from Forgejo source [10]):

| Decoration class | Docstring | Live-preview use |
|---|---|---|
| `mark` | "influences the styling of the content in its range" | bold/italic/code foreground styling while hidden |
| `widget` | "displays a DOM element at the given position" | rendered checkboxes, link icons, embed chips |
| `replace` | "replaces the given range with a widget, or simply hides it" | **hiding `**`, `==`, list markers; replacing `![[embed]]` with rendered content** |
| `line` | "can add DOM attributes to the line starting at the given position" | heading line sizing/weight; code-block line chrome |

Plus `EditorView.atomicRanges` — "used to provide ranges that should be
treated as atoms as far as cursor motion is concerned" (cursor skips hidden
markup) [11]. This quartet + atomic ranges **is** the complete mechanism
Obsidian's live preview is built from (its API even exports a "CodeMirror
`ViewPlugin` for Live Preview" — 11-01 note §A).

### A.3 How the editor is exposed to plugins (the API shape to port)

From obsidian.d.ts + developer docs (first-party):

| Seam | What it gives plugins | Itala analog |
|---|---|---|
| `Editor` abstract class (since 0.11.11; `transaction` since 0.13.0) | editor-agnostic surface: `getValue`/`setValue`, `getCursor`/`setCursor`, `getSelection`/`replaceSelection`, `replaceRange`, `getLine`/`lineCount`, `transaction(tx, origin)` — deliberately bridges CM5/CM6 | `EditorSurface` trait (11-01 note §F) |
| `Plugin.registerEditorExtension` (since 0.12.8) | "Registers a CodeMirror 6 `Extension`, or an array of Extensions"; dynamic reconfig by mutating the array + `Workspace.updateOptions()` | `register_editor_extension` — **the seam that makes the editor a plugin like everything else**; maps to ext-command-style grant/deny registration |
| `EditorSuggest` + `registerEditorSuggest` (since 0.12.17) | "live suggestions while the user is typing"; `onTrigger` decides per keystroke ("be mindful of performance... return null as early as possible"), then `getSuggestions` (async-capable) → `renderSuggestion`/`selectSuggestion` | editor-plugin suggest trait (autocomplete for `[[`, tags, blocks) |
| `registerMarkdownPostProcessor` | render-time extension **in reading mode** only | ext-render consults installed renderers (shipped) — same shape |
| `registerMarkdownCodeBlockProcessor` | fenced-code handler gets a `<div>`; **` ```query ` embeds ride this** (11-04 note §B.3) | ext-render claimed blocks (shipped) |
| `MarkdownRenderer.render` / `renderMarkdown` | "Renders Markdown string to an HTML element" — offline rendering for plugins (hover previews, embeds) | `MarkdownRenderer` port on the semantic render tree |
| `MarkdownFileInfo` StateField, "whether Live Preview is active" StateField | per-file editor state exposed to plugins | kernel-side document metadata (11-01 note §F) |
| Hover: `registerHoverLinkSource` + `page-preview` | hover-embed protocol | 11-04 note §F.8 already recommends copying |

### A.4 Tokenization/indexing pipeline (verification of the 11-04 finding)

Confirmed and sharpened: the 11-04 binary pass found `worker.js` (240 KB) as
the **markdown tokenize + index pipeline as a Web Worker** (marked-derived
parser; `tokenize` ×24, `index` ×92), feeding the `metadataCache` persisted
in IndexedDB (perf evidence in 11-04 §G). The editor and the index worker are
**separate processes** sharing one syntax tree vocabulary — the 1.15.0
changelog's syntax-tree node-name note applies to both [4]. Lesson: Itala's
ext-index catalog (shipped) already fills the metadataCache role; the editor
should consume the same parsed span model the index produces, rather than
parsing twice.

### A.5 Lessons for the Itala port (from A.1–A.4)

1. Modes are views over one document, not three products (A.2) — Itala: one
   buffer, three decoration/render configurations.
2. Ship source mode first, live preview as an incremental decoration layer on
   top — exactly Obsidian's sequence (A.1).
3. Expose the editor through mode-agnostic abstractions from day one
   (`Editor` interface survived a CM5→CM6 engine swap without breaking the
   plugin ecosystem) (A.3).
4. The extension seam (`registerEditorExtension`) is what made CM6 adoption
   survivable for plugins; design it before the editor, not after (A.3).
5. Keep indexing off the editor thread; one span model shared by editor and
   index (A.4).

## B. CodeMirror 6 — the port template (primary-verified this pass)

The 11-01 note's `[open: re-verify]` on codemirror.net is closed. Guide and
reference verified 2026-11-07; development continues on the self-hosted
Forgejo (org on GitHub archived 2026-04-15 — see 11-01 §B).

| Mechanism | What the docs say | Rust port |
|---|---|---|
| Immutable state | "the library's state representation is strictly functional—the document and state data structures are immutable"; old states kept because "having both the old and the new state available is often very useful when dealing with state changes" | immutable `Doc` + `State` values (ropey/crop snapshots) |
| Transactions | updates are transactions dispatched to the view, which "comput[es] a new state and synchroniz[es] what it is displaying"; document changes are `{from, to, insert}` specs that "conceptually all happen at once" — precise enough to "build undo history and collaborative editing outside the core" | `DocumentDelta { base_rev, edits }` (already sketched 11-01 §F) |
| StateField / StateEffect | "a function is called with the field's current value and the transaction, which should return the field's new value"; effects are typed messages a field inspects in `update` | derived-state reducers (parse tree, decoration sets) — mirrors Itala's rebuildable-derived-state class (ARCHITECTURE §5.2) |
| Facets | "an extension point" where multiple extensions provide inputs and a combiner merges them (highest-precedence, collected arrays, OR'd booleans); extensions nest as arrays, duplicates "only take effect once"; `Prec` + Compartments for runtime reconfiguration | `register_editor_extension` extension composition — precedence + dedup semantics to copy |
| View / rendering | the view renders only the visible **viewport** plus margin; writes on dispatch, measurement "in a separate measure phase, scheduled using requestAnimationFrame"; ViewPlugins "run an imperative component inside the view" and are auto-disabled if they crash | render-tree virtualization; plugin surface components with crash isolation (matches Itala's host-mediated plugin model) |
| Decorations | four classes (table A.2); provided as immutable RangeSets "that can be mapped across changes or rebuilt"; direct providers may alter block structure, indirect (viewport-dependent) may not do both | `Decoration { span, kind, payload }` over the semantic render tree |
| Atomic ranges | "Used to provide ranges that should be treated as atoms as far as cursor motion is concerned"; non-empty point ranges in RangeSets "are treated as atomic and shadow any ranges contained in it" [11][12] | cursor-motion rule over hidden spans |
| Parsing | Lezer incremental parsing; `@lezer/markdown` "produces Lezer-style compact syntax trees and consumes fragments of such trees for its incremental parsing" (it does not use the Lezer runtime); block parsing is line-based, inline per-character | tree-sitter-markdown as the incremental analog (§F) |

**`@lezer/markdown` extension design — the grammar seam to copy.**
`MarkdownExtension = MarkdownConfig | readonly MarkdownExtension[]` (nested
groups; the GFM bundle is exactly that). A `MarkdownConfig` provides:
`props` (node props), `defineNodes` (new node types: `name`, `block`,
`composite`, `style`), `parseBlock` (extra block parsers: composite / eager
leaf / observing leaf), `parseInline` (per-character parsers with
`before`/`after` precedence), `remove`, and `wrap` (mixed-language parsing).
GFM ships as extensions: Table, TaskList (`[ ]`/`[x]`), Strikethrough
(`~~`), Autolink; plus Subscript/Superscript/Emoji. **Wikilinks, frontmatter
blocks, highlights (`==`), and tags are all expressible as exactly these
shapes** — this is the extension point Itala's grammar extension for
Obsidian-flavored markdown should mirror as a Rust trait.

**`@codemirror/lang-markdown`** (v6.5.2, MIT) wraps it: `markdown(config)`
with `codeLanguages` (nested-language embedding in fenced blocks),
`extensions` (pass-through `MarkdownExtension` "to add to the parser" — the
official wikilink seam), `markdownKeymap` (`insertNewlineContinueMarkup` —
list/quote continuation; `deleteMarkupBackward`), `markdownLanguage`
(CommonMark + GFM + sub/superscript + emoji) [13].

**Collab:** `y-codemirror.next` (MIT) binds `Y.Text` to CM6 with shared
undo/redo and remote-cursor awareness [14] — the pattern for a future
`yrs` + rope bridge (11-01 §E.4). License: CodeMirror 6, Lezer, and
lang-markdown are all **MIT**.

## C. Monaco — surveyed, rejected

| Factor | Finding | Source |
|---|---|---|
| Origin | "The Monaco Editor is generated straight from VS Code's sources with some shims around services" | [15] |
| Tokenization | declarative **Monarch** tokenizers; "doesn't support TextMate grammars" natively | [15] |
| Heavy work | "Language services create web workers to compute heavy stuff outside of the UI thread" (fails on `file://`; needs http(s)) | [15] |
| Mobile | FAQ: supported in mobile browsers? — "No." | [15] |
| Markdown | not surfaced as a first-class language in the README; no decoration-driven live-preview story; positioned as "the fully featured code editor from VS Code" (models/URIs/providers) | [15] |
| License | MIT | [15] |

Verdict: IDE-scale machinery (worker per language service, virtual-FS of
models, LSP-ish provider model) with the wrong feature profile for a
markdown-first note app and a hard mobile gap. **Do not embed; do not port.**
Its only useful idea for Itala — tokenization off the UI thread — Itala
already has a better form of (ext-index worker analog, A.4).

## D. ProseMirror family and the block-model editors

**ProseMirror document model** (the paradigm split): "The document isn't a
blob of HTML, but a custom data structure that only contains elements that
you explicitly allow it to contain"; inline content is "a flat sequence,
with the markup attached as metadata to the nodes" (marks); edits are
*steps* on immutable documents enabling undo/collab; the schema is the
source of truth, so invalid documents cannot be represented. The guide's own
summing-up: the core is "more of a Lego set than a Matchbox car" [16].
This is a **structured-document paradigm, the inverse of Itala's
markdown-canonical architecture** (ADR-0006): PM cannot represent the
invalid markdown a user can type, and round-tripping PM → markdown → PM is
the lossy seam Obsidian deliberately avoided by staying source-first.

| Project | Built on | Model | License | Verdict for Itala |
|---|---|---|---|---|
| **Tiptap** | "built on top of ProseMirror" | headless rich-text framework; markdown import/export not core; "open source is published on GitHub under the MIT license" but advanced features (collab, comments, AI) are paid Pro/Cloud | MIT core + paid | skip as code; note the headless/extension-shape pattern [17] |
| **Milkdown** | "built on top of prosemirror and remark"; "A plugin-driven WYSIWYG markdown Editor, inspired by Typora" | markdown-in WYSIWYG, plugin-driven; active (12.1k stars, 3.4k commits) | MIT | the closest OSS to "Obsidian-style WYSIWYG" in the PM family, but still PM document-model — not a port source; Typora-style UX reference only [18] |
| **HyperMD** | "a set of CodeMirror add-ons" — **CodeMirror 5** era lineage; the project Obsidian's live preview conceptually descends from; no CM6 support | live-render while typing over plain text | MIT | historical reference only; maintenance signals conflict — GitHub API reports latest default-branch commit 2019-01-15 **[open: re-verify maintenance status]** [19] |
| **Editor.js** | own engine | "A block-style editor with clean JSON output" — JSON, not markdown | Apache-2.0 | skip — wrong canonical format [20] |
| **Lexical** (Meta) | own engine | "extensible text editor framework"; immutable state, plugin-based; markdown import/export exists | MIT | skip — DOM/structured model, markdown secondary [21] |
| **Slate** | own engine | "A completely customizable framework for building rich text editors"; "a pluggable implementation of contenteditable built on top of React"; nested tree model | MIT | skip [22] |

**Who best reproduces Obsidian-style inline editing today?** On plain CM6,
**atomic-editor** (MIT, active 2026-10, "CodeMirror 6 markdown editor with
Obsidian-style inline live preview" — 11-01 §D) remains the only open
reference implementing the full decoration pipeline without Obsidian code.
The CM5-era lineage (HyperMD) is dead-ended; the PM family solves a
different problem. **Conclusion unchanged and strengthened: the source-first
CM6 decoration model is the only proven open architecture for this UX.**

## E. Rust-native editor references — delta vs prior note §D

Only new facts; the 11-01 §D table stands for Helix, xi-editor, Lapce/floem.

| Project | Update since 2026-11-01 | Consequence |
|---|---|---|
| **gpui-kit** | Now a large, production-tested component kit: 19.8k stars, 2.8k commits; ships a **code editor with tree-sitter highlighting + LSP diagnostics/completion/hover**, "claiming stable performance at 200K lines"; AccessKit accessibility; WASM support; Apache-2.0 (docs CC BY 4.0); used for Longbridge Pro "from day one" | **Major**: the strongest available native-Rust editor building block for Route A; re-evaluate "build on iced/GPUI from scratch" — an editor component now exists (license clean) [23] |
| **Zed** | Markdown scope resolved: built-in `markdown preview: toggle` (separate rendered pane; `open_markdown_files_in_preview` option); **issue #15066 "Edit Markdown with Live Preview in a Single View" (render everything except under the cursor) is open** — i.e. even Zed does not have Obsidian-style live preview editing | Closes prior note's §D/§G open item: Zed is proof of GPUI editor craft, **not** of live-preview-in-Rust; the Itala live-preview gap remains unclaimed by anyone [24] |
| **Velotype** | License resolved: **Apache-2.0**; described as "A Rust + GPUI native Markdown editor with WYSIWYG and source editing modes," block-model; 633 stars, 121 commits, early-stage | Prior [open] closed; still watch, now usable as a **licensed** reference implementation to study (GPUI block editor) [25] |
| **xi-editor** | no change | "Rope Science" essays remain the canonical design reference for a Rust editor core (11-01 §D) [26] |

## F. Rust markdown parsing for the editor path

| Crate | Model | GFM/extensibility | Incremental? | License | Fit for live-preview decorations |
|---|---|---|---|---|---|
| **pulldown-cmark** | event stream (CommonMark + tables/footnotes/strikethrough/tasklists) | extension flags; no custom-syntax seam | no — re-parse | MIT | good for render path (shipped use); re-parse per keystroke only if bounded |
| **comrak** | full AST, 1:1 cmark translation | most complete GFM; wikilinks built-in (`wikilinks_title_after_pipe` etc.) | no — re-parse | BSD-2-Clause | render/index path; slow for hot path |
| **markdown-rs** (`markdown`) | "CommonMark compliant markdown parser in Rust with ASTs and extensions" (mdast via `to_mdast`); state-machine, `#![no_std]`; GFM/MDX/frontmatter/math opt-in; "100% safe Rust"; micromark/unified lineage (wooorm) | opt-in extension set; **no user-defined syntax seam** | no — re-parse | MIT | highest-fidelity parse for index/export; not a decoration engine |
| **tree-sitter-markdown** | incremental grammar (canonical: `tree-sitter-grammars`, active; crates.io publication stale — 11-01 §C) | injections + external tokens | **yes** | MIT | the only incremental option; the Rust analog of `@lezer/markdown` for the decoration pipeline |

Decision-grade reading: the CM6 pipeline is *incremental parse → syntax-tree
query → decoration set → mapped RangeSets*. In Rust the pieces are: rope
(ropey/crop) → tree-sitter-markdown incremental re-parse → decoration query
→ semantic render tree diff (the render tree is already mandated by the
pure-Rust note §F). If tree-sitter-markdown's grammar proves too coarse for
per-line reveal semantics, the fallback is CM6's own trick: line-based block
structure + bounded paragraph-level re-parse (what `@lezer/markdown` does
internally) — implementable on any parser, at the cost of owning the
incremental logic. Wikilink/frontmatter syntax must be a *grammar-level*
extension either way (lezer `MarkdownExtension` analog), not regex
post-passes, to keep hidden-markup ranges correct.

## G. Ranked recommendation for Itala

**Port (designs), embed (nothing today), skip — every recommendation licensed:**

| Rank | Source project | What to take | Where it lands in Itala | License |
|---|---|---|---|---|
| 1 | **CodeMirror 6** | the architecture: immutable state + transactions, StateField/StateEffect derived state, facet extension composition (precedence + dedup), 4 decoration classes + atomicRanges, viewport-only rendering with split write/measure phases, undo as mapped ChangeSets | editor core-plugin design; `EditorSurface`/`Decoration`/`DocumentDelta` traits (11-01 §F); ARCHITECTURE §6.4 hot path | MIT [10] |
| 2 | **@lezer/markdown + lang-markdown** | `MarkdownExtension` config design (defineNodes/parseBlock/parseInline/wrap, nested extension groups) as the Rust grammar-extension trait; keymap semantics (`insertNewlineContinueMarkup`) | itala-note parsing + editor plugin's Obsidian-flavored markdown (wikilinks, frontmatter, `==`, tags) as grammar extensions, not regexes | MIT [13] |
| 3 | **Obsidian (API surface, not code)** | plugin seams: `registerEditorExtension` analog (dynamic reconfig via array + update), `EditorSuggest` (per-keystroke trigger with early-null perf rule), `registerMarkdownPostProcessor`/`CodeBlockProcessor` → already mirrored by **ext-render claimed blocks (shipped)**, `MarkdownRenderer` for offline renders, hover-link protocol | `itala-plugin-api` editor group; future WASM host exposes `register_editor_extension` as a capability-gated call; ext-command-style grant/deny per extension | proprietary API shape; free to imitate [7][8] |
| 4 | **gpui-kit** | native editor surface component (tree-sitter, a11y via AccessKit, WASM-capable) as Route A starting point instead of from-scratch iced/GPUI editor | MVP-β desktop shell spike; editor plugin's surface implementation | Apache-2.0 [23] |
| 5 | **atomic-editor** | working open-source reference for the exact live-preview decoration pipeline on CM6 (what hides when, cursor-reveal behavior, widget lines) | spec/behavior reference for the Itala editor plugin; port semantics, not code | MIT [27] |
| 6 | **Velotype** | block-model + GPUI editing approach; watch as proof of native WYSIWYG feasibility | Route A prior art | Apache-2.0 [25] |
| 7 | **y-codemirror.next** | collab binding pattern (Y.Text ↔ editor, shared undo) | future sync milestone via `yrs` | MIT [14] |
| 8 | **xi-editor "Rope Science"** | buffer/rope/incremental theory (unchanged from prior note) | editor core design reading | prior note §D [26] |

**Skip:** Monaco (wrong profile, no mobile, §C); ProseMirror/Tiptap/Milkdown
as code (document-model paradigm conflicts with markdown-canonical ADR-0006;
Tiptap's paid-feature split; §D); Editor.js/Lexical/Slate (JSON/DOM models,
§D); HyperMD (CM5-dead-end, §D); CodeMirror 5/legacy anything (Obsidian
removed it for a reason, A.1).

**Sequencing note:** Itala's editor plugin should ship **source mode first,
live preview as a decoration layer on the same buffer** (Obsidian's actual
sequence, A.1), with the `register_editor_extension` seam and the
ext-render/ext-index span model defined before the editor plugin is written —
so the WASM plugin host (M5) can hand out editor extensions exactly the way
Obsidian's ecosystem grew on `registerEditorExtension`.

## REA static-analysis evidence (filled by orchestrator)

**Method:** REA MCP `analyze_javascript_application`, 2026-11-07 — static
parse + semantic graph only, **nothing executed**. Every analysis returned
**0 parse failures**. Evidence IDs are retained in-session for later paging
or export.

| Artifact | Identity | SHA-256 | Parsed | Result |
|---|---|---|---|---|
| `@codemirror/state` | npm **6.7.6** | `e2fb90cb…` | 4 JS, 428 KB, 42,787 AST nodes | clean inventory — the port template's core package pinned |
| `@codemirror/view` | npm **6.43.15** | `f62235fb…` | 4 JS, 1.18 MB, 146,270 AST nodes | clean inventory; call-flow 2,237 / data-flow 24,947 retained relations — the decoration/ViewPlugin layer is ~2.8× the state package by bytes of real code |
| `@lezer/markdown` | npm **1.8.1** | `dce25e74…` | 16 JS, 398 KB, 50,433 AST nodes | clean inventory — the grammar-seam package pinned |
| `obsidian.asar` (Obsidian **1.14.4** Flatpak) | asar digest **matches the 11-04 note's `146ef847…` recording** — same artifact, chain re-verified | `146ef8470d8c…b142b92f` (full inventory) | `worker.js`: 1 JS, 239,777 B, 75,861 AST nodes | **166 webpack modules recovered** from the index worker |

- **`worker.js` finding (sharpening A.4):** the 240 KB markdown
  tokenize/index worker is a webpack bundle of ~166 internal modules — a
  genuine multi-module pipeline, not a script. Module paths are
  minifier-mangled (no original filenames), so the span model at the *name*
  level was not recovered; the structure count and zero-failure parse are
  the evidence.
- **Residual scope — recorded, not guessed:** the 3.9 MB minified `app.js`
  exceeded the 30 s MCP client window (as did the whole `node_modules` tree
  in one call; scope was reduced to per-package to fit). Which decoration /
  ViewPlugin structures Obsidian's live-preview extensions instantiate, and
  which `@lezer/markdown` extension set it configures, therefore remain
  **[open]** — the 11-04 note's grep triage is still the only `app.js`
  evidence. A follow-up pass with a longer analysis window can close this;
  the retained parent Evidence IDs are `ev_5da113ed…` (asar +
  `worker.js`), `ev_90801f99…` / `ev_675e4ce4…` (view),
  `ev_928f9bc4…` / `ev_39ab7420…` (state), `ev_764efacd…` /
  `ev_bb38c28b…` (lezer/markdown).
- **Consequence for §G:** the versions recommended for pinning
  (`codemirror` 6.0.2 family, `@lezer/markdown` 1.8.1) are now
  digest-recorded artifacts — Route B embedding, and any future
  version-compare of an upstream bump, has a pinned baseline to diff
  against.

## Sources

Web sources verified 2026-11-07. In-repo prior notes cited as (in-repo).

1. Obsidian forum — "WYSIWYG editor is now available for insider testing"
   (new Live Preview mode; built by Licat) —
   https://forum.obsidian.md/t/wysiwyg-editor-is-now-available-for-insider-testing/23879
2. Obsidian forum — "Vim support for the new editor (CodeMirror 6)"
   (2021-07-31) —
   https://forum.obsidian.md/t/vim-support-for-the-new-editor-codemirror-6-neovim-libvim-or-something-else/21803
3. Obsidian blog — "Live Preview update" (2021-12-15, 0.13) —
   https://obsidian.md/blog/live-preview-update/
4. Obsidian changelog — https://obsidian.md/changelog/ (1.14.x–1.15.x,
   syntax-tree node names in 1.15.0) and
   https://obsidian.md/changelog/page/18 (0.13-era: legacy editor toggle,
   default editing mode) — page/18 quote search-verified **[open: re-verify
   exact wording]**
5. Obsidian 1.0 (2022-10) release discussion —
   https://www.reddit.com/r/ObsidianMD/ (v1.0.0 announcement thread);
   changelog landing https://obsidian.md/changelog/
6. Obsidian blog — "Goodbye legacy editor" (2023-11-02; removal in v1.5,
   "we will be completely removing CodeMirror 5") —
   https://obsidian.md/blog/goodbye-legacy-editor/
7. Obsidian Help — "Views and editing mode" (raw source,
   obsidianmd/obsidian-help) —
   https://raw.githubusercontent.com/obsidianmd/obsidian-help/master/en/Editing%20and%20formatting/Views%20and%20editing%20mode.md
8. Obsidian developer docs — `Plugin.registerEditorExtension` —
   https://raw.githubusercontent.com/obsidianmd/obsidian-developer-docs/main/en/Reference/TypeScript%20API/Plugin/registerEditorExtension.md
9. Obsidian developer docs — `Plugin.registerMarkdownPostProcessor` —
   .../Plugin/registerMarkdownPostProcessor.md ;
   `Plugin.registerMarkdownCodeBlockProcessor` —
   .../Plugin/registerMarkdownCodeBlockProcessor.md (same repo/path)
10. CodeMirror 6 system guide — https://codemirror.net/docs/guide/ ;
    Forgejo source docstrings —
    https://code.haverbeke.berlin/codemirror/view/raw/branch/main/src/decoration.ts
11. `EditorView.atomicRanges` docstring —
    https://code.haverbeke.berlin/codemirror/view/raw/branch/main/src/editorview.ts
12. RangeSet point-range atomicity — https://codemirror.net/docs/ref/
    (@codemirror/state section)
13. @codemirror/lang-markdown (v6.5.2, README as primary artifact) —
    https://www.npmjs.com/package/@codemirror/lang-markdown
14. y-codemirror.next — https://www.npmjs.com/package/y-codemirror.next
15. Monaco Editor README/FAQ — https://github.com/microsoft/monaco-editor
16. ProseMirror guide — https://prosemirror.net/docs/guide/
17. Tiptap introduction — https://tiptap.dev/docs/editor/introduction
18. Milkdown — https://github.com/Milkdown/milkdown
19. HyperMD — https://github.com/laobubu/HyperMD (last-commit via GitHub API:
    2019-01-15 on default branch — conflicts with release history **[open]**);
    CodeMirror 5 legacy status — https://codemirror.net/5/
20. Editor.js — https://github.com/codex-team/editor.js
21. Lexical — https://github.com/facebook/lexical
22. Slate — https://github.com/ianstormtaylor/slate
23. gpui-kit — https://github.com/longbridge/gpui-kit
24. Zed markdown docs — https://zed.dev/docs/languages/markdown ;
    open gap: https://github.com/zed-industries/zed/issues/15066
25. Velotype — https://github.com/manyougz/velotype ;
    announcement: https://users.rust-lang.org/t/140046
26. xi-editor retrospective (in-repo prior note citation) —
    https://raphlinus.github.io/xi/2020/06/27/xi-retrospective.html
27. atomic-editor — https://github.com/kenforthewin/atomic-editor (11-01 §D)
28. In-repo: `docs/research/2026-11-01-obsidian-style-editor-in-rust.md`
    (obsidian.d.ts quotes, routes, Rust building blocks);
    `docs/research/2026-11-04-obsidian-what-else-to-adapt.md` (worker.js
    tokenize/index binary evidence, metadataCache, plugin-API groups);
    `docs/research/2026-11-01-pure-rust-feasibility.md`; `docs/ARCHITECTURE.md`.
29. @lezer/markdown (v1.8.1, README) —
    https://www.npmjs.com/package/@lezer/markdown
30. markdown-rs — https://github.com/wooorm/markdown-rs
31. REA static-analysis evidence (2026-11-07, table in §REA) — REA MCP
    `analyze_javascript_application` over npm `@codemirror/state` 6.7.6,
    `@codemirror/view` 6.43.15, `@lezer/markdown` 1.8.1, and the installed
    Flatpak `obsidian.asar` (md.obsidian.Obsidian 1.14.4, digest matching
    the 11-04 note's recording); digests and retained Evidence IDs in-section

## Unverified

- **HyperMD maintenance status [open]** — GitHub API reports the latest
  commit on the default branch as 2019-01-15, which conflicts with the
  project's later release history; treat "CM5-era, unmaintained" as
  directionally right but re-verify before citing a specific date.
- **Obsidian 0.13-era changelog exact wording [open: re-verify]** — the
  "Legacy Editor option" quote was search-verified against
  obsidian.md/changelog/page/18 but the paginated page was not fetched
  directly this pass.
- **Obsidian 0.13.x exact minor version that first shipped Live Preview**
  (0.13.0 vs later .x) [open] — the blog pins 0.13 (2021-12-15); the exact
  insider→public version boundary needs the historical changelog pages.
- **Obsidian Live Preview internals** (which decorations Obsidian's own
  extensions emit) — deliberately not guessed; the REA static pass covered
  the index worker (166 modules, §REA) but `app.js` — the renderer holding
  the live-preview extensions — exceeded the analysis client window and
  remains **[open]**; the instrument and pinned baseline are ready.
- **ProseMirror license (MIT)** — recorded from ecosystem knowledge, repo
  not primary-fetched this pass; low risk.
- **pulldown-cmark/comrak versions** — carried from the 2026-11-01 note §D
  (already audited); no re-verification this pass.
