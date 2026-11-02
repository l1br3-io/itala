//! Itala grammar extensions: wikilinks, embeds, tags (DP-3).
//!
//! ADR-0009 spike verdict (a): the shipped tree-sitter-markdown grammar
//! has the Obsidian extension rules compiled out (generation-time toggles;
//! pinned by the canary test in `tests/parse.rs`), so these constructs are
//! a **post-hoc range scan** in plain Rust over inline content — never
//! grammar forks or query injections. That keeps the semantics (anchors,
//! block refs, display text, Obsidian tag scope rules) in reviewable,
//! unit-testable code.
//!
//! This module is tree-sitter-free by construction: it consumes byte
//! ranges and body text only.

use std::ops::Range;

use smol_str::SmolStr;

use super::{CharIndex, SyntaxKind, SyntaxNode};
use crate::model::Span;

/// Scans one inline root's byte range for Itala extension nodes.
///
/// Two passes, mirroring the scope rules the corpus tests pin:
///
/// - **Wikilinks/embeds** scan everything except code-span interiors —
///   crucially *not* excluding link nodes, because the grammar parses the
///   inner `[Note]` of `[[Note]]` as a `shortcut_link` (and `![[x]]` as an
///   `image`), so link exclusions would carve up the syntax itself.
/// - **Tags** additionally skip link/image interiors (tags inside links
///   are not tags) and every extension range found by the first pass
///   (`[[Note#anchor]]` is a wikilink, not an `#anchor` tag).
///
/// Both exclusion lists must be start-ordered (they are, coming from a
/// pre-order walk; the merged tag list is sorted here).
pub(super) fn scan(
    region: Range<usize>,
    code_spans: &[Range<usize>],
    tag_blocked: &[Range<usize>],
    body: &str,
    conv: &CharIndex,
    shift: usize,
    out: &mut Vec<SyntaxNode>,
) {
    // Pass 1: wikilinks and embeds, blocked by code spans only.
    let mut found: Vec<Range<usize>> = Vec::new();
    for slice in subtract(region.clone(), code_spans) {
        scan_wikilinks(slice, body, conv, shift, out, &mut found);
    }

    // Pass 2: tags, blocked by links/images, code spans, and pass-1 hits.
    let mut blocked = tag_blocked.to_vec();
    blocked.extend(code_spans.iter().cloned());
    blocked.extend(found.iter().cloned());
    blocked.sort_unstable_by_key(|r| r.start);
    for slice in subtract(region, &blocked) {
        scan_tags(slice, body, conv, shift, out);
    }
}

/// Yields the contiguous sub-ranges of `region` minus `holes`.
///
/// `holes` must be start-ordered; overlaps are tolerated.
fn subtract(region: Range<usize>, holes: &[Range<usize>]) -> impl Iterator<Item = Range<usize>> {
    let mut cursor = region.start;
    let holes = holes
        .iter()
        .filter(|h| h.end > region.start && h.start < region.end)
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .chain(std::iter::once(region.end..region.end)); // sentinel flush
    holes.filter_map(move |hole| {
        let slice = if hole.start > cursor {
            Some(cursor..hole.start.min(region.end))
        } else {
            None
        };
        cursor = cursor.max(hole.end);
        slice
    })
}

/// Scans one contiguous slice for `![[embed]]` and `[[wikilink]]`.
///
/// Byte-wise stepping is safe for matching: the patterns are ASCII, and
/// UTF-8 continuation bytes (≥ 0x80) can never be confused with them.
fn scan_wikilinks(
    range: Range<usize>,
    body: &str,
    conv: &CharIndex,
    shift: usize,
    out: &mut Vec<SyntaxNode>,
    found: &mut Vec<Range<usize>>,
) {
    let bytes = body.as_bytes();
    let mut i = range.start;
    while i < range.end {
        match bytes[i] {
            // Embed: `![[…]]` — checked before the wikilink arm so the `!`
            // is consumed and the construct never doubles as a wikilink.
            b'!' if bytes.get(i + 1) == Some(&b'[') && bytes.get(i + 2) == Some(&b'[') => {
                if let Some(close) = find_close(bytes, i + 3, range.end) {
                    push(
                        SyntaxKind::Embed {
                            target: SmolStr::from(&body[i + 3..close]),
                        },
                        i,
                        close + 2,
                        conv,
                        shift,
                        out,
                    );
                    found.push(i..close + 2);
                    i = close + 2;
                    continue;
                }
            }
            // Wikilink: `[[…]]` (bare/openers without a close stay text).
            b'[' if bytes.get(i + 1) == Some(&b'[') => {
                if let Some(close) = find_close(bytes, i + 2, range.end) {
                    if let Some(kind) = wiki_link_kind(&body[i + 2..close]) {
                        push(kind, i, close + 2, conv, shift, out);
                    }
                    // `[[]]` (empty inner) consumes the brackets but adds
                    // no node; either way the construct is behind us.
                    found.push(i..close + 2);
                    i = close + 2;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// Scans one contiguous slice for `#tag`.
fn scan_tags(
    range: Range<usize>,
    body: &str,
    conv: &CharIndex,
    shift: usize,
    out: &mut Vec<SyntaxNode>,
) {
    let bytes = body.as_bytes();
    let mut i = range.start;
    while i < range.end {
        if bytes[i] == b'#' && tag_start_allowed(body, i) {
            let end = tag_end(body, i + 1, range.end);
            if end > i + 1 {
                push(SyntaxKind::Tag, i, end, conv, shift, out);
                i = end;
                continue;
            }
        }
        i += 1;
    }
}

/// Finds the `]]` closing a wikilink/embed opened before `from`; `None` on
/// a newline first (they never span lines) or at the slice end.
fn find_close(bytes: &[u8], from: usize, end: usize) -> Option<usize> {
    let mut i = from;
    while i < end {
        match bytes[i] {
            b'\n' => return None,
            b']' if bytes.get(i + 1) == Some(&b']') => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// Splits wikilink inner text into `target`, optional `display` (after the
/// first `|`), and optional `anchor` (after the first `#` in the target
/// part; block anchors keep their `^`). All parts verbatim — lossless;
/// consumers normalize. `None` for whitespace-only inner (`[[]]`).
fn wiki_link_kind(inner: &str) -> Option<SyntaxKind> {
    if inner.trim().is_empty() {
        return None;
    }
    let (left, display) = inner.find('|').map_or((inner, None), |pipe| {
        (&inner[..pipe], Some(SmolStr::from(&inner[pipe + 1..])))
    });
    let (target, anchor) = left.find('#').map_or_else(
        || (SmolStr::from(left), None),
        |hash| {
            (
                SmolStr::from(&left[..hash]),
                Some(SmolStr::from(&left[hash + 1..])),
            )
        },
    );
    Some(SyntaxKind::WikiLink {
        target,
        display,
        anchor,
    })
}

/// A tag's `#` must sit at document start or after a whitespace character
/// (`mid#word` is not a tag — mirrors Obsidian's observed behavior). The
/// previous character is taken from the whole body, not the current slice,
/// so boundaries right after code spans/links still see their backticks
/// and brackets.
fn tag_start_allowed(body: &str, hash_byte: usize) -> bool {
    if hash_byte == 0 {
        return true;
    }
    body[..hash_byte]
        .chars()
        .next_back()
        .is_some_and(char::is_whitespace)
}

/// One past the last tag character starting at `from`.
fn tag_end(body: &str, from: usize, end: usize) -> usize {
    let mut pos = from;
    for c in body[from..end].chars() {
        if !is_tag_char(c) {
            break;
        }
        pos += c.len_utf8();
    }
    pos
}

/// Tag characters: Unicode letters and digits, `_`, `-`, `/` (nested tags).
fn is_tag_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '/')
}

/// Appends an extension node with its whole-document char span.
fn push(
    kind: SyntaxKind,
    start_byte: usize,
    end_byte: usize,
    conv: &CharIndex,
    shift: usize,
    out: &mut Vec<SyntaxNode>,
) {
    let start = shift + conv.byte_to_char(start_byte);
    let end = shift + conv.byte_to_char(end_byte);
    out.push(SyntaxNode {
        kind,
        span: Span::new(start, end).expect("extension spans are ordered by construction"),
    });
}
