//! Bounded context for vault lifecycle, note CRUD, and link rewriting.
//!
//! Depends only on `itala-kernel` (the dependency rule, ARCHITECTURE.md §2).
//! Communicates with other contexts solely through the kernel event bus.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod notes;
pub mod vault;

// Naming helpers moved to itala-note (M3, graph-resolver): the filename
// convention is part of the note model. Re-exported so existing
// `itala_vault::…` paths keep resolving.
pub use itala_note::naming::{note_id_from_path, slugify};
pub use notes::{CreatedNote, NoteMetadata};
pub use vault::Vault;
