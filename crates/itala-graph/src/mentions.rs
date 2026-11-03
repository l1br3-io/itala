//! A mention is prose, not structure: keys match case-insensitively at
//! word boundaries, only outside code and link spans.
//!
//! This module holds the pure mention machinery: the per-note key
//! derivation ([`note_key`]: frontmatter `title`, else the filename slug),
//! the [`KeyCensus`] fingerprinting the vault's key set (the freshness
//! stamp projections carry), and [`scan`], which finds prose occurrences
//! of census keys. Persistence lives in [`crate::projection`]; the lazy
//! recompute discipline in [`crate::Graph`].
//!
//! Case-insensitivity is a deliberate divergence from case-sensitive
//! *resolution* (SPEC kickoff): prose is natural language ("Mornings" at
//! sentence start must match title "mornings"), while structured targets
//! demand determinism.

use std::collections::HashMap;

use itala_kernel::NoteId;
use itala_kernel::vfs_types::VfsPath;
use itala_note::Frontmatter;
use itala_note::model::Span;
use itala_note::naming::slug_from_path;
use itala_note::parse::{SyntaxKind, SyntaxModel};
use itala_note::split::split_frontmatter;
use smol_str::SmolStr;

use crate::projection::{CharSpan, MentionHit};

/// Keys shorter than this many chars are never mentionable (noise floor).
pub const MIN_KEY_CHARS: usize = 3;

/// One unlinked mention of a note's key inside another note's prose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mention {
    /// The note whose prose contains the key.
    pub source: NoteId,
    /// Char span in the source note's text, end-exclusive.
    pub span: Span,
}

/// The vault's mention-key census: every note's resolved key.
///
/// It carries the distinct key set the scanner consumes and a
/// fingerprint of the whole `(id, key)` world — the freshness stamp a
/// projection's mentions were scanned against, and the laziness key
/// ([`crate::Graph::mentions`] re-scans only when stamps go stale).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyCensus {
    keys: HashMap<NoteId, SmolStr>,
    distinct: Vec<SmolStr>,
    fingerprint: u64,
}

impl KeyCensus {
    /// Builds the census from resolved `(note, key)` pairs, dropping keys
    /// under [`MIN_KEY_CHARS`]. Duplicate key strings across notes are
    /// kept in the map (both notes stay mentionable) but scanned once.
    ///
    /// Pure: no I/O, no clock — the fingerprint is a stable hash over the
    /// id-sorted `(id, key)` pairs, so equal worlds fingerprint equally
    /// across processes.
    ///
    /// # Panics
    /// Never in practice: the digest slice is provably in bounds (blake3
    /// digests are always 32 bytes).
    #[must_use]
    pub fn build(entries: impl IntoIterator<Item = (NoteId, SmolStr)>) -> Self {
        let mut keys: HashMap<NoteId, SmolStr> = HashMap::new();
        for (id, key) in entries {
            if key.chars().count() >= MIN_KEY_CHARS {
                keys.insert(id, key);
            }
        }
        let mut ids: Vec<&NoteId> = keys.keys().collect();
        ids.sort_unstable();
        let mut hasher = blake3::Hasher::new();
        for id in ids {
            hasher.update(id.to_string().as_bytes());
            hasher.update(&[0]);
            hasher.update(keys[id].as_bytes());
            hasher.update(&[0]);
        }
        let digest: [u8; 8] = hasher.finalize().as_bytes()[..8]
            .try_into()
            .expect("blake3 digests are 32 bytes");
        let mut distinct: Vec<SmolStr> = keys.values().cloned().collect();
        distinct.sort();
        distinct.dedup();
        Self {
            keys,
            distinct,
            fingerprint: u64::from_be_bytes(digest),
        }
    }

    /// The distinct mentionable keys, sorted — the scanner's input.
    #[must_use]
    pub fn keys(&self) -> &[SmolStr] {
        &self.distinct
    }

    /// A note's mentionable key, if it has one.
    #[must_use]
    pub fn key_of(&self, note: NoteId) -> Option<&SmolStr> {
        self.keys.get(&note)
    }

    /// Fingerprint of the whole census — the freshness stamp.
    #[must_use]
    pub const fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    /// Whether no note carries a mentionable key.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

/// Resolves one note's mention key from its text and path: the frontmatter
/// `title` when present and non-empty, else the filename slug. `None`
/// when neither resolves (the note is not mentionable).
///
/// Broken frontmatter falls back to the slug — malformed YAML must not
/// make a note unmentionable. The title is carried verbatim, matching the
/// crate-wide field policy.
#[must_use]
pub fn note_key(text: &str, path: &VfsPath) -> Option<SmolStr> {
    if let Some(yaml) = split_frontmatter(text).frontmatter
        && let Ok(frontmatter) = Frontmatter::parse(yaml)
        && let Some(title) = frontmatter.get("title").and_then(|value| value.as_str())
        && !title.trim().is_empty()
    {
        return Some(SmolStr::from(title));
    }
    slug_from_path(path)
}

/// Scans one note's prose for occurrences of `keys`.
///
/// Occurrences are case-insensitive and word-boundary delimited (a
/// "word char" is alphanumeric or `_`, in the original text's chars), and
/// count only in prose: outside the frontmatter block, code spans and
/// blocks, and whole link/embed node spans — `[[key]]`, `[[other|key]]`
/// display text, `![[key]]`, tags, and md-links alike, since a key inside
/// link syntax is linked, not mentioned. Headings are prose in v1. Hits
/// whose key equals `own_key` are dropped: a note never mentions itself.
///
/// Output is sorted by span start, then end, then key — a function of
/// `(text, model, key set)` alone, never key iteration order.
#[must_use]
pub fn scan(text: &str, model: &SyntaxModel, keys: &[SmolStr], own_key: &str) -> Vec<MentionHit> {
    // Prose = whole text minus frontmatter minus structure spans, all in
    // char offsets (the crate-wide coordinate system).
    let mut excluded: Vec<(usize, usize)> = Vec::new();
    let frontmatter_chars = text[..split_frontmatter(text).body_range.start]
        .chars()
        .count();
    if frontmatter_chars > 0 {
        excluded.push((0, frontmatter_chars));
    }
    for node in model.nodes() {
        if matches!(
            node.kind,
            SyntaxKind::CodeSpan
                | SyntaxKind::CodeBlock { .. }
                | SyntaxKind::WikiLink { .. }
                | SyntaxKind::Embed { .. }
                | SyntaxKind::Tag
                | SyntaxKind::Link
                | SyntaxKind::Image
        ) {
            excluded.push((node.span.start, node.span.end));
        }
    }
    excluded.sort_unstable();

    // Lowercased haystack with a mapping back to original char indices:
    // one char can lowercase to several (e.g. `İ`), so hay positions and
    // original positions diverge. Spans are always reported in original
    // char coordinates and never split inside a char.
    let original: Vec<char> = text.chars().collect();
    let mut hay: Vec<char> = Vec::with_capacity(original.len());
    let mut origin: Vec<usize> = Vec::with_capacity(original.len());
    let mut expansion_start: Vec<bool> = Vec::with_capacity(original.len());
    for (index, ch) in original.iter().enumerate() {
        let mut first = true;
        for lowered in ch.to_lowercase() {
            hay.push(lowered);
            origin.push(index);
            expansion_start.push(first);
            first = false;
        }
    }

    let mut hits = Vec::new();
    for key in keys {
        if key.as_str() == own_key || key.chars().count() < MIN_KEY_CHARS {
            continue;
        }
        let needle: Vec<char> = key.chars().flat_map(char::to_lowercase).collect();
        let mut from = 0;
        while from + needle.len() <= hay.len() {
            let Some(offset) = hay[from..]
                .windows(needle.len())
                .position(|window| window == needle.as_slice())
            else {
                break;
            };
            let at = from + offset;
            from = at + 1;
            // A match must begin at an original char boundary; matches
            // starting inside a lowercasing expansion are artifacts.
            if !expansion_start[at] {
                continue;
            }
            let start = origin[at];
            let end = origin[at + needle.len() - 1] + 1;
            let boundary_before = start == 0 || !is_word(original[start - 1]);
            let boundary_after = end == original.len() || !is_word(original[end]);
            if !boundary_before || !boundary_after {
                continue;
            }
            if excluded.iter().any(|(lo, hi)| start < *hi && *lo < end) {
                continue;
            }
            hits.push(MentionHit {
                key: key.clone(),
                span: CharSpan { start, end },
            });
        }
    }
    hits.sort_by(|a, b| {
        a.span
            .start
            .cmp(&b.span.start)
            .then(a.span.end.cmp(&b.span.end))
            .then(a.key.cmp(&b.key))
    });
    hits
}

/// Whether a char is a word char for boundary purposes.
fn is_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

#[cfg(test)]
mod tests {
    use super::*;
    use itala_note::links::LinkIndex;

    fn model_of(text: &str) -> SyntaxModel {
        SyntaxModel::parse(text)
            .expect("parse only fails on engine timeouts, which Itala never sets")
    }

    #[test]
    fn underscores_glue_word_boundaries() {
        let text = "foo_mornings bar";
        let keys = [SmolStr::from("mornings")];
        assert!(scan(text, &model_of(text), &keys, "").is_empty());
    }

    #[test]
    fn scan_skips_own_key_and_short_keys() {
        let text = "mornings here";
        let keys = [SmolStr::from("mornings"), SmolStr::from("ab")];
        // Own key dropped; the short key never enters a real census, and
        // scan defends against it anyway.
        assert!(scan(text, &model_of(text), &keys, "mornings").is_empty());
        assert_eq!(scan(text, &model_of(text), &keys, "evenings").len(), 1);
    }

    #[test]
    fn extraction_and_scan_share_one_model() {
        // The pipeline contract lib.rs relies on: one parse feeds both the
        // link index and the mention scan.
        let text = "See [[beta]] and mornings.\n";
        let model = model_of(text);
        let index = LinkIndex::extract(&model, text);
        assert_eq!(index.entries().len(), 1);
        let keys = [SmolStr::from("mornings")];
        assert_eq!(scan(text, &model, &keys, "").len(), 1);
    }
}
