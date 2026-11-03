//! Link extraction and resolution semantics (M2).
//!
//! Extraction is parse-side and pure: it projects the typed
//! [`SyntaxModel`] (plus the document text it was
//! parsed from) into a per-document [`LinkIndex`] — every wikilink, embed,
//! tag, and md-link destination with its source span. Resolution is a seam
//! ([`LinkResolver`]) the vault (and later the graph context) implements
//! against real storage; this crate never touches the VFS.
//!
//! Field policy is verbatim — the same rule as the doc-parse extension
//! scan: parts are carried losslessly (block anchors keep their `^`, tag
//! names drop only the leading `#` delimiter), and consumers normalize.
//! Everything, including dropped syntax like `|display`, stays recoverable
//! from an entry's span.

use crate::char_offsets::CharOffsets;
use crate::model::Span;
use crate::parse::{SyntaxKind, SyntaxModel};
use itala_kernel::vfs_types::VfsPath;
use serde::Serialize;
use smol_str::SmolStr;

/// A link-shaped target extracted from a document.
///
/// `#[non_exhaustive]` because the set grows with the grammar (footnotes
/// and friends); consumers must keep a `_` arm.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub enum LinkTarget {
    /// `[[Note]]`, `[[Note|display]]`, `[[Note#heading]]`, `[[Note#^block]]`.
    /// `note` is the verbatim target part before the first `#`; `anchor`
    /// keeps a block anchor's `^`. Display text is not carried — slice the
    /// entry's span to recover it.
    Wiki {
        /// Note name before the first `#`/`|`, verbatim.
        note: SmolStr,
        /// Verbatim anchor after the first `#` in the target part; block
        /// anchors keep their `^`.
        anchor: Option<SmolStr>,
    },
    /// `![[Note]]` and friends; same field semantics as [`LinkTarget::Wiki`]
    /// (a `|display` suffix is split off the note part, not carried).
    Embed {
        /// Note name before the first `#`/`|`, verbatim.
        note: SmolStr,
        /// Verbatim anchor after the first `#`; block anchors keep their `^`.
        anchor: Option<SmolStr>,
    },
    /// A plain md-link destination — inline links, autolinks, and images —
    /// kept as a verbatim string; no url crate, and whether a destination
    /// is external is the resolver's call, not extraction's.
    Url(SmolStr),
    /// `#tag`; the leading `#` (delimiter syntax, like `[[`/`]]`) is
    /// stripped, the rest is verbatim.
    Tag(SmolStr),
}

/// One extracted [`LinkTarget`] with its source span in whole-document
/// **char** offsets (the crate-wide coordinate system).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkEntry {
    /// The extracted target.
    pub target: LinkTarget,
    /// Char span, end-exclusive, slicing back to the exact source text.
    pub span: Span,
}

/// Every link-shaped thing in one document, span-ordered.
///
/// Built by [`LinkIndex::extract`] from a [`SyntaxModel`] and the text it
/// was parsed from; spans are directly usable against that text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LinkIndex {
    entries: Vec<LinkEntry>,
}

impl LinkIndex {
    /// Extracts every link-shaped target from `model`.
    ///
    /// Pure (no I/O): the model supplies targets for the Itala extensions,
    /// while tags and md-link destinations are recovered by slicing `text`
    /// at each node's span. Scope rules are inherited from the model —
    /// anything inside a code span was never a node, so it never becomes an
    /// entry. Entries whose spans no longer slice `text` (a model paired
    /// with different text) are dropped rather than trusted.
    ///
    /// Entries are ordered by span start, which the pre-order model already
    /// guarantees; the sort is stable insurance.
    #[must_use]
    pub fn extract(model: &SyntaxModel, text: &str) -> Self {
        // One conversion table for every entry: per-entry walks are
        // O(entries × length), which the vault rewrite path pays per note.
        let conv = CharOffsets::new(text);
        let mut entries = Vec::new();
        for node in model.nodes() {
            let target = match &node.kind {
                SyntaxKind::WikiLink { target, anchor, .. } => LinkTarget::Wiki {
                    note: target.clone(),
                    anchor: anchor.clone(),
                },
                SyntaxKind::Embed { target } => {
                    let (note, anchor) = split_embed_target(target);
                    LinkTarget::Embed { note, anchor }
                }
                SyntaxKind::Tag => {
                    let Some(name) = char_slice(text, &conv, node.span).strip_prefix('#') else {
                        continue;
                    };
                    LinkTarget::Tag(SmolStr::from(name))
                }
                SyntaxKind::Link | SyntaxKind::Image => {
                    let Some(dest) = inline_destination(char_slice(text, &conv, node.span)) else {
                        continue;
                    };
                    LinkTarget::Url(SmolStr::from(dest))
                }
                _ => continue,
            };
            entries.push(LinkEntry {
                target,
                span: node.span,
            });
        }
        entries.sort_by_key(|e| e.span.start);
        Self { entries }
    }

    /// The extracted entries, ordered by span start.
    #[must_use]
    pub fn entries(&self) -> &[LinkEntry] {
        &self.entries
    }

    /// Whether the document contains no links at all.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Splits an embed's verbatim inner target into note + anchor.
///
/// Mirrors the wikilink split: a `|display` suffix is dropped first (not
/// carried by [`LinkTarget::Embed`]), then the first `#` separates the
/// anchor (block anchors keep their `^`).
fn split_embed_target(target: &str) -> (SmolStr, Option<SmolStr>) {
    let left = target.find('|').map_or(target, |pipe| &target[..pipe]);
    left.find('#').map_or_else(
        || (SmolStr::from(left), None),
        |hash| {
            (
                SmolStr::from(&left[..hash]),
                Some(SmolStr::from(&left[hash + 1..])),
            )
        },
    )
}

/// Slices `text` at a char-offset span; empty when the span no longer fits
/// (model paired with different text).
fn char_slice<'a>(text: &'a str, conv: &CharOffsets, span: Span) -> &'a str {
    let start = conv.byte_of(text, span.start);
    let end = conv.byte_of(text, span.end);
    text.get(start..end).unwrap_or_default()
}

/// Recovers a destination from a full link/image/autolink span slice.
///
/// - `<uri>` autolinks: the angle-bracket interior, verbatim.
/// - `[text](dest …)` / `![alt](dest …)`: the part after the first `](` —
///   tree-sitter recognized the construct, so the text part's brackets are
///   balanced and the first `](` is the text/destination boundary — minus
///   the final `)`, with any title (first whitespace onward) dropped and a
///   `<…>`-bracketed destination unbracketed.
/// - Reference forms (`[text][ref]`, `[collapsed][]`, `[shortcut]`) carry
///   no destination in-node: `None` (their definitions live elsewhere).
fn inline_destination(link_text: &str) -> Option<&str> {
    if let Some(inner) = link_text
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
    {
        return (!inner.is_empty()).then_some(inner);
    }
    let bracketed = link_text.strip_prefix('!').unwrap_or(link_text);
    let body = bracketed.strip_prefix('[')?;
    let paren = body.find("](")?;
    let tail = body[paren + 2..].strip_suffix(')')?.trim();
    let dest = if let Some(rest) = tail.strip_prefix('<') {
        let close = rest.find('>')?;
        &rest[..close]
    } else {
        tail.split_whitespace().next()?
    };
    (!dest.is_empty()).then_some(dest)
}

// ---------------------------------------------------------------------------
// Resolution seam (DL-2)
// ---------------------------------------------------------------------------

/// The result of resolving a [`LinkTarget`] against real storage.
///
/// `#[non_exhaustive]` because the vault's answers may grow (ambiguous
/// matches, case-folded notes) as M3's graph context hardens its needs.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Resolution {
    /// Resolved to a path inside the vault. Covers notes and attachments
    /// alike — the extension stays visible in the path, and classifying is
    /// the consumer's job.
    Note(VfsPath),
    /// More than one note matched the target under the resolution policy.
    ///
    /// The resolver never picks silently; every candidate is surfaced so
    /// the consumer can disambiguate (typically by asking the user).
    /// Candidates keep census order, and the vector is never empty.
    Ambiguous {
        /// Every matching candidate path, in census order.
        candidates: Vec<VfsPath>,
    },
    /// An external target (URL) — never vault-resolved.
    External,
    /// Nothing in the vault matches the target.
    Missing,
}

/// The vault-side resolution seam: implemented by the vault (and later
/// M3's graph context) against real storage, consumed through this trait —
/// `itala-note` never touches the VFS.
pub trait LinkResolver {
    /// Resolves `target` against storage.
    ///
    /// Convention for non-path-shaped targets: URLs are
    /// [`Resolution::External`] and tags have no backing file, so they
    /// report [`Resolution::Missing`] — a tag is valid as a tag, it simply
    /// resolves to no path.
    fn resolve(&self, target: &LinkTarget) -> Resolution;
}
