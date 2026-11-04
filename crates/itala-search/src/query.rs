//! The M4 query language: grammar → typed AST.
//!
//! ```text
//! query  := clause+                    ; clauses AND together
//! clause := [field ':'] term
//! field  := title | file | tag         ; bare terms search title+body+tags
//! term   := word | '"' text '"' | word'*'   ; phrase | prefix
//! ```
//!
//! Lexical rules (pinned by `tests/query.rs`):
//!
//! - A **word** is a maximal run of characters that are not whitespace,
//!   `"`, or `:`. Case is folded the way extraction folds it
//!   (`str::to_lowercase`); a word containing punctuation simply never
//!   matches an alphanumeric token.
//! - A **colon always means a field prefix** — `a:b` is `UnknownField("a")`,
//!   never a silent token split. Fields are the three lowercase keywords.
//! - A **trailing `*`** (after at least one character) is the prefix
//!   operator for bare, `title:`, and `tag:` terms. A lone `*` is the
//!   [`SearchError::BareStar`] error. `file:` has no prefix operator —
//!   it is a substring filter, so a `*` in its needle is a literal path
//!   character.
//! - A **quoted phrase** is re-tokenized with the indexer's tokenizer, so
//!   punctuation inside it is transparent exactly as it is in documents;
//!   adjacency is over token ordinals. A quoted `file:` needle keeps its
//!   text verbatim (paths may contain spaces).
//! - Every parse failure is a typed [`SearchError`] — the CLI renders it
//!   as a user error; the parser never panics.

use serde::{Deserialize, Serialize};
use smol_str::SmolStr;
use thiserror::Error as ThisError;

use crate::text::{normalize_tag, tokenize};

/// A searchable token field. `file` is deliberately absent: it is not
/// tokenized — `file:` clauses are substring filters over the path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Field {
    /// The display title (frontmatter `title` / first H1 / filename stem).
    Title,
    /// Prose body tokens.
    Body,
    /// Normalized tags.
    Tags,
}

impl Field {
    /// Every token field, in weight-table order.
    pub const ALL: [Self; 3] = [Self::Title, Self::Body, Self::Tags];
}

/// The set of fields a clause matches in. Bare clauses carry
/// [`FieldSet::any`] (title + body + tags, OR across them — the AND is
/// across clauses).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct FieldSet {
    /// Title membership.
    pub title: bool,
    /// Body membership.
    pub body: bool,
    /// Tags membership.
    pub tags: bool,
}

impl FieldSet {
    /// The bare-term set: title + body + tags.
    #[must_use]
    pub const fn any() -> Self {
        Self {
            title: true,
            body: true,
            tags: true,
        }
    }

    /// Title only (`title:` clauses).
    #[must_use]
    pub const fn title() -> Self {
        Self {
            title: true,
            body: false,
            tags: false,
        }
    }

    /// Tags only (`tag:` phrase/prefix clauses).
    #[must_use]
    pub const fn tags() -> Self {
        Self {
            title: false,
            body: false,
            tags: true,
        }
    }

    /// Whether `field` is a member.
    #[must_use]
    pub const fn contains(&self, field: Field) -> bool {
        match field {
            Field::Title => self.title,
            Field::Body => self.body,
            Field::Tags => self.tags,
        }
    }

    /// Adds `field` (records a match during execution).
    pub const fn insert(&mut self, field: Field) {
        match field {
            Field::Title => self.title = true,
            Field::Body => self.body = true,
            Field::Tags => self.tags = true,
        }
    }

    /// Whether no field is a member (matched-by-filter only, e.g. `file:`).
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        !self.title && !self.body && !self.tags
    }

    /// Member fields in [`Field::ALL`] order.
    pub fn iter(&self) -> impl Iterator<Item = Field> + '_ {
        Field::ALL.iter().copied().filter(|&f| self.contains(f))
    }
}

/// One parsed clause of the M4 query language. Clauses AND together.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Clause {
    /// A word matched against `fields` (OR across them).
    Term {
        /// Fields the term is matched in.
        fields: FieldSet,
        /// Lowercased term text.
        term: SmolStr,
    },
    /// Adjacent token ordinals within one field of `fields`.
    Phrase {
        /// Fields the phrase is matched in.
        fields: FieldSet,
        /// Lowercased phrase words.
        words: Vec<SmolStr>,
    },
    /// Term-dictionary range expansion (`word*`), OR-joined before the AND.
    Prefix {
        /// Fields the expansion is matched in.
        fields: FieldSet,
        /// Lowercased prefix (may match itself).
        prefix: SmolStr,
    },
    /// Case-insensitive substring match on the vault-relative path.
    File {
        /// Lowercased needle; `*` and spaces are literal.
        needle: SmolStr,
    },
    /// Exact match on one normalized tag string.
    Tag {
        /// Normalized tag (same rules as extraction: `#`/`/`/`\` stripped,
        /// lowercased).
        tag: SmolStr,
    },
}

/// A parsed query: clauses that AND together. Serializable for
/// stats/debugging.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Query(
    /// The AND-ed clauses in query order.
    pub Vec<Clause>,
);

impl Query {
    /// Parses `query`. See the [module docs](self) for the grammar.
    ///
    /// # Errors
    ///
    /// A typed [`SearchError`] for every malformed query; never panics.
    pub fn parse(query: &str) -> Result<Self, SearchError> {
        parse(query)
    }
}

/// Parses `query` into the AND-ed clause list. See the
/// [module docs](self) for the grammar and lexical rules.
///
/// ```
/// use itala_search::query::{Clause, FieldSet, parse};
///
/// let q = parse("title:graph \"link resolver\"").expect("parses");
/// assert_eq!(q.0.len(), 2);
/// assert_eq!(
///     q.0[0],
///     Clause::Term {
///         fields: FieldSet::title(),
///         term: "graph".into()
///     }
/// );
/// ```
///
/// # Errors
///
/// A typed [`SearchError`] for every malformed query; never panics.
pub fn parse(query: &str) -> Result<Query, SearchError> {
    let mut clauses = Vec::new();
    let mut rest = query;

    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        if let Some(tail) = rest.strip_prefix('"') {
            let (inner, after) = take_phrase_body(tail)?;
            clauses.push(Clause::Phrase {
                fields: FieldSet::any(),
                words: phrase_words(inner)?,
            });
            rest = after;
            continue;
        }

        let (word, after_word) = take_word(rest);
        // A colon glued to the word makes it a field prefix; a colon
        // anywhere else in the query reaches this same path and fails
        // with UnknownField — colons are never ordinary term characters.
        let Some(tail) = after_word.strip_prefix(':') else {
            clauses.push(term_clause(word, FieldSet::any())?);
            rest = after_word;
            continue;
        };
        let scope = match word {
            "title" => Scope::Title,
            "tag" => Scope::Tag,
            "file" => Scope::File,
            other => return Err(SearchError::UnknownField(SmolStr::from(other))),
        };
        rest = tail;

        if let Some(tail) = rest.strip_prefix('"') {
            let (inner, after) = take_phrase_body(tail)?;
            clauses.push(match scope {
                Scope::Title => Clause::Phrase {
                    fields: FieldSet::title(),
                    words: phrase_words(inner)?,
                },
                Scope::Tag => Clause::Phrase {
                    fields: FieldSet::tags(),
                    words: phrase_words(inner)?,
                },
                // Quoted file needles keep their text verbatim — paths
                // may contain spaces; case-folding still applies.
                Scope::File => Clause::File {
                    needle: SmolStr::from(inner.to_lowercase()),
                },
            });
            rest = after;
        } else {
            let (raw, after) = take_word(rest);
            if raw.is_empty() {
                return Err(SearchError::EmptyTerm);
            }
            if raw == "*" {
                return Err(SearchError::BareStar);
            }
            clauses.push(match scope {
                Scope::Title => term_clause(raw, FieldSet::title())?,
                Scope::Tag => tag_clause(raw)?,
                Scope::File => Clause::File {
                    needle: SmolStr::from(raw.to_lowercase()),
                },
            });
            rest = after;
        }
    }

    if clauses.is_empty() {
        return Err(SearchError::EmptyQuery);
    }
    Ok(Query(clauses))
}

/// A typed query-parse failure. The CLI renders these as user errors.
#[derive(Debug, Clone, PartialEq, Eq, ThisError)]
#[non_exhaustive]
pub enum SearchError {
    /// No clause in the query (empty or whitespace-only input).
    #[error("query is empty")]
    EmptyQuery,
    /// A `field:` prefix that is not one of `title`/`file`/`tag`.
    #[error("unknown field: {0}")]
    UnknownField(SmolStr),
    /// A `"` with no closing `"`.
    #[error("unterminated phrase")]
    UnterminatedPhrase,
    /// A `*` with no word before it.
    #[error("bare '*' is not a term — write a word before the star")]
    BareStar,
    /// A quoted phrase containing no words.
    #[error("phrase is empty")]
    EmptyPhrase,
    /// A field prefix with no term after the colon.
    #[error("term is empty")]
    EmptyTerm,
}

/// Which field a `field:` prefix scopes the term to.
#[derive(Debug, Clone, Copy)]
enum Scope {
    /// `title:` — token field.
    Title,
    /// `tag:` — token field for phrases/prefixes, exact match for words.
    Tag,
    /// `file:` — substring filter, never tokenized.
    File,
}

/// Splits off the leading word: a maximal run of non-whitespace, non-`"`,
/// non-`:` characters.
fn take_word(rest: &str) -> (&str, &str) {
    let end = rest
        .find(|c: char| c.is_whitespace() || c == '"' || c == ':')
        .unwrap_or(rest.len());
    rest.split_at(end)
}

/// Given the text after an opening `"`, returns the phrase body and the
/// text after the closing `"`.
fn take_phrase_body(tail: &str) -> Result<(&str, &str), SearchError> {
    tail.find('"')
        .map_or(Err(SearchError::UnterminatedPhrase), |close| {
            let (body, with_quote) = tail.split_at(close);
            Ok((body, &with_quote[1..]))
        })
}

/// Phrase words: the indexer's own tokenization of the body, lowercased,
/// so punctuation is transparent on both sides of the match.
fn phrase_words(inner: &str) -> Result<Vec<SmolStr>, SearchError> {
    let words = tokenize(inner)
        .into_iter()
        .map(|token| token.text)
        .collect::<Vec<_>>();
    if words.is_empty() {
        Err(SearchError::EmptyPhrase)
    } else {
        Ok(words)
    }
}

/// A word (bare or `title:`-scoped) as a Term or Prefix clause.
fn term_clause(raw: &str, fields: FieldSet) -> Result<Clause, SearchError> {
    if raw == "*" {
        return Err(SearchError::BareStar);
    }
    if let Some(stem) = raw.strip_suffix('*')
        && !stem.is_empty()
    {
        return Ok(Clause::Prefix {
            fields,
            prefix: SmolStr::from(stem.to_lowercase()),
        });
    }
    Ok(Clause::Term {
        fields,
        term: SmolStr::from(raw.to_lowercase()),
    })
}

/// A `tag:`-scoped word: exact Tag match (normalized like stored tags) or
/// tags-field Prefix.
fn tag_clause(raw: &str) -> Result<Clause, SearchError> {
    if let Some(stem) = raw.strip_suffix('*')
        && !stem.is_empty()
    {
        return Ok(Clause::Prefix {
            fields: FieldSet::tags(),
            prefix: SmolStr::from(stem.to_lowercase()),
        });
    }
    normalize_tag(raw).map_or(Err(SearchError::EmptyTerm), |tag| Ok(Clause::Tag { tag }))
}
