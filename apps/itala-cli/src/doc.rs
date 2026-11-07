//! `doc` subcommands: the document-engine surface (M2) and its plugin
//! extension seam (M5 ext-render).
//!
//! `doc render` is the reference consumer of the semantic render IR
//! (M2 DR-3): it walks the [`RenderTree`] and derives terminal
//! presentation via ANSI SGR — std escape codes only. The renderer lives
//! here and only here; `itala-note` stays terminal-free.
//!
//! Before styling, installed `Renderer` plugins are consulted on fenced
//! code blocks (ext-render): a block whose fence info tag a renderer
//! claims is replaced by the plugin's rendered text, block-at-a-time —
//! the walk itself, every other construct, and unclaimed blocks take
//! exactly the pre-plugin path. A renderer that fails (budgets, traps,
//! missing a11y) degrades to the built-in styling with a stderr warning:
//! rendering never fails because a plugin did.

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Subcommand;
use itala_note::Span;
use itala_note::parse::SyntaxModel;
use itala_note::render::{RenderKind, RenderNode, RenderTree};
use itala_note::split::split_frontmatter;
use itala_plugin_host::{RenderRunError, RendererRunner};

/// SGR reset; every styled span is closed explicitly.
const RESET: &str = "\x1b[0m";

/// Document engine operations.
#[derive(Debug, Subcommand)]
pub enum DocAction {
    /// Render a note's body to the terminal.
    Render {
        /// Path of the markdown file to render.
        path: PathBuf,
        /// Vault root whose installed renderer plugins are consulted.
        /// Default: current directory. A vault with no plugins renders
        /// exactly as the built-in path always did.
        #[arg(long, default_value = ".")]
        vault: PathBuf,
    },
}

/// Dispatches a `doc` subcommand. Rendering itself is synchronous; the
/// wrapper is async because consulting plugin renderers crosses the
/// wasm engine.
pub async fn handle_doc(action: DocAction) -> Result<()> {
    let DocAction::Render { path, vault } = action;
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let model = SyntaxModel::parse(&text)
        .map_err(|e| anyhow::anyhow!("parsing {}: {e}", path.display()))?;
    let tree = RenderTree::build(&model, &text);

    let replacements = collect_plugin_replacements(&tree, &text, &vault).await;
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    out.write_all(render_ansi(&tree, &text, &replacements).as_bytes())
        .context("write stdout")?;
    out.flush().context("flush stdout")
}

/// Renders the claimed blocks of the note through the vault's installed
/// renderers, returning each replacement keyed by its block's span
/// start.
///
/// The host, not any guest, decides what a renderer sees: every fenced
/// code block's info string is offered for claiming, and only a claimed
/// block's verbatim fence body (markers excluded) is dispatched. A
/// missing plugins directory means no renderers — the ordinary non-vault
/// path. Any failure of the plugin subsystem (engine start, loading, a
/// guest's budget/trap/a11y failure) degrades with a stderr warning
/// instead of failing the render: unclaimed and failed blocks take the
/// built-in styling.
async fn collect_plugin_replacements(
    tree: &RenderTree,
    text: &str,
    vault: &std::path::Path,
) -> HashMap<usize, String> {
    let mut replacements = HashMap::new();
    if !crate::plugin::plugins_dir(vault).exists() {
        return replacements;
    }
    // The plugins-dir check above proves the vault root exists, so this
    // canonicalization cannot miss; if it somehow does, degrade rather
    // than fail the render.
    let Ok(root) = crate::plugin::canonical_existing(vault) else {
        return replacements;
    };
    let host = match crate::plugin::loaded_host(&root).await {
        Ok(host) => host,
        Err(e) => {
            eprintln!("warning: renderer plugins unavailable ({e:#}); using built-in styling");
            return replacements;
        }
    };
    let runner = RendererRunner::new(&host);
    for (span, info) in code_blocks(tree.root()) {
        let Some(body) = fence_body(text, span) else {
            continue; // not a fenced block: nothing to offer
        };
        match runner.render(info, &body).await {
            Ok(rendered) => {
                replacements.insert(span.start, rendered.text);
            }
            // Unclaimed tags are the ordinary case, not a failure.
            Err(RenderRunError::NoRenderer { .. }) => {}
            Err(e) => {
                eprintln!("warning: renderer for `{info}` failed ({e}); using built-in styling");
            }
        }
    }
    replacements
}

/// Every fenced-or-indented code block in the tree, in document order,
/// with its verbatim info string.
fn code_blocks(root: &RenderNode) -> Vec<(Span, &str)> {
    fn walk<'a>(node: &'a RenderNode, out: &mut Vec<(Span, &'a str)>) {
        if let RenderKind::CodeBlock { info } = &node.kind {
            out.push((node.span, info.as_str()));
        }
        for child in &node.children {
            walk(child, out);
        }
    }
    let mut blocks = Vec::new();
    walk(root, &mut blocks);
    blocks
}

/// The fence body of the block covering `span`: every line between the
/// opening and closing fence markers, joined with `\n`.
///
/// `None` when the span does not open with a fence (an indented code
/// block — its empty info tag can never be claimed, so it is never
/// offered). An unterminated fence keeps all of its body lines.
fn fence_body(text: &str, span: Span) -> Option<String> {
    let slice = char_slice(text, span.start, span.end);
    let mut lines = slice.lines();
    let fence = opening_fence(lines.next()?)?;
    let mut body: Vec<&str> = lines.collect();
    if body
        .last()
        .is_some_and(|last| is_closing_fence(last, fence))
    {
        body.pop();
    }
    Some(body.join("\n"))
}

/// The fence character of an opening fence line — a run of three or more
/// `` ` `` or `~` after at most three spaces (the `CommonMark` shape).
fn opening_fence(line: &str) -> Option<char> {
    let rest = trim_fence_indent(line)?;
    ['`', '~']
        .into_iter()
        .find(|&fence| rest.chars().take_while(|&c| c == fence).count() >= 3)
}

/// Whether a body line is the block's closing fence: the same fence
/// character, a run of three or more, and nothing but spaces after.
fn is_closing_fence(line: &str, fence: char) -> bool {
    let Some(rest) = trim_fence_indent(line) else {
        return false;
    };
    let run = rest.chars().take_while(|&c| c == fence).count();
    run >= 3 && rest[run..].bytes().all(|b| b == b' ')
}

/// The line after its leading spaces when at most three of them; `None`
/// when deeper-indented (the `CommonMark` fence limit).
fn trim_fence_indent(line: &str) -> Option<&str> {
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    (indent <= 3).then(|| &line[indent..])
}

/// Renders the tree over `text` into one ANSI-styled string.
///
/// Frontmatter never renders: raw gap text is clamped to the body, so the
/// region before the first construct (frontmatter and its delimiters) is
/// skipped while inter-block gaps keep the document's layout. A code
/// block with an entry in `replacements` (already flattened host-side)
/// emits the plugin's text instead of its span — the plugin owns that
/// block's presentation.
fn render_ansi(tree: &RenderTree, text: &str, replacements: &HashMap<usize, String>) -> String {
    let body_start = split_frontmatter(text).body_range.start;
    let floor = text[..body_start].chars().count();
    let mut out = String::with_capacity(text.len());
    emit_node(&mut out, tree.root(), text, floor, replacements);
    out
}

/// The SGR sequence a kind renders with (empty for plain text).
///
/// Itala extensions get distinct hues — wikilinks bold cyan, embeds
/// magenta, tags yellow — against blue links and green images.
const fn sgr(kind: &RenderKind) -> &'static str {
    match kind {
        // Plain kinds (Document, Paragraph, Text, ListItem, Table) and any
        // future kind render unstyled.
        RenderKind::Heading { .. } | RenderKind::Strong => "\x1b[1m", // bold
        RenderKind::Emphasis | RenderKind::BlockQuote => "\x1b[3m",   // italic
        RenderKind::CodeSpan | RenderKind::CodeBlock { .. } | RenderKind::ThematicBreak => {
            "\x1b[2m"
        } // dim
        RenderKind::WikiLink { .. } => "\x1b[1;96m",                  // bold bright cyan
        RenderKind::Embed { .. } => "\x1b[95m",                       // bright magenta
        RenderKind::Tag => "\x1b[93m",                                // bright yellow
        RenderKind::Link => "\x1b[94m",                               // bright blue
        RenderKind::Image => "\x1b[92m",                              // bright green
        _ => "",
    }
}

/// Emits a node: its style, its span's text (children recurse inside,
/// re-opening their own styles), and its raw gaps clamped below `floor`.
/// A plugin-replaced code block emits its replacement instead.
fn emit_node(
    out: &mut String,
    node: &RenderNode,
    text: &str,
    floor: usize,
    replacements: &HashMap<usize, String>,
) {
    // Only a code block consults the map — its key is the block's span
    // start, which an ancestor (the document root of a note opening with
    // a fence) can share.
    if let RenderKind::CodeBlock { .. } = node.kind
        && let Some(rendered) = replacements.get(&node.span.start)
    {
        push_sanitized(out, rendered);
        return;
    }
    let style = sgr(&node.kind);
    if !style.is_empty() {
        out.push_str(style);
    }
    if node.children.is_empty() {
        match &node.kind {
            // Text nodes carry their verbatim content — no re-slicing.
            RenderKind::Text { content } => push_sanitized(out, content),
            // Clamped below `floor` like the gaps: a childless Document
            // root (frontmatter-only note) must not emit its own span.
            _ => push_sanitized(
                out,
                &char_slice(text, node.span.start.max(floor), node.span.end),
            ),
        }
    } else {
        let mut prev_end = node.span.start;
        for child in &node.children {
            emit_gap(out, text, prev_end.max(floor), child.span.start);
            emit_node(out, child, text, floor, replacements);
            prev_end = child.span.end;
        }
        emit_gap(out, text, prev_end.max(floor), node.span.end);
    }
    if !style.is_empty() {
        out.push_str(RESET);
    }
}

/// Appends note-derived text with terminal control characters stripped.
///
/// Note content is untrusted — a synced or imported note can carry
/// planted terminal sequences (OSC clipboard writes, forged SGR, C1
/// controls) that must never reach the terminal. Newlines and tabs
/// survive: they are document layout, not terminal commands. Plugin
/// replacement text passes through the same gate (defense in depth over
/// the host-side flattening the runner already applied).
pub fn push_sanitized(out: &mut String, text: &str) {
    out.extend(
        text.chars()
            .filter(|c| *c == '\n' || *c == '\t' || !c.is_control()),
    );
}

/// Emits raw (unstyled) text between sibling spans.
fn emit_gap(out: &mut String, text: &str, from: usize, to: usize) {
    if from < to {
        push_sanitized(out, &char_slice(text, from, to));
    }
}

/// Slices `text` by char offsets (the IR's coordinate system).
fn char_slice(text: &str, from: usize, to: usize) -> String {
    text.chars().skip(from).take(to - from).collect()
}
