# Research: A NotebookLM-style source-grounded AI studio for Itala

- **Date:** 2026-11-04
- **Question:** How should Itala ship a NotebookLM-class feature — users select
  vault sources, then get AI-grounded Q&A, summaries, and study aids over
  exactly those sources, with citations back to source spans — as a milestone
  that behaves like a plugin so the community can add providers and derived
  artifact types? What are the design options and trade-offs?
- **Depth note:** Decision-grade pass, inline with a bounded source budget.
  External claims verified against primary sources (official Google support /
  blog / cloud docs, docs.rs / crates.io APIs, GitHub repos) on 2026-11-04
  unless marked **[open]** or **[unverified]**. Repo facts cite in-tree paths
  and were read this pass.

## Verdict

**Yes — and Itala's M4 search engine is already half the pipeline.** The
grounded-studio problem decomposes into (1) a *retrieval* half over a
user-selected source set, (2) a *generation* half that must cite, and (3) a
*provider* half that must be pluggable and opt-in. Itala shipped (1)'s lexical
core in M4: `itala_search::SearchDoc` extracts per-note fields **with source
spans** (`Token { text, span: itala_note::Span }`, char offsets —
`crates/itala-search/src/text.rs`), the engine is a pure inverted index with
BM25 ranking, phrases, field filters, and snippet windows
(`crates/itala-search/src/engine.rs`, `rank.rs`), and the reconcile-on-open /
event-maintenance lifecycle is proven (`index.rs`). The missing pieces are a
notebook (source-set) model, a chunk-with-provenance layer, an AI provider
port, and artifact generators — all of which the architecture already
reserves seats for: `ARCHITECTURE.md` §4.1 lists **Tool** ("Acts on notes
through a deterministic input/output contract and **later composes in
Studio**"), **Search** ("full-text, *semantic*") and **AI Provider**
("Implements the LLM/embedding provider trait") as plugin types, and the
roadmap's post-launch **Studio** theme says "Deterministic-first (offline);
AI is an opt-in tool type" (`docs/ROADMAP.md`).

**Recommendation — staged, matching the roadmap:** ship the studio as
**Option A first** (grounded Q&A + cited artifacts over the *existing* BM25
engine, with an `AiProvider` port and first-party OpenAI-compatible +
Anthropic adapters as trusted native plugins per ADR-0005), then add the
**semantic half as Option B's additive milestone** (an embedding + exact-scan
vector layer — deliberately *not* an ANN dependency at notebook scale) once
the provider surface is real. **Do not** adopt a heavy RAG subsystem crate
graph up front: at NotebookLM's own scale (50 sources free / 300 Pro / up to
600 Ultra, 500k words per source — verified below) exact cosine over a flat
`Vec<f32>` is milliseconds; every vector-store dependency considered
(sqlite-vec, usearch, lance) is either C/C++ (an ADR-0008/0009 purity
exception) or architecturally heavier than the problem. The full option
analysis is §E; the crate-by-crate build list is §D.

Three findings drive the design:

1. **NotebookLM's contract is narrower than it looks** (§A): sources are
   *static snapshots*, answers come only from the selected set ("If the
   answer isn't in the source material, it won't provide a response"), and
   citations are numbered chips that jump to the exact passage. Reproducing
   that contract over a Markdown vault — where Itala *already owns* byte- and
   char-accurate spans — is easier than in any surveyed prior art, which all
   had to build span tracking from scratch.
2. **Citations must be host-validated, not model-trusted** (§C): the
   provider-side mechanisms (Anthropic Citations API, OpenAI `file_citation`
   annotations) return span claims the *client* must still ground; the best
   open-source clone (OpenNotebookLM) flags "potentially unsupported
   citations" — a host-side substring/containment check against the chunk
   table. That check belongs in the Itala kernel, not in any plugin.
3. **Provider extensibility has a proven template** (§F): VS Code's Language
   Model Chat Provider API (manifest-declared vendor; provider supplies model
   list, token counting, streaming) maps almost 1:1 onto Itala's
   manifest + capability + `PluginContext` model.

Naming note: Google renamed the product — **NotebookLM became "Gemini
Notebook" on 2026-07-16** [4][5]. This note says "NotebookLM" for the
feature class and "Gemini Notebook" for the 2026 product facts.

## A. What NotebookLM actually is (feature inventory, primary-verified)

| Surface | What it does (exact facts with citations) |
|---|---|
| **Notebook** | A container of sources + chat + notes; 100 notebooks/user free, 200 Plus, 500 Pro/Ultra [6]. Notebooks cannot be duplicated ("This feature isn't supported yet") [7]. |
| **Source types** | Google Docs/Slides/Sheets (Sheets capped at 100k tokens), PDF, TXT, **Markdown**, DOCX, PPTX, CSV, ePub, pasted text, audio (MP3/WAV + ~18 more formats, transcribed at import), images (10 formats), public web URLs (text only, "Paywalled webpages aren't supported"), public captioned YouTube (transcript imported), Play Books, Gemini Chats [8]. Enterprise adds DOCX/PPTX/XLSX [9]. |
| **Source limits** | "500,000 words per source or up to 200MB for local uploads. There's no page limit" [7]; 50 sources/notebook free, 100 Plus, 300 Pro, 500–600 Ultra [6]; Enterprise: 500 notebooks/user, 300 sources/notebook, 500 MB/500k words per source [9]. |
| **Source sync** | Sources are static snapshots; Drive imports auto-sync "every few minutes"; audio "transcribed at the time of import" [8]. |
| **Chat (grounding)** | Sources "always used in either the entire set or the subset you select"; notes "only when you specifically select it"; conversation history included; **"If the answer isn't in the source material, it won't provide a response"** [7]. |
| **Citations** | Numbered chips next to sentences; clicking jumps to the exact supporting passage in the source; very short sources cite the whole document [7][10]. |
| **Saved notes** | Chat answers and studio outputs convertible to notes; deleted notes unrecoverable [7]. |
| **Studio artifacts** | Study guide, FAQ, briefing doc, timeline (Google's classic four); Audio Overviews — "two AI hosts … a lively 'deep dive' discussion", explicitly "not a comprehensive or objective view … simply a reflection of the sources", sometimes inaccurate, English-only at launch [3]; Video Overviews (launched Sept 2025; "cinematic" upgrade Mar 2026 **[open: primary blog not fetched]**) [11]; auto-generated reports/flashcards noted on the plans page [6]. |
| **Discovery** | "Fast Research" source search over Web/Drive; "Deep Research" browses "up to hundreds of websites" and produces a cited report importable as sources; ≥5 sources enables auto-labeling [8]. |
| **Sharing / Enterprise** | Public or per-user sharing [7]; Gemini Notebook Enterprise runs in your GCP project with VPC-SC, CMEK, data residency, IAM roles (`roles/discoveryengine.notebookLmOwner`/`…User`), notebooks share only within the project; sources stay a "static copy" [9]. |
| **Privacy posture** | "Your personal data is never used to train NotebookLM" [3]; consumer data not used for training unless feedback given; Workspace/Education interactions never human-reviewed or used for training [6]. |

**What it deliberately does NOT do:** answer from world knowledge beyond the
sources [7]; sync non-Drive sources; cite precisely when a source is too
short [7]; train on user content [3][6]; and (free tier) exceed 50 sources.
For Itala the sharpest lesson is the *scoping*: the product's trust contract
is "exactly these sources, always cited, refuse when absent" — which is a
retrieval-plus-prompting discipline, not a research engine.

## B. Prior art survey

| Project | License | Activity (2026-11-04) | Architecture choice | Reusable from Rust? |
|---|---|---|---|---|
| **OpenNotebookLM** (tom1030507/OpenNotebookLM) [12] | MIT | 116★, pushed 2026-10-26 | The closest clone: FastAPI + Next.js + SQLite; **hybrid dense + BM25** retrieval; local embeddings (bge-small-en-v1.5), local Whisper, Kokoro TTS for two-host audio; providers = Claude / OpenAI / any OpenAI-compatible / Ollama + an *extractive fallback with no LLM*; studio outputs = briefing/study-guide/FAQ/timeline/custom, mind maps, narrated slides, cited tables; **"potentially unsupported citations are flagged for review"** (host-side validation) | Design blueprint only (Python); the citation-validation and no-LLM-fallback ideas port directly |
| **AnythingLLM** (Mintplex-Labs) [13][14] | MIT | 67,921★, pushed same-day | All-in-one desktop/server app; default **local LanceDB** vector store + **built-in ~25 MB CPU embedder**, both swappable; multi-user, agents, document pipelines | Confirms "embedded vector store + tiny default local embedder" as the mainstream default; LanceDB itself is Rust (Apache-2.0) |
| **Khoj** (khoj-ai) [15] | AGPL-3.0 | 37,976★, pushed 2026-08 | Python/TS "AI second brain"; **Postgres + pgvector**; configurable (sentence-transformer-class) embedding models; agents, automations, deep research | Architecture reference; license is a non-starter for code reuse |
| **Obsidian Copilot** (logancyang) [16] | AGPL-3.0 | 7,941★, pushed same-day | Has pivoted toward **running external agents** (OpenCode/Codex/Claude Code) inside Obsidian; its earlier "Vault QA" hybrid-retrieval mode is no longer the README's identity **[open: docs page moved; Vault QA details unverified this pass]** | Precedent that vault-local AI is a plugin, not core |
| **Smart Connections** (Obsidian) [17] | Custom "Smart Plugins License" (source-available, not OSI) | 5,538★, pushed 2026-10-10 | "A local embedding model powers semantic search. Zero setup. No API key." — the pure-local end of the spectrum | The zero-setup local-embedding UX is the bar for Itala's offline story |
| **Onyx** (ex-Danswer) [18] | Custom (enterprise `ee/` dirs) | 33,202★, active | Enterprise RAG platform: connectors, hybrid retrieval, permissions | Not reusable; proves enterprise demand for grounded citations |
| **Open WebUI** [19] | Custom "Open WebUI License" (BSD-style + branding conditions) | 157,730★, active | Local-first chat UI over Ollama/OpenAI-compatible backends; RAG via embedded engines | Backend-agnostic client pattern |
| **Dify** [20] / **RAGFlow** [21] | Modified Apache-2.0 (conditions) / Apache-2.0 | 160,387★ / 93,485★, active | Workflow/pipeline platforms; RAGFlow is "agent-native" RAG infrastructure | Pipeline-stage naming (chunk/embed/retrieve/rerank/generate) is good vocabulary; too heavy to embed |
| **Jan** [22] | non-OSI (GitHub: NOASSERTION) | 45,424★, active, **Rust** core | "Runs 100% offline" GGUF inference app | Existence proof: local LLM app with a Rust core (candle/llama.cpp under the hood) |
| **PocketPal AI** [23] | MIT | 8,983★, active | On-device phone inference | Mobile local-inference precedent (relevant to Itala's mobile shells) |
| **aichat** (sigoden) [24] | Apache-2.0 | 10,544★, **Rust**, pushed 2026-02 | CLI chat + **RAG** + tools/agents over OpenAI/Claude/Gemini/Ollama/Groq | The best *Rust CLI* prior art for provider abstraction + RAG-as-command |
| **open-notebook** (lfnascimento) | — | **Repository deleted** (404; absent from the author's repo list this pass) — the most-cited 2024–25 "open-source NotebookLM" is gone | Was Python with pluggable embedding/LLM providers **[unverified: pre-deletion state from memory]** | Cautionary tale: single-maintainer clones vanish; Itala's studio must be a milestone, not a fork |

**Reading:** the ecosystem converges on *hybrid lexical + dense retrieval,
embedded storage, pluggable providers with a local default, and citations
host-validated against retrieved chunks*. Nothing surveyed is a Rust vault
app with span-accurate citations — Itala's differentiator is that the M4
`SearchDoc` already carries `Span`s, so citations can point at
character-exact vault locations, and can survive as regular Markdown
(`[[note#^block]]` links) rather than UI-only chips.

## C. The grounded-answer-with-citations mechanic

Reference architectures (all primary-verified):

- **Anthropic Citations API** [25]: documents are passed inline with
  `citations: {enabled: true}`; the service chunks them ("content is chunked
  into sentences") and returns per-block citations as typed objects —
  `char_location {start_char_index, end_char_index}` for plain text,
  `page_location` for PDFs, `content_block_location` for caller-supplied
  blocks. Notably `cited_text` "does not count toward your output tokens",
  citations must be enabled on all-or-none of the documents, and the feature
  is incompatible with structured outputs. **Design gift:** "custom content:
  your provided content blocks are used as-is and no further chunking is
  done" — i.e. the client's chunk table *becomes* the citation granularity,
  exactly the chunk-ID → source-span pattern.
- **OpenAI `file_search` (Responses API)** [26]: hosted `vector_stores` with
  "semantic and keyword search"; responses carry `file_citation` annotations
  (`file_id`, `filename`, char index into the answer); retrieved chunks are
  hidden by default and only visible with `include: ["file_search_call.results"]`;
  `max_num_results` trades quality for tokens. Confirms the two-sided
  contract: provider *claims* citations, client *inspects* the chunks.
- **Chunk-ID → source-span pattern**: in both APIs the durable unit is the
  caller's chunk; the citation maps a claim to chunk indices, and the client
  resolves chunk → (note, span). Itala should make that resolution a kernel
  service: chunk records `{note_id, chunk_id, span, text_hash}`, produced at
  retrieval time from the same extraction layer M4 owns.
- **Evaluating grounding quality**: RAGAS [27] defines the standard metric
  set — *Faithfulness, Response Relevancy, Context Precision, Context
  Recall, Noise Sensitivity*, etc. — computed via LLM-based judges (plus
  non-LLM string metrics). Itala should adopt faithfulness/context-recall
  style evals as a dogfooding harness **[open: pick a Rust-friendly judge
  harness; RAGAS is Python]**.

**Itala's citation contract (recommendation):** every generated artifact is
`{markdown body, citations[]}` where each citation is
`{marker, note_id, span, quoted_text, validated}`. The kernel validates each
citation by containment of `quoted_text` in `note_id`'s canonical Markdown at
`span` (it already recomputes BLAKE3 checksums on save —
`ARCHITECTURE.md` §5.1 — so staleness is detectable). Unvalidatable
citations render flagged, as OpenNotebookLM does [12]. Providers that
support native citations (Anthropic `char_location`) feed the same record;
prompt-based `[1]`-style chunk tagging covers everything else, including
fully local models.

## D. Crate-by-crate build recommendation

All metadata verified on crates.io / repo APIs, 2026-11-04. "Pure" = no
compiled C/C++ in the dependency graph (ADR-0008's test); `unsafe_code =
"forbid"` applies to *our* code in every case.

| Pipeline stage | Recommendation | Crate (version, license, updated) | Why | Risk / purity |
|---|---|---|---|---|
| LLM client (first-party adapter) | **`async-openai`** | 0.43.0, MIT, 2026-11-01 [28] | One client covers OpenAI + every OpenAI-compatible endpoint (Ollama, LM Studio, vLLM, DeepSeek, Groq…); async streams match the event-bus world | Pure; very active |
| LLM client (Anthropic citations) | hand-rolled thin client or **`rig-core`** | rig-core 0.46.0, MIT, 2026-10-31 [29]; genai 0.7.3, MIT/Apache, 2026-11-03 [30] (multi-provider incl. Anthropic/Ollama/Bedrock) | Citations need Anthropic-specific request/response types; rig/genai show the abstraction shape | Keep the *port* ours; adapters may depend on these |
| LLM orchestration "chains" | none | llm-chain 0.13.0 dormant since 2023-11 [31] | Pipeline is 3 steps (retrieve → prompt → validate); a library adds surface without value | — |
| Chunking | **in-house over M4 prose spans**, informed by `text-splitter` | text-splitter 0.33.1, MIT, 2026-10-25 [32] (markdown-aware semantic splits, char/token capacities) | Chunks must carry `Span` provenance and skip code spans exactly as `itala_search::text` already does (its `subtract(region, holes)` span math) | Pure; borrowing the capacity model is cheaper than the dependency if spans must flow through |
| Embeddings (phase 2, local) | **`fastembed`** behind a port | 7.5.0, Apache-2.0, 2026-10-23 [33] | ONNX (via ort) local embeddings; default BGE-small-en-v1.5; quantized variants; nomic-embed-text v1/1.5/v2-moe; SPLADE sparse; **rerankers (bge-reranker default)** — one dependency covers embed + rerank | **Not pure Rust**: native ONNX Runtime binaries → needs an ADR-0009-class exception; long-term RC culture on ort (2.0.0-rc.15) [34] |
| Embeddings (pure-Rust fallback) | `candle` | candle-core 0.11.1, MIT/Apache, 2026-10-31 [35] | Pure Rust, WASM demos exist; can run BERT-class embedders | Slower, more integration work than fastembed; fastembed itself uses candle for one model [33] |
| Vector store (phase 2) | **none — exact scan over `Vec<f32>`** persisted via a kernel port | — | At studio scale (≤300 sources × 500k words ⇒ low tens of thousands of chunks) exact cosine is milliseconds; NotebookLM's own limits bound the problem [6] | Zero new deps; revisit ANN only if whole-vault semantic search lands |
| Vector store (if ever needed) | `hnsw_rs` (pure) or `sqlite-vec` (C, embedded) or `lance` (Rust, columnar) | hnsw_rs 0.3.5, MIT/Apache, 2026-10-09 [36]; sqlite-vec 0.1.9, MIT/Apache, 2026-05-18 [37]; lance 14.0.2, Apache-2.0, 2026-10-29 [38] | hnsw_rs: pure-Rust HNSW; sqlite-vec: "pure C, no dependencies, runs anywhere SQLite runs (…in the browser with WASM)" [39]; lance: anything-llm's default store [14] | sqlite-vec slow cadence (last push 2026-05-18, 249 open issues — repo-checked); usearch 2.26.6 [40] is C++; tinyvector is 0.0.1/2023 — dead [41] |
| Reranker (phase 2) | `fastembed`'s bge-reranker | see [33] | BM25 + exact-vector recall feeding a cross-encoder is the standard hybrid | Same ort caveat |
| PDF extraction (phase 2+) | **`pdf-extract`** first; `pdfium-render` only via ADR | pdf-extract 0.12.1, MIT, 2026-09-16 [42] (pure); lopdf 0.47.0, MIT [43] (pure, low-level); pdfium-render 0.9.5, MIT/Apache, 2026-11-01 [44] | Text-first sources match NotebookLM's "text only" web imports [8]; Pdfium is Chromium's C++ engine — highest fidelity, native dep | pdf-extract quality varies by PDF; scanned PDFs need OCR (explicitly out of scope) |
| TTS / STT (Audio-Overview-style) | **defer — out of core scope** | — | Audio Overviews need TTS; the Rust TTS ecosystem is thin vs Python (OpenNotebookLM uses Kokoro via Python) [12]; STT (Whisper) is another native-model dependency | Revisit post-launch as an optional plugin with its own ADR; transcript *import* (already-produced text) is in scope |
| Secrets (API keys) | `keyring` | 4.2.0, 2026-08-29 [45] | OS keychain storage for provider keys; never in vault `.itala/` plaintext config | Pure-Rust bindings to OS secret services **[open: verify zbus/secret-service purity on Linux]** |

Workspace-fit notes: MSRV is 1.93.0 and targets include `wasm32-wasip2`
(`rust-toolchain.toml`) — the *core* studio (retrieval, chunking, citation
validation, artifact assembly) must stay `wasm32`-clean like the rest of the
kernel; native-inference deps (ort/candle-CUDA/pdfium) live in **adapters**,
which are desktop-only by construction in the platform matrix
(`ARCHITECTURE.md` §9), exactly how ADR-0009 contains tree-sitter.

## E. Candidate architectures

| | A. Grounded Q&A plugin on M4 search | B. Full RAG subsystem crate | C. Studio-composition only (defer AI) |
|---|---|---|---|
| **Shape** | New bounded context `itala-studio` (or plugin) + `AiProvider` port in kernel; retrieval = existing BM25 engine restricted to the notebook's note set; generators = Tool plugins | Add `itala-retrieval`: chunker + embeddings + exact vector index + rerank behind new kernel ports; studio consumes hybrid retrieval | Ship only the Studio workspace (tool composition, deterministic-first); AI arrives later as community plugins |
| **New crates/deps** | 0 external native deps; `async-openai`-class clients in adapters | + fastembed/ort (native) or candle; + persistence for vectors | none |
| **Grounding quality** | Lexical-only recall: excellent for keyword-rich notes (M4's BM25 is exactly this), weaker on paraphrase | Hybrid = industry standard (every surveyed project) | n/a |
| **Offline/local-first** | Local providers via OpenAI-compatible (Ollama-class); no-LLM extractive fallback possible (OpenNotebookLM proves it) [12] | + fully local embeddings; strongest privacy story | Deterministic tools only |
| **WASM/mobile** | Core logic wasm32-clean; provider adapters network-bound (desktop/CLI first) | Embedding adapter is native-only unless candle; vectors persist via VFS port so web/mobile can consume precomputed ones | Clean |
| **Fits trust model (ADR-0005)** | Providers = first-party *native* plugins now (trusted, audited via `PluginContext`); third-party WASM providers once the port is proven — precisely ADR-0005's rollout | Same, plus a second native-dep exception (ort) | Nothing to prove |
| **Effort** | One milestone | Two milestones (ports + adapters + evals) | Zero, but fails the feature ask |
| **Community surface** | Provider trait + artifact-generator ("studio tool") contract from day one | Same, later | Only deterministic tools |

**Recommendation: A now, B as its additive successor, C rejected as the AI
answer** (though C's composition surface is *also* wanted — it is the
roadmap's Studio theme and A's generators should be implemented as
composable Tool plugins so both come true together, per `ARCHITECTURE.md`
§4.1's "later composes in Studio").

Mapping Option A onto what exists, concretely:

1. **Notebook model.** A notebook = a *note in the vault* (frontmatter
   manifest of source `NoteId`s / paths), so it is canonical, portable, and
   diffable (`ARCHITECTURE.md` §5.1: persisted Markdown is the source of
   truth). Chat transcripts and eval runs are durable `.itala/` state
   (the "durable application state" class, §5.2). Generated artifacts
   (study guide, FAQ…) are saved as ordinary notes with citation links.
2. **Retrieval.** Query the `SearchEngine` per notebook source set
   (`SearchHit`s already carry snippet windows); phase 2 adds a
   `ChunkVectorIndex` port (embeddings persisted as rebuildable derived
   state under `.itala/`, mirroring `DynSearchStore`'s split).
3. **Provider port.** Kernel trait `AiChatProvider` (model list, token
   estimate, streaming completion, optional native-citations response
   parts) + `AiEmbeddingProvider`; implemented by first-party adapters
   (OpenAI-compatible, Anthropic) as trusted native plugins; capability
   `network.outbound` + a new `ai.generate` / `ai.embed` grant; keys in the
   OS keychain, never in vault config.
4. **Citation service.** Kernel-owned chunk table + validation (§C). This
   is the part third parties must never be able to forge, so it lives in
   the host, exposed to WASM studio plugins as a host import.

## F. Community extensibility design sketch

Precedents (primary-verified):

- **VS Code Language Model API** (consumer side): `vscode.lm.selectChatModels()`
  by vendor/family/id, streaming `sendRequest`, token counting, user-consent
  gating for Copilot models [46]. **Provider side** (v1.104, "Bring Your Own
  Key", Oct 2025 [47]): manifest contribution
  `contributes.languageModelChatProviders [{vendor, displayName,
  managementCommand}]`; extension calls
  `vscode.lm.registerLanguageModelChatProvider(vendor, provider)`; provider
  implements `provideLanguageModelChatInformation` (id/name/family/version/
  maxInputTokens/toolCalling capabilities), `provideTokenCount`, and
  `provideLanguageModelChatResponse` streaming `LanguageModelTextPart`/
  `ToolCallPart` — a one-provider-to-many-models relationship [48].
- **Zed**: config-driven providers in `settings.json` under
  `language_models` — `anthropic`, `anthropic_compatible`, `bedrock`,
  `google`, `ollama`, `llama.cpp`, `openai`, `openai_compatible`,
  `open_router`, `lmstudio`, … each with `api_url` + `available_models`
  (verified in the repo's `assets/settings/default.json`) [49].
- **Obsidian**: plugins get host networking via `requestUrl` — "Similar to
  fetch, request a URL using HTTP/HTTPS, **without any CORS restrictions**"
  (`obsidian.d.ts`, first-party) [50]; community LLM plugins (Copilot, Smart
  Connections) bring their own provider integrations and keys.
- **Continue**: declarative `config.yaml` `models` with `provider`, `apiBase`,
  `apiKey`, and **roles** (chat, edit, apply, autocomplete, embed, rerank)
  [51].

**Itala provider contract (sketch, for the SPEC not the code):** extend the
existing `itala-plugin-api` seams — plugins today implement
`Plugin { id, initialize, activate, deactivate }` and receive a
`PluginContext { plugin_id, has_capability, read_file, write_file }`
(`crates/itala-plugin-api/src/plugin.rs`, `context.rs`). Add a provider
facet in the same style:

```rust
// illustrative shape, not final
#[async_trait]
pub trait AiChatProvider: Send + Sync {
    fn models(&self) -> Vec<AiModelInfo>;            // id, name, limits, capabilities
    async fn token_count(&self, text: &str) -> Result<u64>;
    async fn complete(&self, req: AiRequest) -> Result<AiStream>; // text deltas
}
```

with `AiRequest` carrying the caller's **chunk table** (so citation claims
reference host-known chunk ids) and `AiStream` yielding text deltas plus
optional native citation parts (Anthropic `char_location`-shaped). Rules
that fall out of the existing docs:

- **Manifest**: `plugin.toml` gains `provides = ["ai.chat"]` + capabilities
  `network.outbound` (cloud) or none (localhost providers, which still
  declare it — loopback is network) and `ai.generate`. Grant UI states
  exactly what leaves the machine (`ARCHITECTURE.md` §10.3 already promises
  "the UI previews the scope before transmission").
- **Artifact generators** = M5 **Tool** plugins with a studio facet:
  `generate(source_set, artifact_kind, options) -> { markdown, citations[] }`
  where the host validates citations and refuses to persist unvalidated ones
  silently. New artifact types (mind map, timeline, quiz, flashcards — the
  NotebookLM/OpenNotebookLM set [6][12]) become *pure additions* by third
  parties; prompt templates are data, not code.
- **Key management**: keys belong to the *provider configuration*, stored in
  the OS keychain via `keyring` [45], referenced by capability-checked host
  calls — WASM plugins never see key material; they call
  `ctx.ai_complete(...)` and the host injects auth (the VS Code
  `managementCommand` pattern for key setup [48]).
- **Signing/distribution**: unchanged from ADR-0005 — curated signed index;
  provider plugins additionally display a data-flow disclosure at install
  (which provider, what fields of a note are sent).
- **Local-vs-cloud**: first-party localhost adapter (OpenAI-compatible →
  Ollama-class) makes "local model" a default-capability-free path, matching
  Jan/PocketPal/Smart Connections' positioning that local AI needs zero
  setup and zero keys [17][22][23].

## G. Open questions, risks, ADRs likely needed

1. **ADR: native-dep exception for ONNX Runtime (ort/fastembed)** — an
   ADR-0009-style containment decision if local embeddings ship in-tree;
   alternative is candle (pure, slower) or *outsourcing* embeddings to
   localhost providers (Ollama exposes an embedding endpoint) so Itala core
   stays pure. Decision needed before phase 2.
2. **Where providers live** — kernel port + first-party native adapters now
   (Option A) vs waiting for third-party WASM surface at M5+. Recommend:
   define the port during the studio milestone so the M5 WASM tools can
   consume it; keep adapters native-trusted per ADR-0005.
3. **Chunking policy** — chunk size/overlap vs M4 token positions;
   citation granularity is chunk granularity (Anthropic's own rule [25]).
   Must skip code spans/embeds exactly like `itala_search::text` does.
4. **Stale citations after edits** — notes change mid-chat; decide
   revalidation UX (checksum mismatch ⇒ mark citation stale, mirror
   NotebookLM's static-snapshot stance [8] or re-resolve spans).
5. **Eval harness** — faithfulness/context-recall style dogfooding
   (RAGAS-defined metrics [27]) needs an LLM judge; decide cost/privacy
   posture of running it (opt-in, user's own provider).
6. **Audio Overviews** — explicitly out of core scope (TTS/STT native-model
   dependencies); revisit as an optional plugin with its own ADR. Video
   likewise.
7. **PDF quality** — pdf-extract (pure) vs pdfium (native, accurate):
   spike on real user PDFs before promising PDF sources; scanned/OCR
   explicitly out of scope.
8. **Keyring purity on Linux** — verify `keyring`'s secret-service path is
   bindings-only (no compiled C) **[open]**.
9. **Token-budget UX** — NotebookLM gates by plan; Itala gates by *model
   context* (provider-advertised limits, VS Code-style `maxInputTokens`
   [48]). Needs a defined behavior when a notebook exceeds it.
10. **Studio naming collision** — the roadmap's Studio theme is
    composition-first; this feature should be *a resident of* Studio (AI as
    opt-in tool type), not a rename of it (`docs/ROADMAP.md` "Beyond the
    launch core").

## Sources

1. Gemini Notebook help hub (official) —
   https://support.google.com/gemininotebook
2. Gemini Notebook FAQ (limits, grounding rules, citation behavior,
   non-goals) —
   https://support.google.com/gemininotebook/answer/16269187?hl=en
3. Google blog, Audio Overviews announcement (grounding philosophy,
   privacy quote, limitations) —
   https://blog.google/innovation-and-ai/products/notebooklm-audio-overviews
4. Google blog, "NotebookLM is now Gemini Notebook" (2026-07-16) —
   https://blog.google/innovation-and-ai/products/gemini-notebook/notebooklm-gemini-notebook
5. Workspace Updates, rename announcement —
   https://workspaceupdates.googleblog.com/2026/07/notebooklm-now-gemini-notebook.html
6. Gemini Notebook plans page (tier quotas, notebooks/sources limits,
   enterprise tiers, training/privacy) —
   https://support.google.com/gemininotebook/answer/16213268?hl=en
7. (=2, cited separately for limits and behavior quotes) —
   https://support.google.com/gemininotebook/answer/16269187?hl=en
8. Sources help page (source types, word/size limits, sync semantics,
   Fast/Deep Research, auto-labeling) —
   https://support.google.com/gemininotebook/answer/16215270?hl=en
9. Gemini Notebook Enterprise docs (GCP hosting, VPC-SC/CMEK/IAM, limits,
   static copies) —
   https://docs.cloud.google.com/gemini/enterprise/notebooklm-enterprise/docs
   (and API reference at …/docs/api-notebooks-sources)
10. Audio Overview help page —
    https://support.google.com/gemininotebook/answer/16212820?hl=en
11. Video Overviews rollout coverage (secondary; primary blog **[open]**) —
    https://www.analyticsvidhya.com/blog/2025/08/notebooklm-video-overviews-studio-upgrades
12. OpenNotebookLM (MIT clone; hybrid retrieval, citation flagging,
    provider matrix, local embeddings/Whisper/Kokoro) —
    https://github.com/tom1030507/OpenNotebookLM (README read 2026-11-04)
13. AnythingLLM — https://github.com/Mintplex-Labs/anything-llm
14. AnythingLLM docs: default LanceDB + built-in embedder —
    https://docs.anythingllm.com/setup/vector-database-configuration/local/lancedb ;
    https://docs.anythingllm.com/setup/embedder-configuration/local/built-in
15. Khoj — https://github.com/khoj-ai/khoj ;
    https://docs.khoj.dev/contributing/development (pgvector)
16. Obsidian Copilot — https://github.com/logancyang/obsidian-copilot
17. Smart Connections — https://github.com/brianpetro/obsidian-smart-connections
    (LICENSE = "Smart Plugins License Agreement", read this pass)
18. Onyx — https://github.com/onyx-dot-app/onyx (LICENSE read this pass)
19. Open WebUI — https://github.com/open-webui/open-webui (LICENSE read)
20. Dify — https://github.com/langgenius/dify (LICENSE read: modified
    Apache-2.0)
21. RAGFlow — https://github.com/infiniflow/ragflow
22. Jan — https://github.com/janhq/jan
23. PocketPal AI — https://github.com/a-ghorbani/pocketpal-ai
24. aichat — https://github.com/sigoden/aichat
25. Anthropic Citations API —
    https://platform.claude.com/docs/en/docs/build-with-claude/citations
26. OpenAI file_search guide —
    https://developers.openai.com/api/docs/guides/tools-file-search
27. RAGAS available metrics —
    https://docs.ragas.io/en/stable/concepts/metrics/available_metrics/
28. async-openai — https://crates.io/crates/async-openai
29. rig-core — https://crates.io/crates/rig-core
30. genai — https://crates.io/crates/genai
31. llm-chain — https://crates.io/crates/llm-chain
32. text-splitter — https://crates.io/crates/text-splitter
33. fastembed (models incl. nomic-embed, rerankers, candle backend for
    nomic-v2-moe) — https://crates.io/crates/fastembed ;
    https://github.com/Anush008/fastembed-rs
34. ort (ONNX Runtime bindings; 2.0.0-rc series; WASM-capable users) —
    https://crates.io/crates/ort ; https://github.com/pykeio/ort
35. candle — https://crates.io/crates/candle-core ;
    https://github.com/huggingface/candle
36. hnsw_rs — https://crates.io/crates/hnsw_rs
37. sqlite-vec — https://crates.io/crates/sqlite-vec
38. lance — https://crates.io/crates/lance
39. sqlite-vec README ("pure C … runs anywhere SQLite runs … browser with
    WASM") — https://github.com/asg017/sqlite-vec (activity repo-checked:
    last push 2026-05-18, 249 open issues)
40. usearch — https://crates.io/crates/usearch
41. tinyvector — https://crates.io/crates/tinyvector (0.0.1, 2023)
42. pdf-extract — https://crates.io/crates/pdf-extract
43. lopdf — https://crates.io/crates/lopdf
44. pdfium-render — https://crates.io/crates/pdfium-render
45. keyring — https://crates.io/crates/keyring
46. VS Code Language Model API guide —
    https://code.visualstudio.com/api/extension-guides/ai/language-model
47. VS Code "Bring Your Own Key" blog (v1.104, provider API) —
    https://code.visualstudio.com/blogs/2025/10/22/bring-your-own-key
48. VS Code Language Model Chat Provider API —
    https://code.visualstudio.com/api/extension-guides/ai/language-model-chat-provider
49. Zed default settings (`language_models` providers) —
    https://github.com/zed-industries/zed/blob/main/assets/settings/default.json
50. Obsidian plugin API types (`requestUrl`, "without any CORS
    restrictions") —
    https://github.com/obsidianmd/obsidian-api/blob/master/obsidian.d.ts
51. Continue config reference (models, roles, provider keys) —
    https://docs.continue.dev/reference ;
    https://docs.continue.dev/customize/models
52. In-repo ground truth: `docs/ARCHITECTURE.md` (§4.1 plugin types, §5 data
    model, §10 privacy), `docs/ROADMAP.md` (Studio theme),
    `docs/adrs/0005-plugin-trust-and-rollout.md`,
    `docs/adrs/0008-pure-rust-platforms-and-mobile-ffi.md`,
    `docs/adrs/0009-tree-sitter-exception.md`,
    `crates/itala-plugin-api/src/{plugin,context}.rs`,
    `crates/itala-search/src/{text,engine,query,rank,index}.rs`,
    `crates/itala-kernel/src/capability.rs`, root `Cargo.toml` and
    `rust-toolchain.toml`.
