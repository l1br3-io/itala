//! Shared fixtures for `itala-graph` integration tests.
//!
//! A local-filesystem vault in a tempdir (the M1 vault test pattern),
//! ULID-convention note writers, and counting wrappers that make the
//! reconcile fast path observable (no reads, no re-puts).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use bytes::Bytes;
use futures::stream::BoxStream;
use itala_kernel::graph::{DynGraphStore, GraphStore, StoredNoteLinks};
use itala_kernel::test_support::MemoryGraphStore;
use itala_kernel::vfs::{DynVfs, Vfs};
use itala_kernel::vfs_types::{DirEntry, Metadata, VfsEvent, VfsPath};
use itala_kernel::{NoteId, Result};
use itala_note::naming::slugify;
use itala_vfs_fs::LocalFsVfs;

/// Mutable call counters shared between a wrapper and its observer.
#[derive(Default)]
pub struct CallCounts {
    /// `DynGraphStore::put` calls.
    pub puts: AtomicUsize,
    /// `DynGraphStore::remove` calls.
    pub removes: AtomicUsize,
    /// `DynGraphStore::load` calls.
    pub loads: AtomicUsize,
    /// `DynVfs::read` calls.
    pub reads: AtomicUsize,
}

impl CallCounts {
    /// Current `put` count.
    pub fn puts(&self) -> usize {
        self.puts.load(Ordering::SeqCst)
    }

    /// Current `remove` count.
    // Used from the eviction tests (GI-2); kept with the sibling accessors.
    #[allow(dead_code)]
    pub fn removes(&self) -> usize {
        self.removes.load(Ordering::SeqCst)
    }

    /// Current `load` count.
    pub fn loads(&self) -> usize {
        self.loads.load(Ordering::SeqCst)
    }

    /// Current `read` count.
    pub fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

/// A `DynGraphStore` wrapper that counts calls and delegates to a
/// [`MemoryGraphStore`].
pub struct CountingStore {
    inner: MemoryGraphStore,
    counts: Arc<CallCounts>,
}

impl CountingStore {
    /// Wraps `inner`, returning the wrapper plus a shared counter handle.
    pub fn wrap(inner: MemoryGraphStore) -> (Self, Arc<CallCounts>) {
        let counts = Arc::new(CallCounts::default());
        (
            Self {
                inner,
                counts: Arc::clone(&counts),
            },
            counts,
        )
    }
}

#[async_trait]
impl DynGraphStore for CountingStore {
    async fn put(&self, note_id: NoteId, checksum: [u8; 32], payload: Bytes) -> Result<()> {
        self.counts.puts.fetch_add(1, Ordering::SeqCst);
        // MemoryGraphStore implements the native port, not the dyn shadow.
        GraphStore::put(&self.inner, note_id, checksum, payload).await
    }

    async fn remove(&self, note_id: NoteId) -> Result<()> {
        self.counts.removes.fetch_add(1, Ordering::SeqCst);
        GraphStore::remove(&self.inner, note_id).await
    }

    async fn load(&self) -> Result<Vec<StoredNoteLinks>> {
        self.counts.loads.fetch_add(1, Ordering::SeqCst);
        GraphStore::load(&self.inner).await
    }

    async fn clear(&self) -> Result<()> {
        GraphStore::clear(&self.inner).await
    }
}

/// A `DynVfs` wrapper that counts `read` calls and delegates everything.
pub struct CountingVfs {
    inner: Box<dyn DynVfs>,
    counts: Arc<CallCounts>,
}

impl CountingVfs {
    /// Wraps `inner`, returning the wrapper plus a shared counter handle.
    pub fn wrap(inner: Box<dyn DynVfs>) -> (Self, Arc<CallCounts>) {
        let counts = Arc::new(CallCounts::default());
        (
            Self {
                inner,
                counts: Arc::clone(&counts),
            },
            counts,
        )
    }
}

#[async_trait]
impl DynVfs for CountingVfs {
    async fn read(&self, path: &VfsPath) -> Result<Bytes> {
        self.counts.reads.fetch_add(1, Ordering::SeqCst);
        self.inner.read(path).await
    }

    async fn write(&self, path: &VfsPath, data: Bytes) -> Result<()> {
        self.inner.write(path, data).await
    }

    async fn list(&self, dir: &VfsPath) -> Result<Vec<DirEntry>> {
        self.inner.list(dir).await
    }

    async fn stat(&self, path: &VfsPath) -> Result<Metadata> {
        self.inner.stat(path).await
    }

    async fn rename(&self, from: &VfsPath, to: &VfsPath) -> Result<()> {
        self.inner.rename(from, to).await
    }

    async fn remove(&self, path: &VfsPath) -> Result<()> {
        self.inner.remove(path).await
    }

    fn watch(&self, dir: &VfsPath) -> BoxStream<'static, VfsEvent> {
        self.inner.watch(dir)
    }
}

/// A tempdir vault root that outlives every adapter opened over it.
pub struct VaultDir {
    dir: tempfile::TempDir,
}

impl VaultDir {
    /// Creates an empty vault root.
    ///
    /// # Panics
    /// Panics if the tempdir cannot be created.
    pub fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("tempdir"),
        }
    }

    /// Opens a fresh `LocalFsVfs` over the same root (adapters are cheap;
    /// canonicalization is the only cost).
    ///
    /// # Panics
    /// Panics if the adapter cannot be constructed.
    pub fn vfs(&self) -> LocalFsVfs {
        LocalFsVfs::new(self.dir.path()).expect("local vfs")
    }
}

/// Writes a note under the `Notes/` convention (`<slug>-<ulid>.md`),
/// returning its id and path.
///
/// # Panics
/// Panics if the path is invalid or the write fails.
pub async fn write_note(vfs: &LocalFsVfs, title: &str, body: &str) -> (NoteId, VfsPath) {
    let id = NoteId::new();
    let path = VfsPath::new(format!("Notes/{}-{id}.md", slugify(title))).expect("valid note path");
    vfs.write(&path, Bytes::from(body.to_owned()))
        .await
        .expect("write note");
    (id, path)
}
