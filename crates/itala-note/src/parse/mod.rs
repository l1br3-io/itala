//! Incremental markdown syntax model (M2).
//!
//! tree-sitter types never appear in this crate's public API: the engine
//! stays swappable behind this module's own types (ADR-0009 containment
//! rule). The grammar crate is `tree-sitter-md` (the
//! `tree-sitter-grammars/tree-sitter-markdown` repo; its crates.io
//! publication was abandoned in 2021), consumed as a git dependency.
//!
//! DP-1 wired the engine and recorded the spike verdicts; DP-2 adds the
//! typed [`SyntaxModel`]; DP-3 layers the Itala extensions (the private `grammar` module);
//! DP-4 adds incremental re-parse.

mod grammar;
mod incremental;

pub use incremental::IncrementalParser;

use std::collections::HashMap;

use crate::model::Span;
use crate::split::split_frontmatter;
use serde::Serialize;
use smol_str::SmolStr;
use thiserror::Error as ThisError;
use tree_sitter::{Node, Parser, Tree};
use tree_sitter_md::{INLINE_LANGUAGE, LANGUAGE, MarkdownParser};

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
    /// An edit batch for [`IncrementalParser::apply`] violated its
    /// contract: edits must be span-ordered, non-overlapping, and within
    /// the document.
    #[error("edits must be span-ordered, non-overlapping, and in-bounds")]
    InvalidEdits,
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
    /// per ADR-0009 — see the private `grammar` module).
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
        let (body, body_start, shift) = parse_body_fresh(text)?;
        Ok(model_from_parts(&body, &text[body_start..], shift))
    }

    /// The typed nodes, pre-order.
    #[must_use]
    pub fn nodes(&self) -> &[SyntaxNode] {
        &self.nodes
    }
}

/// An inline tree plus the byte span of its owning block node — the
/// snapshot is the sound-reuse key (see [`reuse_inlines`]).
pub(super) type InlineEntry = (Tree, (usize, usize));

/// Inline trees keyed by owning block node id.
pub(super) type InlineMap = HashMap<usize, InlineEntry>;

/// A parsed body: the block tree plus an inline tree per inline node,
/// keyed by the block node id and snapshotted with the node's byte span
/// (the key to sound reuse; see [`reuse_inlines`]).
///
/// Itala drives the two grammars itself (same crates, same grammars —
/// ADR-0009 scope unchanged) instead of `tree_sitter_md::MarkdownParser`,
/// because that wrapper's incremental path reuses inline sub-nodes, which
/// can yield a different tree than a fresh parse. An inline tree enters
/// the map only as a fresh parse; reuse happens solely under conditions
/// that make a fresh parse provably identical, so the *incremental ==
/// full re-parse* property holds by construction.
pub(super) struct ParsedBody {
    /// The block-layer tree over the body.
    pub(super) block: Tree,
    /// Inline tree + owning node's byte span, per
    /// `inline`/`pipe_table_cell` block node.
    pub(super) inlines: InlineMap,
}

/// Splits frontmatter off `text` and parses the body: block pass, then a
/// fresh inline pass per inline node. Shared by [`SyntaxModel::parse`] and
/// [`IncrementalParser`].
///
/// Returns the parsed body plus the body's byte offset and the
/// frontmatter's char count (the whole-document span shift).
pub(super) fn parse_body_fresh(text: &str) -> Result<(ParsedBody, usize, usize), ParseError> {
    let split = split_frontmatter(text);
    let body_start = split.body_range.start;
    let shift = text[..body_start].chars().count();
    let body = &text[body_start..];

    let mut block_parser = Parser::new();
    block_parser
        .set_language(&LANGUAGE.into())
        .expect("block grammar loads (validated by tree-sitter-md's own tests)");
    let block = block_parser
        .parse(body.as_bytes(), None)
        .ok_or(ParseError::NoTree)?;

    let mut inline_parser = Parser::new();
    inline_parser
        .set_language(&INLINE_LANGUAGE.into())
        .expect("inline grammar loads (validated by tree-sitter-md's own tests)");
    let inlines = parse_inlines(&block, body.as_bytes(), &mut inline_parser)?;
    Ok((ParsedBody { block, inlines }, body_start, shift))
}

/// Parses a fresh inline tree for every inline node of `block`, reusing
/// entries from `old` where that is provably unobservable.
///
/// Reuse is sound when no edit region intersects the node (its subtree
/// bytes are unchanged, so its included ranges are unchanged up to a
/// shift) and an old entry's snapshotted span matches the node's span
/// minus the net byte delta of the edits entirely before it. The old
/// tree is then forward-shifted with the same `InputEdit`s (exactly what
/// `tree_sitter_md::MarkdownTree::edit` does to untouched inline trees —
/// structure-preserving), so it equals the fresh parse of the same
/// content at the shifted position.
///
/// `edits`/`edit_regions` are the edit descriptors and their byte
/// intervals in new-body coordinates (each interval spanning the union
/// of the old and new extents, conservative).
///
/// The traversal and the included-ranges computation replicate
/// `tree_sitter_md::MarkdownParser::parse_with_options` (bindings/rust/
/// parser.rs in the pinned grammar rev) node-for-node: visit every
/// `inline`/`pipe_table_cell` node at any depth without descending into
/// them, and give each the inline node's range minus its named children's
/// ranges, pairwise (first-to-second child, second-to-third, …, last to
/// end).
#[expect(
    clippy::cast_possible_wrap,
    reason = "byte offsets of real documents sit far below 2^63; the isize \
              arithmetic tracks edit deltas only"
)]
pub(super) fn reuse_inlines(
    block: &Tree,
    body: &[u8],
    inline_parser: &mut Parser,
    old: &mut InlineMap,
    edits: &[tree_sitter::InputEdit],
    edit_regions: &[std::ops::Range<usize>],
) -> Result<InlineMap, ParseError> {
    // Span-keyed index over `old` for content-identity lookups (spans are
    // unique: inline nodes are disjoint in the block layer).
    let mut old_by_span: HashMap<(usize, usize), usize> = HashMap::with_capacity(old.len());
    for (id, (_, span)) in &*old {
        old_by_span.insert(*span, *id);
    }

    let mut inlines = HashMap::new();
    let mut cursor = block.walk();
    'outer: loop {
        let kind = cursor.node().kind();
        if kind == "inline" || kind == "pipe_table_cell" {
            let node = cursor.node();
            let node_span = (node.start_byte(), node.end_byte());
            let untouched = !edit_regions
                .iter()
                .any(|r| r.start < node_span.1 && node_span.0 < r.end);
            // Net byte delta of the edits entirely before this node.
            let shift: isize = edits
                .iter()
                .zip(edit_regions)
                .filter(|(_, region)| region.end <= node_span.0)
                .map(|(edit, _)| edit.new_end_byte as isize - edit.old_end_byte as isize)
                .sum();
            let candidate = (
                node_span
                    .0
                    .checked_sub_signed(shift)
                    .expect("edits before the node keep its base span non-negative"),
                node_span
                    .1
                    .checked_sub_signed(shift)
                    .expect("edits before the node keep its base span non-negative"),
            );
            let entry = if untouched
                && old_by_span
                    .get(&candidate)
                    .is_some_and(|id| old.contains_key(id))
            {
                let (mut tree, _) = old
                    .remove(&old_by_span[&candidate])
                    .expect("index and map agree");
                if shift != 0 {
                    // Only the edits `shift` counted (entirely before this
                    // node) may be forwarded to the reused tree. An edit
                    // at or past the node's end never moves it — but
                    // `Tree::edit` stretches nodes that end exactly at
                    // the edit boundary, which a fresh parse would not
                    // (pinned by the inline-boundary regression seed).
                    for (edit, region) in edits.iter().zip(edit_regions) {
                        if region.end <= node_span.0 {
                            tree.edit(edit);
                        }
                    }
                }
                (tree, node_span)
            } else {
                let mut range = node.range();
                let mut ranges = Vec::new();
                if cursor.goto_first_child() {
                    while cursor.goto_next_sibling() {
                        if !cursor.node().is_named() {
                            continue;
                        }
                        let child_range = cursor.node().range();
                        ranges.push(tree_sitter::Range {
                            start_byte: range.start_byte,
                            start_point: range.start_point,
                            end_byte: child_range.start_byte,
                            end_point: child_range.start_point,
                        });
                        range.start_byte = child_range.end_byte;
                        range.start_point = child_range.end_point;
                    }
                    cursor.goto_parent();
                }
                ranges.push(range);
                inline_parser
                    .set_included_ranges(&ranges)
                    .expect("included ranges are ordered and within the body");
                let tree = inline_parser.parse(body, None).ok_or(ParseError::NoTree)?;
                (tree, node_span)
            };
            inlines.insert(node.id(), entry);

            // Advance without descending into the inline node.
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    break 'outer;
                }
            }
            continue;
        }
        if !cursor.goto_first_child() {
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    break 'outer;
                }
            }
        }
    }
    Ok(inlines)
}

/// Parses a fresh inline tree for every inline node of `block`.
fn parse_inlines(
    block: &Tree,
    body: &[u8],
    inline_parser: &mut Parser,
) -> Result<InlineMap, ParseError> {
    // A fresh parse has nothing to reuse and no edits.
    reuse_inlines(block, body, inline_parser, &mut HashMap::new(), &[], &[])
}

/// Builds the typed model from a parsed body: typed walk plus the
/// byte→char conversion, spans shifted by the frontmatter length.
pub(super) fn model_from_parts(body: &ParsedBody, text: &str, shift: usize) -> SyntaxModel {
    let conv = CharIndex::new(text);
    let mut nodes = Vec::new();
    typed_block(body, body.block.root_node(), text, &conv, shift, &mut nodes);
    SyntaxModel { nodes }
}

/// Typed walk over the block layer (emitting kinds for recognized
/// constructs), recursing into each block node's inline tree before its
/// named children — pre-order overall.
fn typed_block(
    body: &ParsedBody,
    node: Node<'_>,
    text: &str,
    conv: &CharIndex,
    shift: usize,
    out: &mut Vec<SyntaxNode>,
) {
    if let Some(kind) = block_kind(node, text) {
        out.push(typed_node(kind, node, conv, shift));
    }
    if let Some((inline, _)) = body.inlines.get(&node.id()) {
        typed_inline_root(inline.root_node(), text, conv, shift, out);
    }
    for child in named_children(node) {
        typed_block(body, child, text, conv, shift, out);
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
