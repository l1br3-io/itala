//! Bounded context for the note data model.
//!
//! Holds the plain-Markdown-with-frontmatter representation used by M1 and,
//! from M2, the document engine beneath it: revisions, the delta algebra,
//! and undo/redo history ([`model`]). CRDT-based collaboration is deferred
//! (see ARCHITECTURE, Status); M2 delivers the delta/buffer/parse engine
//! the editor surface will consume.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod char_offsets;

pub mod buffer;
pub mod editor;
pub mod frontmatter;
pub mod links;
pub mod model;
pub mod naming;
pub mod note;
pub mod parse;
pub mod render;
pub mod resolver;
pub mod split;

pub use buffer::{BufferError, DocBuffer, Position};
pub use editor::{DecorationContributor, DocHandle, EditorError, EditorSurface};
pub use frontmatter::{Frontmatter, FrontmatterError};
pub use links::{LinkIndex, LinkTarget};
pub use model::{DocumentDelta, Edit, History, ModelError, Revision, Span};
pub use note::{Note, ParseError};
pub use render::{Decoration, DecorationKind, DecorationSet, RenderKind, RenderNode, RenderTree};
pub use resolver::NoteCensus;
