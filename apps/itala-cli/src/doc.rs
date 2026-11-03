//! `doc` subcommands: the document-engine surface (M2).
//!
//! `doc render` is the reference consumer of the semantic render IR
//! (M2 DR-3): it walks the [`RenderTree`] and derives terminal
//! presentation via ANSI SGR — std escape codes only. The renderer lives
//! here and only here; `itala-note` stays terminal-free.

use std::io::Write;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow};
use clap::Subcommand;

use itala_note::parse::SyntaxModel;
use itala_note::render::{RenderKind, RenderNode, RenderTree};
use itala_note::split::split_frontmatter;

/// SGR reset; every styled span is closed explicitly.
const RESET: &str = "\x1b[0m";

/// Document engine operations.
#[derive(Debug, Subcommand)]
pub enum DocAction {
    /// Render a note's body to the terminal.
    Render {
        /// Path of the markdown file to render.
        path: PathBuf,
    },
}

/// Dispatches a `doc` subcommand (sync: rendering touches no async I/O).
pub fn handle_doc(action: DocAction) -> Result<()> {
    let DocAction::Render { path } = action;
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let model =
        SyntaxModel::parse(&text).map_err(|e| anyhow!("parsing {}: {e}", path.display()))?;
    let tree = RenderTree::build(&model, &text);
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    out.write_all(render_ansi(&tree, &text).as_bytes())
        .context("write stdout")?;
    out.flush().context("flush stdout")
}

/// Renders the tree over `text` into one ANSI-styled string.
///
/// Frontmatter never renders: raw gap text is clamped to the body, so the
/// region before the first construct (frontmatter and its delimiters) is
/// skipped while inter-block gaps keep the document's layout.
fn render_ansi(tree: &RenderTree, text: &str) -> String {
    let body_start = split_frontmatter(text).body_range.start;
    let floor = text[..body_start].chars().count();
    let mut out = String::with_capacity(text.len());
    emit_node(&mut out, tree.root(), text, floor);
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
fn emit_node(out: &mut String, node: &RenderNode, text: &str, floor: usize) {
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
            emit_node(out, child, text, floor);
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
/// survive: they are document layout, not terminal commands.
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
