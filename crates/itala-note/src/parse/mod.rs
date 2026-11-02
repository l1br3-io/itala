//! Incremental markdown syntax model (M2).
//!
//! tree-sitter types never appear in this crate's public API: the engine
//! stays swappable behind this module's own types (ADR-0009 containment
//! rule). The grammar crate is `tree-sitter-md` (the
//! `tree-sitter-grammars/tree-sitter-markdown` repo; its crates.io
//! publication was abandoned in 2021), consumed as a git dependency.
//!
//! DP-1 scope: minimal engine wiring + the spike diagnostics. The typed
//! syntax model lands with DP-2; incremental re-parse with DP-4.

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
        for i in 0..node.named_child_count() {
            // tree-sitter child indices are u32; a document exceeding
            // 2^32 named children per node is not a representable input.
            let idx = u32::try_from(i).expect("named child index fits u32");
            if let Some(child) = node.named_child(idx) {
                self.walk_block(child, f);
            }
        }
    }
}

/// Depth-first walk over named nodes of an inline tree, `f` pre-order.
fn walk_named(node: Node<'_>, f: &mut impl FnMut(&Node<'_>)) {
    f(&node);
    for i in 0..node.named_child_count() {
        let idx = u32::try_from(i).expect("named child index fits u32");
        if let Some(child) = node.named_child(idx) {
            walk_named(child, f);
        }
    }
}
