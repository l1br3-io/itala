//! Incremental markdown syntax model (M2).
//!
//! tree-sitter types never appear in this crate's public API: the engine
//! stays swappable behind this module's own types (ADR-0009 containment
//! rule). The grammar crate is `tree-sitter-md` (the
//! `tree-sitter-grammars/tree-sitter-markdown` repo; its crates.io
//! publication was abandoned in 2021), consumed as a git dependency.
//!
//! DP-1 wired the engine and recorded the spike verdicts; DP-2 adds the
//! typed [`SyntaxModel`]; DP-3 layers the Itala extensions ([`grammar`]);
//! DP-4 adds incremental re-parse.

mod grammar;

use crate::model::Span;
use crate::split::split_frontmatter;
use serde::Serialize;
use smol_str::SmolStr;
use thiserror::Error as ThisError;
use tree_sitter::Node;
use tree_sitter_md::MarkdownParser;

/// Errors raised while parsing a markdown document.
///
/// `#[non_exhaustive]` so new failure modes can be added without a semver
/// break; callers must keep a `_` arm when matching exhaustively.
#[derive(Debug, ThisError)]
#[non_exhaustive]
pub enum ParseError {
    /// The engine produced no tree. Only reachable via parser
    /// timeout/cancellation callbacks, which Itala never sets; kept typed
    /// rather than panicking so the invariant is checkable.
    #[error("tree-sitter produced no tree")]
    NoTree,
}

/// A markdown document parsed by the two-pass engine.
///
/// Owns the block tree plus one inline tree per block node with inline
/// content (the grammar's split-parser design: the block pass finds
/// structure, the inline pass parses within included ranges). Opaque by
/// design — the typed syntax model (DP-2) is derived from this, and
/// tree-sitter types never escape this module.
#[derive(Debug)]
pub struct ParsedDocument {
    tree: tree_sitter_md::MarkdownTree,
}

impl ParsedDocument {
    /// Performs a full (non-incremental) parse of `text`.
    ///
    /// # Errors
    ///
    /// Returns [`ParseError::NoTree`] if the engine declines to produce a
    /// tree (unreachable without timeout/cancellation settings).
    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let mut parser = MarkdownParser::default();
        let tree = parser
            .parse(text.as_bytes(), None)
            .ok_or(ParseError::NoTree)?;
        Ok(Self { tree })
    }

    /// Number of named nodes across the block layer and every inline tree.
    ///
    /// DP-1 spike diagnostic; the typed model (DP-2) supersedes it for
    /// consumers, but it stays as a cheap walk sanity check.
    #[must_use]
    pub fn named_node_count(&self) -> usize {
        let mut count = 0;
        self.for_each_named(&mut |_| count += 1);
        count
    }

    /// Whether any named node in either layer has exactly `kind`.
    ///
    /// DP-1 spike diagnostic, and the canary used by the tests to pin the
    /// ADR-0009 grammar verdict (the shipped grammar emits no `wiki_link`
    /// or `tag` nodes).
    #[must_use]
    pub fn contains_kind(&self, kind: &str) -> bool {
        let mut found = false;
        self.for_each_named(&mut |node| found |= node.kind() == kind);
        found
    }

    /// Visits every named node in the block tree and, for each block node
    /// that has one, its inline tree (pre-order).
    fn for_each_named(&self, f: &mut impl FnMut(&Node<'_>)) {
        self.walk_block(self.tree.block_tree().root_node(), f);
    }

    /// Block-layer walk: visits `node`, then its inline tree if present,
    /// then recurses into named children (inline trees hang off
    /// `inline`/`pipe_table_cell` nodes at any depth, not just the root's
    /// direct children).
    fn walk_block(&self, node: Node<'_>, f: &mut impl FnMut(&Node<'_>)) {
        f(&node);
        if let Some(inline) = self.tree.inline_tree(&node) {
            walk_named(inline.root_node(), f);
        }
        for child in named_children(node) {
            self.walk_block(child, f);
        }
    }

    /// Typed walk driving [`SyntaxModel`]: block layer first (emitting
    /// kinds for recognized constructs), recursing into each block node's
    /// inline tree before its named children — pre-order overall.
    fn walk_typed(&self, body: &str, conv: &CharIndex, shift: usize, out: &mut Vec<SyntaxNode>) {
        self.typed_block(self.tree.block_tree().root_node(), body, conv, shift, out);
    }

    fn typed_block(
        &self,
        node: Node<'_>,
        body: &str,
        conv: &CharIndex,
        shift: usize,
        out: &mut Vec<SyntaxNode>,
    ) {
        if let Some(kind) = block_kind(node, body) {
            out.push(typed_node(kind, node, conv, shift));
        }
        if let Some(inline) = self.tree.inline_tree(&node) {
            typed_inline_root(inline.root_node(), body, conv, shift, out);
        }
        for child in named_children(node) {
            self.typed_block(child, body, conv, shift, out);
        }
    }
}

/// Depth-first walk over named nodes of an inline tree, `f` pre-order.
fn walk_named(node: Node<'_>, f: &mut impl FnMut(&Node<'_>)) {
    f(&node);
    for child in named_children(node) {
        walk_named(child, f);
    }
}

/// Iterates the named children of `node`, in positional order.
fn named_children(node: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    (0..node.named_child_count()).filter_map(move |i| {
        // tree-sitter child indices are u32; a document exceeding 2^32
        // named children per node is not a representable input.
        let idx = u32::try_from(i).expect("named child index fits u32");
        node.named_child(idx)
    })
}

// ---------------------------------------------------------------------------
// DP-2: typed syntax model
// ---------------------------------------------------------------------------

/// A construct recognized in a markdown document.
///
/// `#[non_exhaustive]` because the set grows with Itala's grammar layer
/// (wikilinks, embeds, tags land in DP-3); consumers must keep a `_` arm.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub enum SyntaxKind {
    /// ATX (`# …`) or setext (underline) heading, levels 1–6.
    Heading {
        /// Heading level, 1 (top) through 6.
        level: u8,
    },
    /// A paragraph block.
    Paragraph,
    /// `*emphasis*` / `_emphasis_` inline span.
    Emphasis,
    /// `**strong**` / `__strong__` inline span.
    Strong,
    /// `` `code span` `` inline span.
    CodeSpan,
    /// Fenced or indented code block; `info` is the fence's info string
    /// (empty for bare fences and indented blocks).
    CodeBlock {
        /// Verbatim info-string text after the opening fence.
        info: SmolStr,
    },
    /// A `> …` block quote (nesting is recoverable from span containment).
    BlockQuote,
    /// One list item; `ordered` distinguishes `1.`/`1)` from bullets.
    ListItem {
        /// Whether the item belongs to an ordered list.
        ordered: bool,
    },
    /// A pipe table.
    Table,
    /// Any link form: inline, autolink, or the reference variants.
    Link,
    /// `![…](…)` image.
    Image,
    /// `---` / `***` / `___` thematic break.
    ThematicBreak,
    /// `[[target#anchor|display]]` wikilink (Itala extension, range-scanned
    /// per ADR-0009 — see [`grammar`]).
    WikiLink {
        /// Note name before the first `|` or `#`, verbatim.
        target: SmolStr,
        /// Display text after the first `|`, if present.
        display: Option<SmolStr>,
        /// Anchor after the first `#` in the target part; block anchors
        /// keep their `^`.
        anchor: Option<SmolStr>,
    },
    /// `![[target]]` embed (Itala extension).
    Embed {
        /// Verbatim inner target (may carry `#anchor` suffixes).
        target: SmolStr,
    },
    /// `#tag` (Itala extension). The tag text, leading `#` included, is
    /// recoverable from the span.
    Tag,
}

/// One typed node of a [`SyntaxModel`]: a construct plus its span in
/// whole-document **char** offsets (the crate-wide coordinate system;
/// byte offsets never cross this module's public boundary).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyntaxNode {
    /// The construct covering the span.
    pub kind: SyntaxKind,
    /// Char span, end-exclusive, in whole-document coordinates.
    pub span: Span,
}

/// The typed syntax model of one document.
///
/// Flat pre-order node list; nesting is recoverable from span containment.
/// Produced by the full pipeline — frontmatter hand-off (the shipped
/// frontmatter parser stays authoritative for the top block), body parse,
/// byte→char conversion — so spans are directly usable against the
/// original document text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyntaxModel {
    nodes: Vec<SyntaxNode>,
}

impl SyntaxModel {
    /// Fully parses `text` (frontmatter included) into a typed model.
    ///
    /// Frontmatter is split off first; tree-sitter parses the body only;
    /// resulting spans are shifted into whole-document char coordinates.
    ///
    /// # Errors
    ///
    /// Returns [`ParseError::NoTree`] if the engine declines to produce a
    /// tree (unreachable without timeout/cancellation settings).
    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let split = split_frontmatter(text);
        let body_start = split.body_range.start;
        let body = &text[split.body_range];
        let shift = text[..body_start].chars().count();
        let parsed = ParsedDocument::parse(body)?;
        Ok(Self::build(body, &parsed, shift))
    }

    fn build(body: &str, parsed: &ParsedDocument, shift: usize) -> Self {
        let conv = CharIndex::new(body);
        let mut nodes = Vec::new();
        parsed.walk_typed(body, &conv, shift, &mut nodes);
        Self { nodes }
    }

    /// The typed nodes, pre-order.
    #[must_use]
    pub fn nodes(&self) -> &[SyntaxNode] {
        &self.nodes
    }
}

/// Maps a block-layer node to its typed kind, if recognized.
fn block_kind(node: Node<'_>, body: &str) -> Option<SyntaxKind> {
    match node.kind() {
        "atx_heading" => Some(SyntaxKind::Heading {
            level: atx_level(node)?,
        }),
        "setext_heading" => Some(SyntaxKind::Heading {
            level: setext_level(node)?,
        }),
        "paragraph" => Some(SyntaxKind::Paragraph),
        "fenced_code_block" => Some(SyntaxKind::CodeBlock {
            info: info_string(node, body),
        }),
        "indented_code_block" => Some(SyntaxKind::CodeBlock {
            info: SmolStr::default(),
        }),
        "block_quote" => Some(SyntaxKind::BlockQuote),
        "list_item" => Some(SyntaxKind::ListItem {
            ordered: is_ordered(node),
        }),
        "pipe_table" => Some(SyntaxKind::Table),
        "thematic_break" => Some(SyntaxKind::ThematicBreak),
        _ => None,
    }
}

/// ATX heading level from its `atx_h{1..6}_marker` child.
fn atx_level(node: Node<'_>) -> Option<u8> {
    named_children(node).find_map(|c| match c.kind() {
        "atx_h1_marker" => Some(1),
        "atx_h2_marker" => Some(2),
        "atx_h3_marker" => Some(3),
        "atx_h4_marker" => Some(4),
        "atx_h5_marker" => Some(5),
        "atx_h6_marker" => Some(6),
        _ => None,
    })
}

/// Setext heading level from its `setext_h{1,2}_underline` child.
fn setext_level(node: Node<'_>) -> Option<u8> {
    named_children(node).find_map(|c| match c.kind() {
        "setext_h1_underline" => Some(1),
        "setext_h2_underline" => Some(2),
        _ => None,
    })
}

/// Info-string text of a fenced code block, empty when absent.
fn info_string(node: Node<'_>, body: &str) -> SmolStr {
    named_children(node)
        .find(|c| c.kind() == "info_string")
        .map(|c| SmolStr::from(&body[c.start_byte()..c.end_byte()]))
        .unwrap_or_default()
}

/// Whether a list item uses an ordered marker (`.` or `)` after digits).
fn is_ordered(node: Node<'_>) -> bool {
    named_children(node).any(|c| matches!(c.kind(), "list_marker_dot" | "list_marker_parenthesis"))
}

/// Maps an inline-layer node to its typed kind, if recognized.
fn inline_kind(node: Node<'_>) -> Option<SyntaxKind> {
    match node.kind() {
        "emphasis" => Some(SyntaxKind::Emphasis),
        "strong_emphasis" => Some(SyntaxKind::Strong),
        "code_span" => Some(SyntaxKind::CodeSpan),
        "inline_link"
        | "uri_autolink"
        | "email_autolink"
        | "full_reference_link"
        | "collapsed_reference_link"
        | "shortcut_link" => Some(SyntaxKind::Link),
        "image" => Some(SyntaxKind::Image),
        _ => None,
    }
}

/// Inline-layer typed walk for one inline tree root: pre-order typed nodes,
/// then the Itala extension scan (the ADR-0009 range-scan fallback). The
/// batch is kept ordered by span start (stable, so pre-order parents stay
/// ahead of their children); for extension-free content the sort is a no-op.
fn typed_inline_root(
    root: Node<'_>,
    body: &str,
    conv: &CharIndex,
    shift: usize,
    out: &mut Vec<SyntaxNode>,
) {
    let batch_start = out.len();
    let mut code_spans = Vec::new();
    let mut tag_blocked = Vec::new();
    typed_inline(root, conv, shift, out, &mut code_spans, &mut tag_blocked);
    grammar::scan(
        root.start_byte()..root.end_byte(),
        &code_spans,
        &tag_blocked,
        body,
        conv,
        shift,
        out,
    );

    // Suppress the grammar's phantom links: with the Obsidian rules
    // compiled out, tree-sitter shapes `[[x]]` fragments as shortcut links
    // and `![[x]]` as images. A Link/Image contained in (or equal to) an
    // extension's span is that syntax, not a real construct.
    let mut batch = out.split_off(batch_start);
    let ext_spans: Vec<Span> = batch
        .iter()
        .filter(|n| {
            matches!(
                n.kind,
                SyntaxKind::WikiLink { .. } | SyntaxKind::Embed { .. }
            )
        })
        .map(|n| n.span)
        .collect();
    if !ext_spans.is_empty() {
        batch.retain(|n| {
            !matches!(n.kind, SyntaxKind::Link | SyntaxKind::Image)
                || !ext_spans
                    .iter()
                    .any(|e| n.span.start >= e.start && n.span.end <= e.end)
        });
    }
    batch.sort_by_key(|n| n.span.start);
    out.extend(batch);
}

/// Inline-layer typed walk, pre-order, collecting the byte ranges the
/// extension scan works around: code-span interiors (which block every
/// extension) and link/image interiors (which additionally block tags —
/// tags inside links are not tags, mirroring Obsidian's observable
/// behavior; links do *not* block wikilinks, because the grammar shapes
/// `[[…]]` fragments as shortcut links).
fn typed_inline(
    node: Node<'_>,
    conv: &CharIndex,
    shift: usize,
    out: &mut Vec<SyntaxNode>,
    code_spans: &mut Vec<std::ops::Range<usize>>,
    tag_blocked: &mut Vec<std::ops::Range<usize>>,
) {
    if let Some(kind) = inline_kind(node) {
        out.push(typed_node(kind, node, conv, shift));
    }
    if node.kind() == "code_span" {
        code_spans.push(node.start_byte()..node.end_byte());
    }
    if excluded_inline(node.kind()) {
        tag_blocked.push(node.start_byte()..node.end_byte());
    }
    for child in named_children(node) {
        typed_inline(child, conv, shift, out, code_spans, tag_blocked);
    }
}

/// Whether an inline node's full range is skipped by the extension scan.
fn excluded_inline(kind: &str) -> bool {
    matches!(
        kind,
        "code_span"
            | "image"
            | "inline_link"
            | "uri_autolink"
            | "email_autolink"
            | "full_reference_link"
            | "collapsed_reference_link"
            | "shortcut_link"
    )
}

/// Converts a tree node to a typed node with whole-document char span.
fn typed_node(kind: SyntaxKind, node: Node<'_>, conv: &CharIndex, shift: usize) -> SyntaxNode {
    let start = shift + conv.byte_to_char(node.start_byte());
    let end = shift + conv.byte_to_char(node.end_byte());
    SyntaxNode {
        kind,
        span: Span::new(start, end).expect("tree-sitter node spans are ordered"),
    }
}

/// Byte→char offset conversion for the body text: the one sanctioned
/// conversion point in the workspace (ADR-0009). ASCII bodies are identity
/// (byte offset == char offset); otherwise a sorted table of char-start
/// byte offsets is binary-searched per query.
struct CharIndex {
    ascii: bool,
    char_starts: Vec<usize>,
}

impl CharIndex {
    fn new(text: &str) -> Self {
        let ascii = text.is_ascii();
        let char_starts = if ascii {
            Vec::new()
        } else {
            text.char_indices().map(|(b, _)| b).collect()
        };
        Self { ascii, char_starts }
    }

    /// Converts a byte offset (on a char boundary, as tree-sitter node
    /// edges always are) to its char index.
    fn byte_to_char(&self, byte: usize) -> usize {
        if self.ascii {
            return byte;
        }
        self.char_starts.partition_point(|&b| b < byte)
    }
}
