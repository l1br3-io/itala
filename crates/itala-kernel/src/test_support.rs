//! Test-support helpers — only available with the `test-support` feature.
//!
//! The headline exports are [`MemoryVfs`] and [`MemoryHistoryStore`]:
//! reference implementations of the kernel's ports used throughout the
//! kernel's and downstream crates' unit tests. The shared port-conformance
//! suites live in [`conformance`] (VFS), [`graph_conformance`] (graph
//! store), and [`search_conformance`] (search store).

pub mod conformance;
pub mod graph_conformance;
mod memory_graph;
mod memory_history;
mod memory_search;
mod memory_vfs;
mod memory_wasm;
pub mod search_conformance;

pub use memory_graph::MemoryGraphStore;
pub use memory_history::MemoryHistoryStore;
pub use memory_search::MemorySearchStore;
pub use memory_vfs::MemoryVfs;
pub use memory_wasm::{MockGuestInstance, MockWasmRuntime};
