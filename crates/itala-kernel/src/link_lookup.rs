//! The move-rewrite port: link occurrences by what they resolve to.
//!
//! A read-side port on neutral ground
//! ([ADR-0004](../../../docs/adrs/0004-storage-ports.md) §1 reserves the
//! pattern) so the vault and the graph context never depend on each
//! other. Implemented by M3's graph index and injected into the vault by
//! the shell; without an injection the vault keeps its M1 standalone
//! scan.

use crate::id::NoteId;
use crate::vfs_types::VfsPath;

/// One link occurrence currently resolving to a queried note.
///
/// Spans are whole-document **char** offsets in the containing note's
/// text (itala-note's coordinate system), `start` inclusive and `end`
/// exclusive, slicing back to the exact source construct — `[[…]]` for
/// wikilinks, `!` included for embeds. Callers splicing bytes must map
/// char offsets to byte offsets first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkOccurrence {
    /// The id of the note containing the occurrence.
    pub note_id: NoteId,
    /// The vault-relative path of the containing note.
    pub path: VfsPath,
    /// First char offset of the occurrence, inclusive.
    pub start: usize,
    /// One past the last char offset of the occurrence, exclusive.
    pub end: usize,
}

/// Read-side lookup: the link occurrences (any resolution layer)
/// currently resolving to a given note — the resolver-aligned rewrite
/// set for moves.
///
/// Implementations are snapshots of pre-move state: the answer is
/// computed against the world as it stands when the call is made. The
/// method is synchronous and lock-scoped; implementations must never
/// hold internal locks across a caller's subsequent `.await`s.
pub trait LinkOccurrenceLookup: Send + Sync {
    /// Every link occurrence currently resolving to `note_path`, in
    /// `(path, span)` order. Empty when nothing resolves to the path.
    fn occurrences_of(&self, note_path: &VfsPath) -> Vec<LinkOccurrence>;
}
