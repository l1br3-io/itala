//! The render tree IR: [`RenderNode`] tree built from a
//! [`SyntaxModel`](crate::parse::SyntaxModel).

use serde::Serialize;
use smol_str::SmolStr;

use crate::model::Span;
use crate::parse::{SyntaxKind, SyntaxModel};

/// One node of the semantic render tree: a construct's meaning plus its
/// source span and nested children.
///
/// Kinds are semantics only — no color, layout, or platform types. Spans
/// are whole-document **char** offsets (the crate-wide coordinate system),
/// end-exclusive, and always address the source the tree was built from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub enum RenderKind {
    /// The document root; spans the entire source (frontmatter included,
    /// though no construct ever lands inside it).
    Document,
    /// ATX or setext heading, levels 1–6.
    Heading {
        /// Heading level, 1 (top) through 6.
        level: u8,
    },
    /// A paragraph block.
    Paragraph,
    /// Source text between two construct siblings inside an inline
    /// container — synthesized at build time, never parsed. The content is
    /// exactly the verbatim source slice of the node's span.
    Text {
        /// The verbatim source text this node covers.
        content: SmolStr,
    },
    /// `*emphasis*` / `_emphasis_`.
    Emphasis,
    /// `**strong**` / `__strong__`.
    Strong,
    /// `` `code span` `` inline span.
    CodeSpan,
    /// Fenced or indented code block; `info` is the fence's info string
    /// (empty for bare fences and indented blocks).
    CodeBlock {
        /// Verbatim info-string text after the opening fence.
        info: SmolStr,
    },
    /// A `> …` block quote.
    BlockQuote,
    /// One list item; `ordered` distinguishes `1.`/`1)` from bullets.
    ListItem {
        /// Whether the item belongs to an ordered list.
        ordered: bool,
    },
    /// A pipe table.
    Table,
    /// `---` / `***` / `___` thematic break.
    ThematicBreak,
    /// `[[target#anchor|display]]` wikilink (Itala extension). Field
    /// semantics are verbatim, inherited from the syntax model.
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
    /// `#tag` (Itala extension); the tag text, leading `#` included, is
    /// recoverable from the span.
    Tag,
    /// Any link form: inline, autolink, or the reference variants.
    Link,
    /// `![…](…)` image.
    Image,
}

/// A node of the [`RenderTree`]: kind, source span, children.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RenderNode {
    /// The construct covering the span.
    pub kind: RenderKind,
    /// Char span, end-exclusive, into the source the tree was built from.
    pub span: Span,
    /// Nested nodes, in span order.
    pub children: Vec<Self>,
}

/// The semantic render tree of one document: a [`RenderKind::Document`]
/// root whose subtree covers every recognized construct.
///
/// Built from a [`SyntaxModel`] and the text it was parsed from;
/// renderers derive presentation from kinds and spans, never the reverse.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RenderTree {
    root: RenderNode,
}

impl RenderTree {
    /// Builds the tree from `model` over `text`.
    ///
    /// The flat pre-order model is nested by span containment (the model's
    /// own recoverable-nesting property), so children always sit inside
    /// their parent. Nodes whose spans run past `text` (a model paired
    /// with different text) are dropped rather than trusted — the same
    /// policy as [`LinkIndex`](crate::links::LinkIndex::extract).
    ///
    /// Within inline containers ([`RenderKind::Paragraph`], [`RenderKind::Heading`],
    /// emphasis, strong, links, images) the gaps *between* consecutive
    /// construct children are materialized as [`RenderKind::Text`] nodes
    /// carrying the verbatim source slice. Text around the child extent —
    /// leading text, trailing text, markers like `#`/`>`/`-`, block
    /// newlines — stays recoverable from the parent span and is deliberately
    /// not duplicated into nodes: deriving that presentation is renderer
    /// work.
    #[must_use]
    pub fn build(model: &SyntaxModel, text: &str) -> Self {
        let total = text.chars().count();
        let mut root = RenderNode {
            kind: RenderKind::Document,
            // 0 <= total by construction, so the literal span is well-formed.
            span: Span {
                start: 0,
                end: total,
            },
            children: Vec::new(),
        };

        // In-bounds pre-filter, then the containment descent.
        let mut nodes = model.nodes().iter().filter(|n| n.span.end <= total);
        attach_children(&mut root, &mut nodes.by_ref().peekable());

        let conv = CharOffsets::new(text);
        synthesize_text(&mut root, text, &conv);
        Self { root }
    }

    /// The document root.
    #[must_use]
    pub const fn root(&self) -> &RenderNode {
        &self.root
    }
}

/// Moves every leading run of `nodes` contained in `parent` under it, as
/// pre-order siblings. The first node not contained ends the run (it
/// belongs to an ancestor); recursion restores pre-order overall.
fn attach_children<'a, I>(parent: &mut RenderNode, nodes: &mut std::iter::Peekable<I>)
where
    I: Iterator<Item = &'a crate::parse::SyntaxNode>,
{
    while let Some(next) = nodes.peek() {
        if next.span.start < parent.span.start || next.span.end > parent.span.end {
            break;
        }
        let node = nodes.next().expect("peeked just above");
        let mut child = RenderNode {
            kind: render_kind(&node.kind),
            span: node.span,
            children: Vec::new(),
        };
        attach_children(&mut child, nodes);
        parent.children.push(child);
    }
}

/// Maps a syntax kind to its render kind.
///
/// The match is exhaustive within the crate: a new [`SyntaxKind`] variant
/// is a compile error here, deliberately forcing the IR to grow with the
/// grammar.
fn render_kind(kind: &SyntaxKind) -> RenderKind {
    match kind {
        SyntaxKind::Heading { level } => RenderKind::Heading { level: *level },
        SyntaxKind::Paragraph => RenderKind::Paragraph,
        SyntaxKind::Emphasis => RenderKind::Emphasis,
        SyntaxKind::Strong => RenderKind::Strong,
        SyntaxKind::CodeSpan => RenderKind::CodeSpan,
        SyntaxKind::CodeBlock { info } => RenderKind::CodeBlock { info: info.clone() },
        SyntaxKind::BlockQuote => RenderKind::BlockQuote,
        SyntaxKind::ListItem { ordered } => RenderKind::ListItem { ordered: *ordered },
        SyntaxKind::Table => RenderKind::Table,
        SyntaxKind::ThematicBreak => RenderKind::ThematicBreak,
        SyntaxKind::Link => RenderKind::Link,
        SyntaxKind::Image => RenderKind::Image,
        SyntaxKind::WikiLink {
            target,
            display,
            anchor,
        } => RenderKind::WikiLink {
            target: target.clone(),
            display: display.clone(),
            anchor: anchor.clone(),
        },
        SyntaxKind::Embed { target } => RenderKind::Embed {
            target: target.clone(),
        },
        SyntaxKind::Tag => RenderKind::Tag,
    }
}

/// Whether a kind's children are inline content (so inter-child gaps are
/// materialized as [`RenderKind::Text`]). Block containers keep their
/// block children as-is; leaf constructs never have children.
const fn is_inline_container(kind: &RenderKind) -> bool {
    matches!(
        kind,
        RenderKind::Paragraph
            | RenderKind::Heading { .. }
            | RenderKind::Emphasis
            | RenderKind::Strong
            | RenderKind::Link
            | RenderKind::Image
    )
}

/// Materializes the between-children text of every inline container,
/// pre-order. Inserted nodes are leaves, so the recursion stays exact.
fn synthesize_text(node: &mut RenderNode, text: &str, conv: &CharOffsets) {
    if is_inline_container(&node.kind) {
        let children = std::mem::take(&mut node.children);
        let mut with_text = Vec::with_capacity(children.len() * 2);
        let mut prev_end: Option<usize> = None;
        for child in children {
            if let Some(pe) = prev_end
                && child.span.start > pe
            {
                with_text.push(RenderNode {
                    kind: RenderKind::Text {
                        content: conv.slice(text, pe, child.span.start),
                    },
                    // The guard above guarantees pe < child.span.start.
                    span: Span {
                        start: pe,
                        end: child.span.start,
                    },
                    children: Vec::new(),
                });
            }
            prev_end = Some(child.span.end);
            with_text.push(child);
        }
        node.children = with_text;
    }
    for child in &mut node.children {
        synthesize_text(child, text, conv);
    }
}

/// Char→byte offset conversion for source slicing, mirroring the parse
/// module's converter: ASCII sources are identity (char offset == byte
/// offset); otherwise a table of char-start byte offsets is indexed
/// directly. Bound checks are the caller's (spans were validated in-bounds).
struct CharOffsets {
    ascii: bool,
    char_starts: Vec<usize>,
}

impl CharOffsets {
    fn new(text: &str) -> Self {
        let ascii = text.is_ascii();
        let char_starts = if ascii {
            Vec::new()
        } else {
            text.char_indices().map(|(b, _)| b).collect()
        };
        Self { ascii, char_starts }
    }

    /// Slices chars `[start, end)` of `text` (caller guarantees
    /// `end <= total chars`), verbatim.
    fn slice(&self, text: &str, start: usize, end: usize) -> SmolStr {
        if self.ascii {
            return SmolStr::from(&text[start..end]);
        }
        let from = self.char_starts[start];
        let to = if end == self.char_starts.len() {
            text.len()
        } else {
            self.char_starts[end]
        };
        SmolStr::from(&text[from..to])
    }
}
