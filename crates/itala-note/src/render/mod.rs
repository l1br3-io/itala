//! Semantic render tree (M2) — the renderer-agnostic IR (ADR-0008 pt 5).
//!
//! Nodes carry meaning + source spans, never style; concrete renderers
//! (terminal now; iced/GPUI at MVP-β; DOM post-MVP) derive presentation.
//! The tree is built from the typed
//! [`SyntaxModel`](crate::parse::SyntaxModel) plus the source it was parsed
//! from, so every span back-references the buffer in char offsets.
//!
//! Platform discipline: nothing in this module knows about color, layout,
//! HTML, or terminals. Overlays (decorations) live beside the IR, never
//! inside it.

mod decoration;
mod tree;

pub use decoration::{Decoration, DecorationKind, DecorationSet};
pub use tree::{RenderKind, RenderNode, RenderTree};
