//! The persisted per-note projection payload — the graph context's own
//! schema, opaque to every store (ADR-0004 §6).
//!
//! v1 carries the note's **raw** extracted link entries plus the file
//! metadata (`len`, `modified`) captured at index time — the pair the
//! reconcile fast path compares before deciding to re-read. Resolved
//! edges are never persisted; they are derived in memory from
//! `(all raw entries, census)` and recomputed per census generation.
//!
//! Evolution is additive-only: a future v2 may append fields, and decode
//! keeps accepting every version it knows; a payload stamped with a newer
//! version than this build understands is treated as corrupt (the store
//! re-derives it later — canonical Markdown always wins).

use bytes::Bytes;
use itala_kernel::{Error, Result};
use itala_note::links::{LinkIndex, LinkTarget};
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;
use time::OffsetDateTime;

/// The payload schema version this build writes (and the maximum it reads).
pub const PROJECTION_VERSION: u32 = 1;

/// The persisted mirror of one extracted [`LinkTarget`].
///
/// A separate DTO from `itala_note::links::LinkTarget` on purpose: the
/// serialization here is a committed storage format, so it evolves on the
/// graph's additive-only schedule, not with the in-memory extraction type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectionTarget {
    /// `[[Note]]` and friends: note part plus optional verbatim anchor.
    Wiki {
        /// Note name before the first `#`/`|`, verbatim.
        note: SmolStr,
        /// Verbatim anchor, block anchors keeping their `^`.
        anchor: Option<SmolStr>,
    },
    /// `![[Note]]`: same field semantics as [`ProjectionTarget::Wiki`].
    Embed {
        /// Note name before the first `#`/`|`, verbatim.
        note: SmolStr,
        /// Verbatim anchor, block anchors keeping their `^`.
        anchor: Option<SmolStr>,
    },
    /// A plain md-link destination, verbatim.
    Url(SmolStr),
    /// `#tag`, leading delimiter stripped.
    Tag(SmolStr),
}

impl From<&ProjectionTarget> for LinkTarget {
    fn from(target: &ProjectionTarget) -> Self {
        match target {
            ProjectionTarget::Wiki { note, anchor } => Self::Wiki {
                note: note.clone(),
                anchor: anchor.clone(),
            },
            ProjectionTarget::Embed { note, anchor } => Self::Embed {
                note: note.clone(),
                anchor: anchor.clone(),
            },
            ProjectionTarget::Url(dest) => Self::Url(dest.clone()),
            ProjectionTarget::Tag(name) => Self::Tag(name.clone()),
        }
    }
}

/// A char span, end-exclusive, in whole-document coordinates — the DTO
/// for `itala_note::model::Span`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharSpan {
    /// First char offset covered (inclusive).
    pub start: usize,
    /// One past the last char offset covered (exclusive).
    pub end: usize,
}

/// One persisted entry: a target plus its source span.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectionEntry {
    /// The extracted target.
    pub target: ProjectionTarget,
    /// Char span slicing back to the exact source text.
    pub span: CharSpan,
}

/// The v1 projection payload for one note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteProjection {
    /// Schema version; [`PROJECTION_VERSION`] when written by this build.
    pub version: u32,
    /// File length in bytes at index time (fast-path key).
    pub len: u64,
    /// File mtime at index time, when the VFS reports one (fast-path key).
    pub modified: Option<OffsetDateTime>,
    /// The raw extracted entries, span-ordered.
    entries: Vec<ProjectionEntry>,
}

impl NoteProjection {
    /// Projects a freshly extracted [`LinkIndex`] plus the file metadata
    /// captured by the walk.
    ///
    /// # Errors
    /// [`Error::Config`] if extraction produced a target this schema
    /// version cannot persist — loud rather than silently under-indexing.
    pub fn from_link_index(
        index: &LinkIndex,
        len: u64,
        modified: Option<OffsetDateTime>,
    ) -> Result<Self> {
        let mut entries = Vec::with_capacity(index.entries().len());
        for entry in index.entries() {
            let target = match &entry.target {
                LinkTarget::Wiki { note, anchor } => ProjectionTarget::Wiki {
                    note: note.clone(),
                    anchor: anchor.clone(),
                },
                LinkTarget::Embed { note, anchor } => ProjectionTarget::Embed {
                    note: note.clone(),
                    anchor: anchor.clone(),
                },
                LinkTarget::Url(dest) => ProjectionTarget::Url(dest.clone()),
                LinkTarget::Tag(name) => ProjectionTarget::Tag(name.clone()),
                // A future extraction variant must extend this schema
                // first; persisting a mangled stand-in would corrupt the
                // raw-projection truth.
                _ => {
                    return Err(Error::config(
                        "extraction produced a target this projection version cannot persist",
                    ));
                }
            };
            entries.push(ProjectionEntry {
                target,
                span: CharSpan {
                    start: entry.span.start,
                    end: entry.span.end,
                },
            });
        }
        Ok(Self {
            version: PROJECTION_VERSION,
            len,
            modified,
            entries,
        })
    }

    /// The raw entries, span-ordered.
    #[must_use]
    pub fn entries(&self) -> &[ProjectionEntry] {
        &self.entries
    }

    /// Serializes the projection into the opaque store payload.
    ///
    /// # Errors
    /// [`Error::Config`] if serialization fails (it cannot for this
    /// schema — all fields serialize unconditionally).
    pub fn encode(&self) -> Result<Bytes> {
        serde_json::to_vec(self)
            .map(Bytes::from)
            .map_err(|e| Error::config(format!("encode note projection: {e}")))
    }

    /// Decodes a stored payload back into a projection.
    ///
    /// # Errors
    /// [`Error::Config`] on corrupt JSON, a version this build does not
    /// know (newer included), or an entry span that is inverted
    /// (`start > end`). Callers treat failure as "not fresh" and
    /// re-derive — the store is a cache.
    pub fn decode(payload: &[u8]) -> Result<Self> {
        let projection: Self = serde_json::from_slice(payload)
            .map_err(|e| Error::config(format!("decode note projection: {e}")))?;
        if projection.version == 0 || projection.version > PROJECTION_VERSION {
            return Err(Error::config(format!(
                "decode note projection: unknown version {}",
                projection.version
            )));
        }
        if projection.entries.iter().any(|e| e.span.start > e.span.end) {
            return Err(Error::config("decode note projection: inverted entry span"));
        }
        Ok(projection)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use itala_note::links::LinkIndex;
    use itala_note::parse::SyntaxModel;

    fn index_of(text: &str) -> LinkIndex {
        let model = SyntaxModel::parse(text)
            .expect("parse only fails on engine timeouts, which Itala never sets");
        LinkIndex::extract(&model, text)
    }

    #[test]
    fn projection_round_trips_every_target_kind() {
        let text = "See [[beta]], ![[gamma#^blk|#x]], <https://ex.com>, and #tag.\n";
        let index = index_of(text);
        let projection =
            NoteProjection::from_link_index(&index, 64, Some(OffsetDateTime::UNIX_EPOCH))
                .expect("project");

        let decoded = NoteProjection::decode(&projection.encode().expect("encode"))
            .expect("decode round trip");
        assert_eq!(decoded, projection);
        assert_eq!(decoded.version, PROJECTION_VERSION);
        assert_eq!(decoded.entries().len(), 4);
        // Spans survive losslessly and slice back to the source syntax.
        assert_eq!(
            &text[decoded.entries()[0].span.start..decoded.entries()[0].span.end],
            "[[beta]]"
        );
    }

    #[test]
    fn decode_rejects_garbage_and_future_versions() {
        assert!(NoteProjection::decode(b"{ not json").is_err());
        let projection =
            NoteProjection::from_link_index(&LinkIndex::default(), 0, None).expect("project");
        let mut raw = projection.encode().expect("encode").to_vec();
        // {"version":1,...} — patch the leading 1 into 2 (still-valid JSON).
        let one = raw
            .iter()
            .position(|b| *b == b'1')
            .expect("version digit present");
        raw[one] = b'2';
        assert!(NoteProjection::decode(&raw).is_err());
    }
}
