# Architecture

> **Audience:** a contributor about to make their first change.
> **Scope:** *how* Itala is built — the layering, the crate graph, the kernel and plugin design, the data model, and the key data flows. For *what* the product does, see the [roadmap](./ROADMAP.md) for milestone direction; for *why* specific choices were made, see the [decision records](./adrs/).

## Status

Itala is **greenfield with M0 through M5 landed**: the `itala-kernel` (shared types, event bus, VFS port, config registry, capability policy, manifest model, durable `Kernel`, **history port**, **link-occurrence lookup port**, **search-store port**, **`WasmRuntime` port**), `itala-plugin-api` (experimental versioned contract: the native `Plugin`/`PluginContext` interface **and the WIT worlds of the M5 extension surfaces**), `itala-plugin-host` (discovery, loading, panic-contained lifecycle calls, capability checks + audit, **signed `.italapkg` install with durable grant records, and the curated signed index — catalog verification, HTTPS fetch, name resolution**), **`itala-wasmtime`** (the wasmtime adapter behind the kernel's `WasmRuntime` port: WIT component instantiation with fuel/deadline/memory budgets and typed failures), `itala-vfs-fs` (local-filesystem adapter with file watching), **`itala-note`** (note data model, frontmatter parser, M2 document engine: parse, render IR, link extraction, layered resolver), **`itala-vault`** (vault lifecycle, note CRUD, history integration, move rewrites through the injected link-occurrence lookup), **`itala-graph`** (M3 link index: projections persisted via the graph-store port, resolver-aligned edges, backlinks, unlinked mentions, reconcile-on-open + event maintenance), **`itala-search`** (M4 search context: Markdown → search-document extraction, inverted-index queries with phrases/prefixes/field filters and BM25 ranking, fuzzy quick-open, reconcile-on-open + event maintenance), and **`itala-store-files`** (JSON-on-Vfs derived-state adapters — history, graph, and search — ADR-0004 §3) are implemented and verified end-to-end through the M1–M5 integration suites. The **M5 extension surfaces — tool, exporter, command, renderer — ship as WASM components** with first-party proving plugins under `plugins/` (`plugin run`, `itala export`, `plugin exec`, `doc render`). The first shell — **`apps/itala-cli`** (clap+tokio, MVP-α) — is wired through every port, including the `notes`/`history`/`doc`/`graph`/`search`/`find`/`plugin`/`export` command families. Still to land: the post-MVP shells, and the M5 [dogfooding gate](./DOGFOOD-M5.md). CRDT evaluation is deferred until synchronization or collaboration requires it. This document remains the blueprint code is built and reviewed against; sections describing unbuilt parts are marked *(target)*. As code lands, this doc is updated to reflect *what is* rather than only *what is intended*. Phasing lives in the [roadmap](./ROADMAP.md); this doc is deliberately phasing-agnostic.

---

## 1. System overview

Itala is a **hexagonal** (ports & adapters) system with a thin **kernel** at the center, a set of independent **bounded contexts** built on it, **adapters** that implement ports for specific technologies, and **shells** that wire everything together for a platform. The kernel, core bounded contexts, and plugin host form the non-replaceable framework. Their technology-specific adapters and extension surfaces are replaceable as their contracts mature. Alongside the core sits a **plugin host** that lets third-party code extend the system through an initially experimental, versioned **plugin API**.

Two communication mechanisms are used, and only two:

- **Direct trait and port calls** — for request/response work and durable operations, including the performance-critical hot path (keystroke → editing transaction → parse → render).
- **Event bus** — for asynchronous, decoupled notifications between contexts and plugins (`NoteSaved → re-index`, `NoteRenamed → refresh backlinks`). Durable state never relies on an event being retained forever.

Bounded contexts **never call each other directly**. They depend on the kernel and communicate with the rest of the system through events or shell-level orchestration against kernel ports. This keeps the dependency graph a strict DAG and lets each context evolve independently without claiming that core product semantics are third-party replaceable on day one.

```mermaid
flowchart TB
    subgraph Shells["Shells — platform entry points"]
        CLI["itala-cli<br/>(MVP-α)"]
        Desktop["itala-desktop — native Rust UI<br/>(MVP-β, target; iced or GPUI — ADR-0008)"]
        Web["itala-web — WASM<br/>(post-MVP, target)"]
        Mobile["iOS / Android — native shells<br/>+ core via itala-ffi (UniFFI)"]
    end

    subgraph Plugins["Plugins — sandboxed WASM components (M5)"]
        direction LR
        P1["Tool / Command"]
        P2["Exporter / Renderer"]
        P3["Future: Editor / Theme"]
        P4["Future: Storage / Sync / Search / AI"]
    end

    subgraph Contexts["Bounded contexts — core, non-replaceable"]
        Vault["itala-vault"]
        Note["itala-note<br/>(shipped, incl. M2 document engine)"]
        Graph["itala-graph<br/>(shipped in M3)"]
        Search["itala-search<br/>(shipped in M4)"]
    end

    subgraph Adapters["Adapters — replaceable ports & implementations"]
        VfsFs["itala-vfs-fs<br/>(local FS)"]
    end

    Kernel["<b>itala-kernel</b><br/>IDs · errors · event bus<br/>VFS port · config · capabilities<br/>WasmRuntime port (M5)"]
    Host["itala-plugin-host<br/>+ itala-plugin-api (experimental, versioned)<br/>+ itala-wasmtime (engine adapter, M5)"]

    %% dependency direction: arrows point downward to what they depend on
    Shells --> Contexts
    Shells --> Adapters
    Shells --> Host
    Contexts --> Kernel
    Adapters --> Kernel
    Host --> Kernel
    Plugins -.->|plugin API| Host

    %% decoupled context notifications flow through the bus in the kernel
    Contexts -.->|events| Kernel
```

**Dependency rule:** arrows may only point *downward* in the diagram. Nothing depends on a shell; contexts depend only on the kernel; adapters depend only on the kernel's port traits; plugins depend only on the plugin API. This rule is enforced in review and is the single most important invariant in the codebase.

---

## 2. Crate map

Itala is a single Cargo workspace (`members = ["crates/*", "apps/*", "plugins/*"]`) with `unsafe_code = "forbid"` and `missing_docs = "warn"` at the workspace level. Libraries (kernel, plugin api/host, contexts, adapters) live under `crates/`; platform entry points (shells) live under `apps/`; first-party proving plugins (one per extension surface) live under `plugins/`. The decomposition:

```text
crates/
  itala-kernel/          # non-replaceable core: types, event bus, VFS port, config, capabilities, history + graph-store + link-lookup + search-store ports, WasmRuntime port + resource budgets (M5)
  itala-plugin-api/      # versioned experimental surface: native contract + the WIT worlds (M5); stability follows surface proof
  itala-plugin-host/     # discovery, lifecycle, capability policy/audit, .italapkg install, curated signed index (M5)
  itala-wasmtime/        # adapter: the wasmtime engine behind the WasmRuntime port — component instantiation, budgets, typed failures (M5)
  itala-vault/           # bounded context: vault management (shipped in M1)
  itala-note/            # bounded context: canonical note model (shipped M1), document engine (shipped M2)
  itala-store-files/     # adapter: JSON-on-Vfs for derived-state ports (history M1, graph M3, search M4)
  itala-graph/           # bounded context: link index, backlinks, unlinked mentions (shipped M3)
  itala-search/          # bounded context: full-text search, quick-open (shipped M4)
  itala-vfs-fs/          # adapter: local-filesystem VFS backend
  itala-ffi/             # adapter (target): UniFFI surface for native mobile shells — no logic, only type flattening (ADR-0008)

plugins/                 # first-party proving plugins, one per M5 surface (tool, exporter, command, renderer) + adversarial fixtures
  word-count/ export-txt/ cmd-outline/ render-box/ fixture-{hello,stale,loop,hog}/

apps/
  itala-cli/             # shell: CLI entry point (clap) — MVP-α (shipped in M1; graph M3; search/find M4; plugin/export/index families M5)
  itala-desktop/         # shell (target): native Rust UI — MVP-β (iced or GPUI chosen at kickoff; ADR-0008)
  itala-web/             # shell (target): WASM — post-MVP
```

| Crate | Depends on | Depended on by | Responsibility |
|-------|-----------|----------------|----------------|
| `itala-kernel` | (external only) | everything | Shared primitives: ID/error types, the event bus, the VFS port trait, config registry, capability definitions, plugin manifest model, durable `Kernel` orchestrator, **history port** (M1), **graph-store and link-occurrence-lookup ports** (M3), **search-store port** (M4), **`WasmRuntime` port with per-invocation `ResourceBudget`** (M5). The only crate a context or adapter may import. |
| `itala-plugin-api` | `itala-kernel` | plugins, `itala-plugin-host` | The versioned contract plugins see: the native interface plus the **WIT worlds** for the M5 surfaces (`wit/plugin.wit`; `HOST_API_VERSION` 0.2.0, still experimental). Its later compatibility policy is documented before declaring 1.0. |
| `itala-plugin-host` | `kernel`, `plugin-api` | shells | Discovery, lifecycle, panic containment, capability policy/audit, and — since M5 — third-party WASM plugin loading through the runtime port, signed `.italapkg` install with durable TOFU/grant records, and the curated signed index (catalog verify, HTTPS fetch, resolution). |
| `itala-wasmtime` | `itala-kernel` | `itala-plugin-host` | The wasmtime adapter behind the `WasmRuntime` port (ADR-0008): instantiates WIT components with no WASI imports, enforces the budget triple (fuel, epoch deadline, memory cap), and maps engine failures to the kernel's typed `WasmError`s. The only crate that touches wasmtime. |
| `itala-vault` | `itala-kernel`, `itala-note` | shells | Vault create/open, note CRUD, snapshot-on-save history integration, and move rewrites served by an injected `LinkOccurrenceLookup` (the graph index; M1 standalone scan as fallback). |
| `itala-note` | `itala-kernel` | `itala-vault`, `itala-graph`, `itala-search`, shells | Canonical Markdown note model, YAML frontmatter parsing, and the M2 document engine: parse, rendering IR, link extraction, layered link resolver. |
| `itala-graph` | `itala-kernel`, `itala-note` | shells | The M3 link graph: persisted per-note link projections, resolver-aligned edge map (backlinks, outgoing, unresolved, orphans), unlinked mentions; reconcile-on-open plus event-driven maintenance; implements the kernel's `LinkOccurrenceLookup` for move rewrites. |
| `itala-search` | `itala-kernel`, `itala-note` | shells | The M4 search context: Markdown → search-document extraction (title/body/tags/file fields, token positions, source spans), a pure inverted index (multi-term AND, phrases, prefixes, `title:`/`file:`/`tag:` filters, BM25 ranking, snippet windows, fuzzy quick-open); per-note opaque payloads through the search-store port; reconcile-on-open plus idempotent event maintenance. |
| `itala-store-files` | `itala-kernel` | shells | JSON-on-Vfs adapter for derived-state ports (`DynHistoryStore` since M1, `DynGraphStore` since M3, `DynSearchStore` since M4). |
| `itala-vfs-fs` | `itala-kernel` | shells | Local-filesystem VFS implementation + file watching. |
| `itala-ffi` *(target)* | kernel, contexts | native mobile shells | Thin UniFFI foreign-function surface; every decision stays in the core — wrappers only flatten types and forward calls (ADR-0008). |
| `itala-cli` | contexts, adapters, host | (top-level binary) | `clap`-based CLI; the first shipped shell (MVP-α). |

> **Where does new code go?** A shared primitive → `itala-kernel`. A user-visible capability required for the coherent first-party product → a bounded context. A technology-specific implementation of a port → an adapter. A platform entry point → a shell under `apps/`. A proven extension that third parties can ship independently → a plugin, against `itala-plugin-api` only.

---

## 3. The kernel

The kernel is intentionally small. Together with the core bounded contexts and plugin host it forms the non-replaceable framework; the kernel itself provides five things.

### 3.1 Shared types

- **IDs:** `ULID` (see [ADR backlog](./adrs/README.md#candidate-adrs-to-be-written-as-decisions-crystallize)) for notes and other entities; lexicographically sortable, no coordination required.
- **Paths:** `camino::Utf8PathBuf` — UTF-8 paths throughout, avoiding OS-string friction across platforms (including the WASM target).
- **Strings:** `smol_str::SmolStr` for cheaply-cloned identifiers.
- **Errors:** a base `itala_kernel::Error` (via `thiserror`); each crate defines its own typed error that integrates with it. See [§7.1 Error strategy](#71-error-strategy).
- **Checksums:** `blake3` content hashes for integrity and dedup.

### 3.2 Event bus

The bus is the default decoupled cross-context notification channel. It is an in-process, typed pub/sub backed by bounded broadcast queues. Delivery is **best effort to active subscribers**: a subscriber that falls behind receives an explicit lag error and must reconcile from canonical Markdown or durable state. Events are not a durable log and are not described as at-least-once. Handlers remain idempotent because duplicate notifications and rebuilds are valid. Events are async; the hot path does not round-trip through the bus. [ADR-0007](./adrs/0007-best-effort-event-delivery.md) defines this contract.

Representative events *(the enum is non-exhaustive and grows with milestones)*:

| Event | Emitted by | Reacted to by |
|-------|-----------|---------------|
| `VaultOpened` | vault | all contexts (warm caches) |
| `NoteSaved { id }` | note | search (re-index), graph |
| `NoteChanged { id }` | note (editor hot path, debounced) | live views |
| `NoteRenamed { from, to }` | vault | search (evict old id, index the destination), graph (refresh derived link index) |
| `NoteDeleted { id }` | vault | search, graph (eviction) |
| `LinksUpdated { id }` | graph | live backlink panes |
| `IndexRebuildRequested` | — (reserved for shells/plugins requesting repair; the CLI's `search rebuild` performs the rebuild directly — no event flood) | search (discard + rebuild) |
| `PluginLoaded { id }` | plugin host | contexts that requested a capability |
| `ConfigChanged { key }` | config registry | live views, plugins with config-driven behavior |
| `StorageChanged { domain, backend }` | shell (vault-open wiring) | contexts that hold a storage backend (schedule vault reopen; see [ADR-0004](./adrs/0004-derived-state-storage-strategy.md)) |

### 3.3 VFS port

The Virtual File System is the storage abstraction. Storage backends (local FS, S3, IndexedDB, WebDAV) are adapters implementing this trait; vaults and contexts see only the port, so the physical storage is swappable without touching any context.

```rust
// itala-kernel — illustrative shape, not final
#[async_trait]
pub trait Vfs: Send + Sync {
    async fn read(&self, path: &VfsPath) -> Result<Bytes>;
    async fn write(&self, path: &VfsPath, data: Bytes) -> Result<()>;
    async fn list(&self, dir: &VfsPath) -> Result<Vec<DirEntry>>;
    async fn stat(&self, path: &VfsPath) -> Result<Metadata>;
    async fn rename(&self, from: &VfsPath, to: &VfsPath) -> Result<()>;
    async fn remove(&self, path: &VfsPath) -> Result<()>;
    /// Reactive stream of external changes (file watcher on local FS).
    fn watch(&self, dir: &VfsPath) -> BoxStream<'static, VfsEvent>;
}
```

The local-filesystem adapter is built on the `notify` / `notify-debouncer-full` crates for change watching.

### 3.4 Configuration registry

A typed, layered config store (defaults → vault `.itala/` config → runtime overrides). Plugins and contexts register their config schemas; the registry validates and provides change notifications.

### 3.5 Capability system

The capability system defines which host operations a plugin may request. A capability is a named, revocable grant (e.g., `vault.read`, `vault.write`, `network.outbound`, `search.index`, `ui.panel`). Plugins **declare** required capabilities in their manifest; the user **grants** them at install (the durable install record is the grant source of truth); the host checks every privileged host call and records usage in an audit log. For WASM plugins (shipped at M5) these checks are a security boundary — the runtime imports no WASI and grants no ambient authority; for trusted native components they remain policy and audit. This is detailed in [§4.4](#44-capabilities--permissions) and [ADR-0005](./adrs/0005-plugin-trust-and-rollout.md).

---

## 4. Plugin system

Extensibility is a defining feature, but a usable first-party product comes first. Core bounded contexts provide stable product semantics; adapters provide technology-specific implementations; plugins expose proven extension surfaces. Initial third-party surfaces in M5 are WASM tools, commands, exporters, and renderers. Alternative editors, themes, storage backends, sync transports, search engines, AI providers, and additional runtimes remain long-term surfaces rather than promises that every internal interface is already public API.

### 4.1 Plugin types

| Type | Rollout | Description |
|---|---|---|
| Tool | M5 initial | Acts on notes through a deterministic input/output contract and later composes in Studio. |
| Exporter | M5 initial | Adds new export formats or templates. |
| Command | M5 initial | Adds CLI subcommands or command-palette actions. |
| Renderer | M5 initial | Adds custom inline or block rendering with explicit accessibility metadata. |
| Editor | Future | Extends or replaces the note editor after the desktop contract is proven. |
| Theme | Future | Supplies constrained visual tokens and styling rules. |
| Storage | Future | Implements a VFS backend (local, S3, IndexedDB, WebDAV). |
| Sync | Future | Provides a sync transport and conflict resolver. |
| Search | Future | Implements the search index and query interface (full-text, semantic). |
| AI Provider | Future | Implements the LLM/embedding provider trait. |

### 4.2 Manifest & lifecycle

Each plugin ships a `plugin.toml` manifest declaring its ID, version, API-compatibility range, required capabilities, and provided types. The host drives a fixed lifecycle — **initialize → activate → (config-change) → deactivate**. Native M0 lifecycle panics are caught at host call boundaries so ordinary failures do not terminate the process, but native code remains trusted and cannot be isolated from arbitrary process corruption. WASM plugins provide the stronger M5 isolation boundary.

Plugin runtime policy is deliberately narrow:
- **Trusted native Rust** — compile-time-registered first-party components used by M0–M4. Capability checks provide policy and audit, not a security sandbox.
- **WebAssembly components** — the M5 runtime and default for third-party code, portable and denied ambient authority.
- **Additional native or scripting runtimes** — future options only if concrete use cases justify their larger trust and maintenance surface.

### 4.3 Sandboxing & ABI — shipped at M5

WASM plugins run as **components** against the WIT worlds in
`itala-plugin-api/wit/plugin.wit` (`HOST_API_VERSION` 0.2.0, experimental),
with **no WASI imports** — no ambient filesystem, network, or process access;
every privileged operation crosses the typed host boundary, where capability
policy and audit apply. The runtime is a **port** (`itala-kernel::wasm`)
whose first adapter is `itala-wasmtime` (jco-transpiled components or wasmi
remain future adapters for the web; mobile shells do not host plugins at
launch — ADR-0008). Every guest instantiation carries a
`ResourceBudget` — **fuel** (100 M by default, the deterministic first line
of defense), an **epoch deadline** (5 s wall-clock backstop), and a
**64 MiB memory cap** — and exhausting any of them is a typed
`WasmError::FuelExhausted` / `DeadlineExceeded` / `MemoryLimitExceeded`,
never a hang or a process death; the runtime stays reusable afterward
(`crates/itala-wasmtime/tests/limits.rs` pins this against loop and
memory-hog guests). Distribution is local-first: signed `.italapkg` files
install with consent and durable TOFU/grant records, and the curated
**signed index** resolves names to packages over HTTPS under a root-key →
catalog → publisher → package → hash verify chain where every broken link
is typed and writes nothing. Compatibility remains experimental until the
initial surfaces have multiple real implementations; a concrete
compatibility and deprecation policy is required before plugin API 1.0.

### 4.4 Capabilities & permissions

- Plugins **declare** required capabilities in `plugin.toml`.
- Users **grant** capabilities at install (and can revoke later).
- The host **mediates** every privileged call and **audits** usage.
- These checks form a security boundary only for runtimes, such as WASM, that cannot bypass the host. For trusted native plugins they are policy and observability controls.
- A future registry may distribute signed revocation advisories for compromised versions; automatic remote disabling is not part of the initial extension system.

### 4.5 Inter-plugin communication

- **Event bus** — loose coupling for cross-cutting concerns (note saved, file renamed).
- **Capability resolution** — a plugin can request another plugin's service ("give me the active search index"); the host resolves and enforces permissions.
- No plugin ever holds a direct reference to another plugin; the host is always in between.

---

## 5. Data model

### 5.1 Entities

- **Note:** `ULID` identifier · canonical `VfsPath` · frontmatter (`YAML`) · Markdown body · timestamps (created/updated) · `BLAKE3` checksum.
- **Link:** source note · target (note id | URL | block ref) · link type · source position · display text.
- **Vault:** root URI · configuration · installed-plugins list.

Invariants: the persisted Markdown file is the canonical source of truth. A note's checksum is recomputed on every persisted change; frontmatter is authoritative for metadata and the Markdown body is authoritative for prose. Parsed syntax trees, editor transactions, indexes, recovery journals, and any future CRDT state are subordinate working or derived representations. They must reconcile with external file edits and project accepted changes back to Markdown (see [§6.2](#62-save--index) and [ADR-0006](./adrs/0006-markdown-canonical-source.md)).

### 5.2 On-disk layout

A vault is plain Markdown by default — openable, editable, and portable without Itala:

```text
my-vault/
├── .itala/                 # itala-owned metadata (not user content)
│   ├── config.toml         # incl. [plugins] index/root_key overrides (M5)
│   ├── plugins/            # installed plugins + registry.json (M5)
│   ├── index/notes/        # per-note search documents (rebuildable; files backend, M4)
│   ├── graph/notes/        # per-note link projections (rebuildable; files backend)
│   └── history/            # local version history
├── Notes/
│   ├── Welcome.md          # .md + optional YAML frontmatter
│   └── Ideas/
│       └── Mornings.md
└── Assets/
```

The contents of `.itala/` have two durability classes:

- **Rebuildable derived state** — search indexes, graph indexes, caches, and other projections may be deleted and rebuilt from canonical Markdown.
- **Durable application state** — configuration, capability grants, plugin installation records (`registry.json`: TOFU fingerprints + consented grants), local history, and recovery journals are not reconstructable from current note content and must be backed up or migrated safely.

Corruption recovery may discard only the rebuildable class automatically. The application must never describe all of `.itala/` as disposable.

---

## 6. Key data flows

### 6.1 Startup

1. Shell parses args/env (e.g., `clap` in the CLI) and resolves the target vault URI.
2. Shell constructs the kernel: event bus, config registry, capability registry.
3. The VFS adapter for the vault's backend is instantiated and the vault is opened.
4. Contexts (vault, note, graph, search) are constructed with the VFS and bus, and subscribe to events.
5. The plugin host scans `.itala` for installed plugins, verifies manifests, loads and activates each.
6. The bus emits `VaultOpened`; contexts warm caches; the shell presents the surface.
7. Durability: a graceful shutdown flushes pending Markdown writes, durable application state, and rebuildable indexes so the next start resumes consistently.

### 6.2 Save → index

1. The writing surface applies an editing transaction to the in-memory document model (synchronous, on the hot path).
2. The note context debounces and persists canonical Markdown to the VFS, recomputing the `BLAKE3` checksum. External file changes are reconciled explicitly rather than silently overwritten.
3. `NoteSaved { id }` is published on the bus.
4. The search context (`itala_search::Search::handle_event`, pumped by `Search::spawn`) re-extracts and re-persists the note's search document; the graph (`itala_graph::Graph::handle_event`, pumped by `Graph::spawn`) refreshes its projection and publishes `LinksUpdated` for every note whose link state changed. Short-lived processes (the CLI) skip the subscriber and reconcile on open instead: `Graph::open`/`Search::open` trust stored records whose len + mtime match and re-extract the rest.
5. Live views (backlink pane, search) update reactively.

### 6.3 Rename → link propagation

1. The vault context asks the injected link-occurrence lookup (`itala_kernel::link_lookup::LinkOccurrenceLookup`, implemented by the graph index and injected by shell wiring) for every occurrence currently resolving to the moved note, moves the file via `Vfs::rename`, rewrites those occurrences to the new slug (stem when ambiguous) so they keep resolving, and records history through durable ports. Failure handling must leave the operation recoverable rather than relying on a later event.
2. After the durable mutation completes, `NoteRenamed { from, to }` is published.
3. The graph context refreshes its derived index — the rename is evict(old id) + index(new id) + re-resolve — and publishes `LinksUpdated`; the search context evicts the old id and discovers the destination (the id is re-derived from the destination filename). If either misses or lags the event, it reconciles from canonical Markdown (`reconcile` on `Lagged`, per ADR-0007).

### 6.4 Keystroke → render (hot path)

This path stays **off** the event bus to meet the < 16 ms budget (see [§8](#8-design-targets)): editor input → editing transaction → incremental parse → render, all direct trait calls. A debounced `NoteChanged` is published afterward; asynchronous consumers that lag reconcile from the latest canonical content.

---

## 7. Cross-cutting concerns

### 7.1 Error strategy

- Library crates (`itala-kernel`, contexts, adapters) use **`thiserror`** to define typed, structured errors. Errors are part of the public API and documented.
- Shells (`itala-cli`, …) use **`anyhow`** at the boundary to convert typed errors into user-facing diagnostics with context.
- `Result` is preferred over panics; the `must_use_candidate` and `missing_docs` lints keep the surface honest.

### 7.2 Async & concurrency

- The runtime is **`tokio`** (`sync` feature anchored in the workspace manifest). I/O and event handling are async.
- The hot path (§6.4) is deliberately synchronous and allocation-light to meet latency budgets.
- **`await_holding_lock` is `deny`** at the workspace level — no awaiting across a held lock, ever.

### 7.3 Observability

- **`tracing`** for structured, span-aware logs. Spans follow request boundaries (e.g., a `note.save` span).
- **Telemetry is opt-in only and anonymized** — none by default. The capability `telemetry.report` gates any reporting.

### 7.4 Testing

- **`proptest`** for invariant/property tests on kernel and data-model logic (IDs, checksums, link rewriting).
- **`insta`** snapshot tests for parser and renderer output, reviewed in PRs.
- **`assert_cmd` / `predicates`** for end-to-end CLI behavior.
- Every adapter has a port-conformance test suite so backends are interchangeable by construction.

### 7.5 Internationalization & accessibility (architectural implications)

These are product requirements (see [ROADMAP.md](./ROADMAP.md)), but they carry architectural consequences worth stating here: all user-facing strings flow through **Fluent** (`.ftl`) — no hard-coded UI strings in contexts — and the plugin renderer contract exposes accessibility metadata (roles, labels) so extensions stay screen-reader compatible.

---

## 8. Design targets

These budgets drive architectural choices; they are not acceptance criteria (those live in the phase SPEC.md). Detail and measurement plans belong in the phase SPEC.md.

| Dimension | Target |
|-----------|--------|
| Cold startup → interactive | < 500 ms desktop, < 1 s mobile |
| Open a 10 KB note | < 50 ms |
| Full-text search, 10 000 notes | < 200 ms |
| Editor scrolling | 60 fps on large documents |
| Keystroke → screen | < 16 ms (incl. editing transaction + parse) |
| Kernel memory | < 20 MB resident |
| Per-plugin memory | first-party components observed; WASM plugins constrained to a declared budget at M5 |

**Reliability posture:** all operations work offline; index and graph corruption is recoverable by rebuilding their derived state; durable `.itala/` state is backed up and migrated rather than discarded; the desktop target preserves unsaved changes through a recovery journal; bounded event delivery is best effort with explicit lag detection and reconciliation; handlers are idempotent.

---

## 9. Platform matrix

The same kernel logic runs everywhere; shells and adapters adapt to platform capabilities.

| Platform | Shell | Language / bridge | UI layer | Storage |
|----------|-------|-------------------|----------|---------|
| CLI *(MVP-α)* | `itala-cli` | Rust | Terminal | Local filesystem |
| Desktop *(MVP-β)* | `itala-desktop` | Rust — native UI; **iced or GPUI chosen at kickoff via spikes** (ADR-0008); recorded fallback: Rust-authored webview (Tauri + Leptos / Dioxus) | Native Rust UI (wgpu) | Local filesystem |
| Web *(post-MVP)* | `itala-web` | Rust → WASM (Leptos/Dioxus-class) | Browser DOM | IndexedDB / OPFS |
| Android *(future)* | native app | Kotlin UI + Rust core via `itala-ffi` (UniFFI) | Jetpack Compose (native) | Scoped storage |
| iOS *(future)* | native app | Swift UI + Rust core via `itala-ffi` (UniFFI) | SwiftUI (native) | App container / iCloud |

---

## 10. Security & threat model

### 10.1 Trust boundaries

- The user trusts the Itala core and built-in plugins.
- M0–M4 native plugins are trusted first-party code; capability checks do not sandbox them.
- Third-party plugins (M5, shipped) run as WASM components with **limited, user-granted capabilities** and no ambient authority — no WASI imports, every host call mediated, and per-invocation fuel/deadline/memory budgets so hostile guests die typed.
- The curated signed index (M5, shipped) verifies packages end-to-end — root key → catalog → publisher → package → hash, every broken link typed, nothing installed on failure — over HTTPS-only fetches.
- Cloud sync and AI providers receive only data the user explicitly chooses to share.

### 10.2 Mitigations

- **Plugin sandboxing (shipped):** third-party WASM plugins have no host access except through granted capabilities; the component ABI imports no WASI, and the budget triple (fuel, epoch deadline, memory cap) turns infinite loops and unbounded allocation into typed failures. Native plugins are never presented as sandboxed.
- **Capability system:** plugins declare permissions; the user consents at install; the durable install record is the grant source of truth (post-install manifest edits change no authority); the host checks and audits every host-service call.
- **Signed packages and index (shipped):** ed25519 over the canonical `.italapkg` bundle (BLAKE3-pinned contents), trust-on-first-use publisher fingerprints for local installs, and a root-signed catalog whose publisher keys pin every index package. Unsigned installs require an explicit `--allow-unsigned` (first installs only). A future registry may publish revocation advisories.
- **User consent:** every network-bound feature is opt-in with clear disclosure of data flows.
- **Encryption:** optional at-rest vault encryption (**XChaCha20-Poly1305**); **TLS 1.3** minimum for all network traffic; index fetches are HTTPS-only (plain HTTP is loopback-only, the local dogfooding hatch).
- **CSP** enforced in web contexts.
- **Telemetry:** none by default; opt-in only, anonymized.

### 10.3 Privacy

- All user data remains local by default.
- Cloud sync and AI features require explicit opt-in.
- AI providers receive only the notes or selections the user explicitly submits; the UI previews the scope before transmission.
- No user content is sent to telemetry or analytics without consent.

### 10.4 Out of scope

- Protection against a compromised operating system or kernel-level malware.
- Formal verification of plugin behavior — WASM capabilities limit ambient authority but cannot guarantee the absence of logic errors.
- Regulatory compliance (GDPR, HIPAA) is the user's responsibility; Itala provides data-control tools but is not a certified compliance solution.

---

## 11. Document map

| Question | Answer |
|----------|--------|
| What problem does Itala solve? | [VISION.md](./VISION.md) |
| What is being built and when? | [ROADMAP.md](./ROADMAP.md) |
| Why were specific choices made? | [adrs/](./adrs/) |
| How is it built? (this doc) | [ARCHITECTURE.md](./ARCHITECTURE.md) |

_This is a living document describing the intended architecture of Itala. It guides development priorities and is updated as crates land and decisions are recorded in the [ADR log](./adrs/)._
