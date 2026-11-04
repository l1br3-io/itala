//! JSON-on-Vfs adapter for derived-state storage ports.
//!
//! Implements every kernel port (history, graph, search) by projecting
//! entries as flat files under `.itala/<domain>/`. See ADR-0004 §3 for the
//! rationale — this is the default backend, generalizing what
//! `itala_kernel::persistence` already does for kernel-internal state.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod graph;
pub mod history;
pub mod search;

pub use graph::FilesGraphStore;
pub use history::FilesHistoryStore;
pub use search::FilesSearchStore;
