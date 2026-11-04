//! Markdown → searchable document: the field/token/position model the
//! search engine indexes. Pure; every extraction policy lives here.

use itala_kernel::NoteId;
use itala_note::Span;
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;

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
