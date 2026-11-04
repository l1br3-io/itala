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
