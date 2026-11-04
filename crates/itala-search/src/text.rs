//! Markdown → searchable document: the field/token/position model the
//! search engine indexes. Pure; every extraction policy lives here.
//!
//! Field policies (SPEC-search-text, the contract with the engine):
//!
//! - **title** — frontmatter `title`, else the first H1's text, else the
//!   filename's human-readable stem (the slug of `<slug>-<ulid>.md`).
//! - **body** — paragraph, heading, list-item, and block-quote prose.
//!   Code blocks and code spans are excluded (prose search; code search is
//!   out of M4 scope), wiki-link display text (or target) and md-link
//!   anchor text are included, URLs, embed targets, and image alt text are
//!   not. Table cells are excluded: they never produce prose nodes.
//! - **tags** — frontmatter `tags` plus inline `#tag`s, normalized
//!   (Unicode lowercase, `#` and path separators stripped), de-duplicated
//!   in first-seen order.
//! - **file** — the vault-relative path with the extension stripped.
//!
//! Body token positions are dense over the whole field (phrases match
//! within a field, not within a block); spans are whole-document char
//! offsets, directly usable for snippet highlighting.

use itala_kernel::NoteId;
use itala_kernel::vfs_types::VfsPath;
use itala_note::naming::{note_id_from_path, slug_from_path};
use itala_note::parse::{ParseError, SyntaxKind, SyntaxModel};
use itala_note::split::split_frontmatter;
use itala_note::{Frontmatter, FrontmatterError, Span};
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;
use thiserror::Error as ThisError;

/// One indexed token: its text, field-local ordinal, and source span.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Token {
    /// Lowercased token text (maximal Unicode alphanumeric run).
    pub text: SmolStr,
    /// Field-local ordinal (phrase matching is intra-field).
    pub position: u32,
    /// Char span in the source markdown (snippet highlighting).
    pub span: Span,
}

/// The per-note search document — what the search engine indexes and the
/// search store persists (serialized as the opaque payload).
///
/// The field set is the contract with the engine: `title`/`tags`/`file`
/// are carried verbatim (the engine tokenizes them at query time; `file:`
/// is a substring filter, quick-open matches `file` + `title`), while
/// `body` is pre-tokenized with positions and source spans.
///
/// Tokens carry the searchable view only — no raw note text is stored
/// (payload-size policy).
///
/// ```
/// use itala_kernel::NoteId;
/// use itala_note::Span;
/// use itala_search::{SearchDoc, Token};
/// use smol_str::SmolStr;
///
/// let doc = SearchDoc {
///     note_id: NoteId::new(),
///     title: Some(SmolStr::new("Hello")),
///     body: vec![Token {
///         text: SmolStr::new("hello"),
///         position: 0,
///         span: Span::new(0, 5).unwrap(),
///     }],
///     tags: vec![SmolStr::new("inbox")],
///     file: SmolStr::new("notes/hello"),
/// };
///
/// // The store persists docs as opaque payloads; round-trip is the contract.
/// let json = serde_json::to_string(&doc).unwrap();
/// let back: SearchDoc = serde_json::from_str(&json).unwrap();
/// assert_eq!(doc, back);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchDoc {
    /// The note this document was extracted from.
    pub note_id: NoteId,
    /// Display title: frontmatter `title`, else first H1 text, else the
    /// filename's human-readable stem. `None` only when no source yields
    /// any text.
    pub title: Option<SmolStr>,
    /// Body tokens in document order: prose minus code, with positions
    /// dense from 0.
    pub body: Vec<Token>,
    /// Normalized tags (Unicode lowercase, `#`/path separators stripped):
    /// frontmatter `tags` plus inline `#tag`s, de-duplicated in order.
    pub tags: Vec<SmolStr>,
    /// Vault-relative path with the extension stripped (e.g.
    /// `notes/hello-world-01JT…`); the `file:` filter and quick-open
    /// match against this, not against tokens.
    pub file: SmolStr,
}

// Compile-time auto-trait assertion (house pattern, cf. kernel's
// StoredSearchDoc): docs cross await points in the search context.
const _: () = {
    const fn check<T: Send + Sync + Unpin>() {}
    const E: fn() = check::<SearchDoc>;
    const _: [(); 0] = [(); {
        let _ = E;
        0
    }];
};

/// Splits `text` into maximal Unicode alphanumeric runs, lowercased, with
/// char spans relative to `text` and positions dense from 0.
///
/// Hyphens, underscores, and punctuation are separators (the slug
/// `some-note` yields the tokens `some` and `note`); `str::to_lowercase`
/// folds case; no stemming (M4 kickoff decision). CJK text has no spaces,
/// so a whole sentence becomes one run — the documented M4 stance (see
/// SPEC-search-text, open questions).
///
/// ```
/// use itala_search::text::tokenize;
/// use itala_note::Span;
///
/// let tokens = tokenize("Hello, World!");
/// assert_eq!(tokens[0].text, "hello");
/// assert_eq!(tokens[0].span, Span::new(0, 5).unwrap());
/// assert_eq!(tokens[1].text, "world");
/// assert_eq!(tokens[1].position, 1);
/// ```
#[must_use]
pub fn tokenize(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    scan_range(text, 0..text.len(), 0, 0, &mut out);
    out
}

/// Scans the byte range `range` of `text`, appending tokens whose spans
/// are shifted by `base` (the char offset of `range.start` in the whole
/// document) and whose positions continue from `next`.
///
/// Returns the position the next token would take. Field assembly
/// (extraction) calls this per prose range with a running position so
/// ordinals stay dense across the whole field; [`tokenize`] is the
/// whole-slice specialization.
fn scan_range(
    text: &str,
    range: std::ops::Range<usize>,
    base: usize,
    next: u32,
    out: &mut Vec<Token>,
) -> u32 {
    let mut position = next;
    let mut run_start: Option<(usize, usize)> = None; // (byte, char index)
    let mut char_idx = 0usize;
    let base_byte = range.start;
    let end_byte = range.end;
    for (byte, ch) in text[range].char_indices() {
        if ch.is_alphanumeric() {
            if run_start.is_none() {
                run_start = Some((byte, char_idx));
            }
        } else if let Some((start_byte, start_char)) = run_start.take() {
            push_token(
                &text[base_byte + start_byte..base_byte + byte],
                base + start_char,
                base + char_idx,
                position,
                out,
            );
            position += 1;
        }
        char_idx += 1;
    }
    if let Some((start_byte, start_char)) = run_start {
        push_token(
            &text[base_byte + start_byte..end_byte],
            base + start_char,
            base + char_idx,
            position,
            out,
        );
        position += 1;
    }
    position
}

/// Appends one token: lowercased run text plus its span and position.
///
/// `span` is derived, not trusted: spans are built from offsets the scan
/// just measured, so the `expect` is unreachable by construction.
fn push_token(run: &str, start: usize, end: usize, position: u32, out: &mut Vec<Token>) {
    out.push(Token {
        text: SmolStr::from(run.to_lowercase()),
        position,
        span: Span::new(start, end).expect("scan produces ordered in-bounds spans"),
    });
}

/// Error raised while extracting a search document.
#[derive(Debug, ThisError)]
#[non_exhaustive]
pub enum ExtractError {
    /// The note path does not follow the `<slug>-<ulid>.md` convention.
    #[error("note path has no valid id: {0}")]
    Path(#[from] itala_kernel::Error),
    /// Frontmatter is present but is not a valid YAML mapping.
    #[error("frontmatter parse failure: {0}")]
    Frontmatter(#[from] FrontmatterError),
    /// The markdown engine declined to produce a tree (unreachable
    /// without timeout/cancellation settings).
    #[error("markdown parse failure: {0}")]
    Parse(#[from] ParseError),
}

/// Extracts one note's Markdown into a [`SearchDoc`].
///
/// Pure: `(path, text)` in, document out, no I/O. The note id is derived
/// from the path (the `<ulid>` segment); structure comes from
/// [`SyntaxModel`] — `itala-note` stays the only markdown parser
/// (ADR-0006). See the [module docs](self) for the field policies.
///
/// # Errors
///
/// [`ExtractError::Path`] when the path carries no valid note id;
/// [`ExtractError::Frontmatter`] on frontmatter that is not a valid YAML
/// mapping; [`ExtractError::Parse`] if the markdown engine fails.
///
/// # Panics
///
/// None by contract: every span this function slices is derived from the
/// model parsed from `text` (or from slices of it), so the internal
/// `expect`s are unreachable for any `&str` input.
pub fn extract(path: &VfsPath, text: &str) -> Result<SearchDoc, ExtractError> {
    let note_id = note_id_from_path(path)?;
    let frontmatter = match split_frontmatter(text).frontmatter {
        Some(yaml) => Frontmatter::parse(yaml)?,
        None => Frontmatter::empty(),
    };
    let model = SyntaxModel::parse(text)?;
    let conv = CharToByte::new(text);

    // One walk classifies every node. Prose blocks are the ranges to scan;
    // holes are inline constructs fully excluded from prose; replacements
    // are the sub-ranges indexed *despite* sitting inside a hole (link
    // anchors, wiki display/target text).
    let mut prose: Vec<Span> = Vec::new();
    let mut holes: Vec<Span> = Vec::new();
    let mut replacements: Vec<Span> = Vec::new();
    let mut inline_tags: Vec<SmolStr> = Vec::new();
    let mut first_h1: Option<Span> = None;

    for node in model.nodes() {
        match &node.kind {
            SyntaxKind::Heading { level } => {
                prose.push(node.span);
                if *level == 1 && first_h1.is_none() {
                    first_h1 = Some(node.span);
                }
            }
            SyntaxKind::Paragraph => prose.push(node.span),
            // Code blocks and tables never produce prose nodes, so their
            // exclusion falls out of selecting Paragraph/Heading above.
            SyntaxKind::CodeSpan | SyntaxKind::Embed { .. } | SyntaxKind::Image => {
                holes.push(node.span);
            }
            SyntaxKind::Link => {
                holes.push(node.span);
                let slice = char_slice(text, &conv, node.span);
                if let Some((a, b)) = link_anchor_local(slice) {
                    replacements.push(
                        Span::new(node.span.start + a, node.span.start + b)
                            .expect("anchor sits inside the link span"),
                    );
                }
            }
            SyntaxKind::WikiLink { display, .. } => {
                holes.push(node.span);
                let slice = char_slice(text, &conv, node.span);
                let indexed = if display.is_some() {
                    wiki_display_local(slice)
                } else {
                    wiki_target_local(slice)
                };
                if let Some((a, b)) = indexed {
                    replacements.push(
                        Span::new(node.span.start + a, node.span.start + b)
                            .expect("indexed part sits inside the wikilink span"),
                    );
                }
            }
            SyntaxKind::Tag => {
                let slice = char_slice(text, &conv, node.span);
                if let Some(tag) = slice.strip_prefix('#').and_then(normalize_tag) {
                    inline_tags.push(tag);
                }
            }
            _ => {}
        }
    }

    prose.sort_by_key(|s| s.start);
    holes.sort_by_key(|s| s.start);

    // A setext heading's model contains a paragraph child for its text
    // line; keep the outermost block so the text is scanned exactly once.
    let mut blocks: Vec<Span> = Vec::with_capacity(prose.len());
    for block in prose {
        if blocks.last().is_some_and(|kept| kept.end >= block.end) {
            continue;
        }
        blocks.push(block);
    }

    let mut body: Vec<Token> = Vec::new();
    let mut position = 0u32;
    for block in &blocks {
        let mut ranges = subtract(*block, &holes);
        // Replacement ranges live inside holes, never inside the surviving
        // prose ranges, so adding them cannot double-index anything.
        ranges.extend(
            replacements
                .iter()
                .copied()
                .filter(|r| r.start >= block.start && r.end <= block.end),
        );
        ranges.sort_by_key(|s| s.start);
        for range in ranges {
            let bytes = conv.byte(range.start)..conv.byte(range.end);
            position = scan_range(text, bytes, range.start, position, &mut body);
        }
    }

    let mut tags: Vec<SmolStr> = Vec::new();
    frontmatter_tags(&frontmatter, &mut tags);
    for tag in inline_tags {
        push_dedup(&mut tags, tag);
    }

    Ok(SearchDoc {
        note_id,
        title: title_from(&frontmatter, text, &conv, first_h1, path),
        body,
        tags,
        file: file_field(path),
    })
}

/// Byte offset of a char index in the text (model spans are char-based;
/// slicing needs bytes). ASCII texts skip the table.
struct CharToByte {
    ascii: bool,
    char_starts: Vec<usize>,
}

impl CharToByte {
    fn new(text: &str) -> Self {
        Self {
            ascii: text.is_ascii(),
            char_starts: if text.is_ascii() {
                Vec::new()
            } else {
                // n + 1 entries: span *ends* legitimately ask for the byte
                // offset one past the last char.
                let mut starts: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
                starts.push(text.len());
                starts
            },
        }
    }

    /// # Panics
    ///
    /// Panics only on a char offset past the text — model spans and spans
    /// derived from slices of it are always in bounds.
    fn byte(&self, char_idx: usize) -> usize {
        if self.ascii {
            return char_idx;
        }
        self.char_starts[char_idx]
    }
}

/// The slice of `text` a (char-offset) span covers.
fn char_slice<'a>(text: &'a str, conv: &CharToByte, span: Span) -> &'a str {
    &text[conv.byte(span.start)..conv.byte(span.end)]
}

/// Contiguous sub-spans of `region` minus `holes` (start-sorted; overlaps
/// tolerated).
fn subtract(region: Span, holes: &[Span]) -> Vec<Span> {
    let mut cursor = region.start;
    let mut out = Vec::new();
    for hole in holes {
        if hole.end <= region.start || hole.start >= region.end {
            continue;
        }
        if hole.start > cursor {
            out.push(
                Span::new(cursor, hole.start.min(region.end))
                    .expect("cursor stays behind the hole"),
            );
        }
        cursor = cursor.max(hole.end);
    }
    if cursor < region.end {
        out.push(Span::new(cursor, region.end).expect("cursor stays inside the region"));
    }
    out
}

/// Local char range of a link's anchor text within its node-span slice.
///
/// `None` for autolinks (the anchor *is* the URL — not indexed) and for
/// empty anchors. The first `]` closes the anchor: the reference and
/// shortcut forms (`[a][ref]`, `[a]`) share it, and nested brackets in
/// anchors are not a thing notes produce.
fn link_anchor_local(slice: &str) -> Option<(usize, usize)> {
    if !slice.starts_with('[') {
        return None;
    }
    let close = slice.find(']')?;
    let close_char = slice[..close].chars().count();
    (close_char > 1).then_some((1, close_char))
}

/// Local char range of a wikilink's display text (after the first `|`).
fn wiki_display_local(slice: &str) -> Option<(usize, usize)> {
    let inner_end = slice.chars().count().checked_sub(2)?;
    let pipe = slice.find('|')?;
    let display_start = slice[..pipe].chars().count() + 1;
    (display_start < inner_end).then_some((display_start, inner_end))
}

/// Local char range of a wikilink's target (between `[[` and the first
/// `#`). `None` when the target is empty (e.g. `[[#anchor]]`) — nothing
/// to index.
fn wiki_target_local(slice: &str) -> Option<(usize, usize)> {
    let inner_end = slice.chars().count().checked_sub(2)?;
    for (byte, ch) in slice.char_indices() {
        if ch == '#' {
            let hash_char = slice[..byte].chars().count();
            return (hash_char > 2).then_some((2, hash_char));
        }
    }
    (inner_end > 2).then_some((2, inner_end))
}

/// Title: frontmatter `title` (string, non-blank), else the first H1's
/// text with markers stripped, else the filename's human-readable stem.
fn title_from(
    frontmatter: &Frontmatter,
    text: &str,
    conv: &CharToByte,
    first_h1: Option<Span>,
    path: &VfsPath,
) -> Option<SmolStr> {
    if let Some(title) = frontmatter
        .get("title")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        return Some(SmolStr::from(title));
    }
    if let Some(heading) = first_h1
        .map(|span| char_slice(text, conv, span))
        .map(heading_text)
        .filter(|t| !t.is_empty())
    {
        return Some(heading);
    }
    // The slug of the naming convention when present (and non-empty);
    // otherwise the raw file stem.
    slug_from_path(path)
        .filter(|slug| !slug.is_empty())
        .or_else(|| {
            path.as_utf8_path()
                .file_stem()
                .map(|s| SmolStr::from(s.to_string()))
        })
}

/// Heading text with ATX markers / setext underline stripped.
fn heading_text(raw: &str) -> SmolStr {
    let first_line = raw.lines().next().unwrap_or_default();
    let stripped = first_line.trim().trim_matches('#').trim();
    SmolStr::from(stripped)
}

/// Frontmatter `tags`: a list of strings, or a single string, normalized
/// and de-duplicated into `out`.
fn frontmatter_tags(frontmatter: &Frontmatter, out: &mut Vec<SmolStr>) {
    let Some(value) = frontmatter.get("tags") else {
        return;
    };
    if let Some(items) = value.as_array() {
        for item in items {
            if let Some(tag) = item.as_str().and_then(normalize_tag) {
                push_dedup(out, tag);
            }
        }
    } else if let Some(tag) = value.as_str().and_then(normalize_tag) {
        push_dedup(out, tag);
    }
}

/// Normalizes one tag: drop `#` and path separators (`/`, `\`), Unicode
/// lowercase. `None` when nothing survives.
///
/// Crate-visible: the query parser normalizes `tag:` needles with the
/// same rules, so exact match really is exact.
pub(crate) fn normalize_tag(raw: &str) -> Option<SmolStr> {
    let normalized: String = raw
        .chars()
        .filter(|&c| c != '#' && c != '/' && c != '\\')
        .collect::<String>()
        .to_lowercase();
    if normalized.is_empty() {
        None
    } else {
        Some(SmolStr::from(normalized))
    }
}

/// Appends `tag` unless an equal tag is already present (first-seen
/// order).
fn push_dedup(tags: &mut Vec<SmolStr>, tag: SmolStr) {
    if !tags.contains(&tag) {
        tags.push(tag);
    }
}

/// The `file` field: vault-relative path with the final extension
/// stripped (`notes/hello-01J…`).
fn file_field(path: &VfsPath) -> SmolStr {
    let p = path.as_utf8_path();
    let stem = p.file_stem().unwrap_or_default();
    match p.parent() {
        Some(parent) if !parent.as_str().is_empty() => {
            SmolStr::from(format!("{}/{}", parent.as_str(), stem))
        }
        _ => SmolStr::from(stem),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use itala_note::Span;

    fn token_texts(text: &str) -> Vec<String> {
        tokenize(text).iter().map(|t| t.text.to_string()).collect()
    }

    #[test]
    fn ascii_prose_positions_and_spans() {
        let tokens = tokenize("Hello, World!");
        assert_eq!(token_texts("Hello, World!"), ["hello", "world"]);
        assert_eq!(tokens[0].span, Span::new(0, 5).unwrap());
        assert_eq!(tokens[0].position, 0);
        assert_eq!(tokens[1].span, Span::new(7, 12).unwrap());
        assert_eq!(tokens[1].position, 1);
    }

    #[test]
    fn accented_text_folds_case() {
        assert_eq!(token_texts("Café RÉSUMÉ"), ["café", "résumé"]);
        // The accented run's span counts chars, not bytes.
        let tokens = tokenize("Café");
        assert_eq!(tokens[0].span, Span::new(0, 4).unwrap());
    }

    #[test]
    fn cjk_whole_run_is_one_token() {
        // Documented M4 stance: no CJK segmentation; a maximal alnum run
        // (ASCII + CJK alike) is a single token.
        assert_eq!(token_texts("日本語テキスト"), ["日本語テキスト"]);
        assert_eq!(token_texts("abc日本"), ["abc日本"]);
    }

    #[test]
    fn digits_are_tokens() {
        assert_eq!(token_texts("note 42 v1.2"), ["note", "42", "v1", "2"]);
    }

    #[test]
    fn punctuation_only_yields_no_tokens() {
        assert!(tokenize("!!! ??? … —").is_empty());
        assert!(tokenize("").is_empty());
    }

    #[test]
    fn hyphenated_slug_splits() {
        assert_eq!(token_texts("some-note"), ["some", "note"]);
    }

    #[test]
    fn snake_case_splits() {
        // Open question recorded in SPEC-search-text; behavior pinned.
        assert_eq!(token_texts("snake_case"), ["snake", "case"]);
    }
}
