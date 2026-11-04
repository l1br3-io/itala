//! Bounded context for search (M4): full-text search over notes.
//!
//! The extraction half lives in [`text`]: one note's Markdown becomes a
//! [`SearchDoc`] — the field/token/position model the inverted index (the
//! engine, a later module) is built from and the store persists as an
//! opaque payload. Every extraction policy (what counts as title, whether
//! code is searchable, how tags normalize) lives there and nowhere else.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod engine;
pub mod fuzzy;
pub mod query;
pub mod rank;
pub mod text;

pub use engine::{QuickOpenHit, SearchEngine, SearchHit};
pub use query::{Clause, Field, FieldSet, Query, SearchError};
pub use text::{SearchDoc, Token};
