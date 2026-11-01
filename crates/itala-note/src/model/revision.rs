//! Document revisions (M2 doc-model).

use serde::{Deserialize, Serialize};

/// A document revision: a monotonic counter plus the content checksum
/// observed at that revision.
///
/// The counter is the ordering identity of a document's history; the
/// checksum rides along and is compared at persistence boundaries
/// (ADR-0006 keeps on-disk Markdown canonical — a mismatch means the
/// working copy diverged, not that this is a different document).
///
/// # Example
///
/// ```
/// use itala_note::model::Revision;
///
/// let rev = Revision { num: 7, checksum: [0; 32] };
/// assert_eq!(rev.num, 7);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Revision {
    /// Monotonic revision counter; the revision's ordering identity.
    pub num: u64,
    /// BLAKE3 checksum (32 bytes) of the document content at this revision.
    pub checksum: [u8; 32],
}
