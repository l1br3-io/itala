//! The persisted per-note projection payload — the graph context's own
//! schema, opaque to every store (ADR-0004 §6).
//!
//! v1 carried the note's **raw** extracted link entries plus the file
//! metadata (`len`, `modified`) captured at index time — the pair the
//! reconcile fast path compares before deciding to re-read. v2 appends
//! the mention fields additively: the note's own key (`key`), prose
//! occurrences of other notes' keys (`mentions`), and the fingerprint of
//! the key census those hits were scanned against (`mention_scan`). v1
//! payloads decode tolerantly — no key, no mentions, never scanned — and
//! the lazy mention re-scan upgrades them. Resolved edges are never
//! persisted; they are derived in memory from `(all raw entries, census)`
//! and recomputed per census generation.
//!
//! Evolution is additive-only: a future v3 may append fields, and decode
//! keeps accepting every version it knows; a payload stamped with a newer
//! version than this build understands is treated as corrupt (the store
//! re-derives it later — canonical Markdown always wins).

use bytes::Bytes;
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::{Error, Result};
use itala_note::links::{LinkIndex, LinkTarget};
use itala_note::naming::slug_from_path;
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;
use time::OffsetDateTime;

/// The payload schema version this build writes (and the maximum it reads).
pub const PROJECTION_VERSION: u32 = 2;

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

/// One unlinked-mention hit recorded at extraction time: a census key
/// occurring in this note's prose, outside code and link spans.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MentionHit {
    /// The census key that matched (its canonical spelling).
    pub key: SmolStr,
    /// Char span slicing back to the source prose, end-exclusive.
    pub span: CharSpan,
}

/// The v2 projection payload for one note.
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
    /// The note's own mention key at extraction: the frontmatter `title`
    /// when present, `None` when the key falls back to the filename slug
    /// (also the tolerant default for v1 payloads, which predate keys).
    #[serde(default)]
    pub key: Option<SmolStr>,
    /// Prose occurrences of other notes' keys, span-ordered. Empty for
    /// v1 payloads, which the lazy re-scan recomputes.
    #[serde(default)]
    pub mentions: Vec<MentionHit>,
    /// Fingerprint of the key census the mentions were scanned against —
    /// `None` for v1 payloads (never scanned). A stale fingerprint means
    /// the hits predate a key-census change and must be re-scanned.
    #[serde(default)]
    pub mention_scan: Option<u64>,
}

impl NoteProjection {
    /// Projects a freshly extracted [`LinkIndex`] plus the mention facts
    /// and file metadata captured by the walk.
    ///
    /// # Errors
    /// [`Error::Config`] if extraction produced a target this schema
    /// version cannot persist — loud rather than silently under-indexing.
    pub fn from_extraction(
        index: &LinkIndex,
        key: Option<SmolStr>,
        mentions: Vec<MentionHit>,
        mention_scan: Option<u64>,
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
            key,
            mentions,
            mention_scan,
        })
    }

    /// The raw entries, span-ordered.
    #[must_use]
    pub fn entries(&self) -> &[ProjectionEntry] {
        &self.entries
    }

    /// The note's resolved mention key: the stored title, else the slug
    /// derived from `path` (v1 payloads carry no title, so they resolve
    /// straight to the slug).
    #[must_use]
    pub fn mention_key(&self, path: &VfsPath) -> Option<SmolStr> {
        self.key.clone().or_else(|| slug_from_path(path))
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
    /// know (newer included), or an entry or mention span that is
    /// inverted (`start > end`). Callers treat failure as "not fresh" and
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
        let inverted = |span: &CharSpan| span.start > span.end;
        if projection.entries.iter().any(|e| inverted(&e.span))
            || projection.mentions.iter().any(|h| inverted(&h.span))
        {
            return Err(Error::config("decode note projection: inverted span"));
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
        let projection = NoteProjection::from_extraction(
            &index,
            Some("Beta".into()),
            vec![MentionHit {
                key: "Beta".into(),
                span: CharSpan { start: 4, end: 8 },
            }],
            Some(42),
            64,
            Some(OffsetDateTime::UNIX_EPOCH),
        )
        .expect("project");

        let decoded = NoteProjection::decode(&projection.encode().expect("encode"))
            .expect("decode round trip");
        assert_eq!(decoded, projection);
        assert_eq!(decoded.version, PROJECTION_VERSION);
        assert_eq!(decoded.entries().len(), 4);
        assert_eq!(decoded.mentions.len(), 1);
        // Spans survive losslessly and slice back to the source syntax.
        assert_eq!(
            &text[decoded.entries()[0].span.start..decoded.entries()[0].span.end],
            "[[beta]]"
        );
    }

    #[test]
    fn v1_payloads_decode_tolerantly_as_unscanned() {
        // A graph-index-era payload: no key, no mentions, no stamp.
        let v1 = serde_json::json!({
            "version": 1,
            "len": 10,
            "modified": null,
            "entries": [],
        });
        let decoded =
            NoteProjection::decode(&serde_json::to_vec(&v1).expect("v1 json")).expect("decode");
        assert_eq!(decoded.version, 1);
        assert_eq!(decoded.key, None);
        assert!(decoded.mentions.is_empty());
        assert_eq!(decoded.mention_scan, None);
    }

    #[test]
    fn decode_rejects_garbage_and_future_versions() {
        assert!(NoteProjection::decode(b"{ not json").is_err());
        let projection =
            NoteProjection::from_extraction(&LinkIndex::default(), None, vec![], None, 0, None)
                .expect("project");
        let mut raw = projection.encode().expect("encode").to_vec();
        // {"version":2,...} — patch the leading 2 into 3 (still-valid JSON).
        let one = raw
            .iter()
            .position(|b| *b == b'2')
            .expect("version digit present");
        raw[one] = b'3';
        assert!(NoteProjection::decode(&raw).is_err());
    }
}
