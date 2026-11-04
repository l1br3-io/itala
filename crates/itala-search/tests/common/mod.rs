//! Shared fixtures for `itala-search` integration tests.
//!
//! A shared in-memory vault (`Arc<MemoryVfs>` behind a `DynVfs` wrapper, so
//! two `Search` lifetimes can see the same files — the reopen case),
//! ULID-convention note writers, and counting wrappers that make the
//! reconcile fast path observable (no reads, no re-puts).

// Each test binary links this module but uses a subset of it.
#![allow(dead_code)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use bytes::Bytes;
use futures::stream::BoxStream;
use itala_kernel::search::{DynSearchStore, StoredSearchDoc};
use itala_kernel::test_support::{MemorySearchStore, MemoryVfs};
use itala_kernel::vfs::{DynVfs, Vfs};
use itala_kernel::vfs_types::{DirEntry, Metadata, VfsEvent, VfsPath};
use itala_kernel::{NoteId, Result};

/// A `DynVfs` adapter over a shared `Arc<MemoryVfs>`.
///
/// The kernel's test-support `MemoryVfs` has no clone-over-the-same-files
/// handle (the port clones locations, not contents), while reconcile tests
/// need exactly that: two `Search` lifetimes over one vault, the way a
/// reopen sees the files a previous process left behind.
pub struct SharedVfs {
    files: Arc<MemoryVfs>,
}

impl SharedVfs {
    /// Wraps `files` into a boxed [`DynVfs`].
    #[must_use]
    pub fn boxed(files: Arc<MemoryVfs>) -> Box<dyn DynVfs> {
        Box::new(Self { files })
    }
}

#[async_trait]
impl DynVfs for SharedVfs {
    async fn read(&self, path: &VfsPath) -> Result<Bytes> {
        self.files.read(path).await
    }

    async fn write(&self, path: &VfsPath, data: Bytes) -> Result<()> {
        self.files.write(path, data).await
    }

    async fn list(&self, dir: &VfsPath) -> Result<Vec<DirEntry>> {
        self.files.list(dir).await
    }

    async fn stat(&self, path: &VfsPath) -> Result<Metadata> {
        self.files.stat(path).await
    }

    async fn rename(&self, from: &VfsPath, to: &VfsPath) -> Result<()> {
        self.files.rename(from, to).await
    }

    async fn remove(&self, path: &VfsPath) -> Result<()> {
        self.files.remove(path).await
    }

    fn watch(&self, dir: &VfsPath) -> BoxStream<'static, VfsEvent> {
        self.files.watch(dir)
    }
}

/// Mutable call counters shared between a wrapper and its observer.
#[derive(Default)]
pub struct CallCounts {
    /// `DynSearchStore::put` calls.
    pub puts: AtomicUsize,
    /// `DynSearchStore::remove` calls.
    pub removes: AtomicUsize,
    /// `DynSearchStore::load` calls.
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

/// A [`DynSearchStore`] wrapper that counts calls and delegates to any
/// backing store.
pub struct CountingStore {
    inner: Arc<dyn DynSearchStore>,
    counts: Arc<CallCounts>,
}

impl CountingStore {
    /// Wraps `inner`, returning the wrapper plus a shared counter handle.
    pub fn wrap(inner: Arc<dyn DynSearchStore>) -> (Self, Arc<CallCounts>) {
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
impl DynSearchStore for CountingStore {
    async fn put(&self, note_id: NoteId, checksum: [u8; 32], payload: Bytes) -> Result<()> {
        self.counts.puts.fetch_add(1, Ordering::SeqCst);
        self.inner.put(note_id, checksum, payload).await
    }

    async fn remove(&self, note_id: NoteId) -> Result<()> {
        self.counts.removes.fetch_add(1, Ordering::SeqCst);
        self.inner.remove(note_id).await
    }

    async fn load(&self) -> Result<Vec<StoredSearchDoc>> {
        self.counts.loads.fetch_add(1, Ordering::SeqCst);
        self.inner.load().await
    }

    async fn clear(&self) -> Result<()> {
        self.inner.clear().await
    }
}

/// A [`DynVfs`] wrapper that counts `read` calls and delegates everything.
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

/// Writes a note under the `Notes/` convention (`<slug>-<ulid>.md`),
/// returning its id and path.
///
/// # Panics
/// Panics if the path is invalid or the write fails.
pub async fn write_note(vfs: &MemoryVfs, slug: &str, body: &str) -> (NoteId, VfsPath) {
    let id = NoteId::new();
    let path = VfsPath::new(format!("Notes/{slug}-{id}.md")).expect("valid note path");
    vfs.write(&path, Bytes::from(body.to_owned()))
        .await
        .expect("write note");
    (id, path)
}

/// Opens a `Search` over `files` with a fresh [`MemorySearchStore`],
/// returning the context plus the store's cloneable handle.
///
/// # Panics
/// Panics if the open fails.
pub async fn opened(files: &Arc<MemoryVfs>) -> (itala_search::Search, MemorySearchStore) {
    let mem = MemorySearchStore::new();
    let handle = mem.clone();
    let search = itala_search::Search::open(
        SharedVfs::boxed(Arc::clone(files)),
        Arc::from(itala_kernel::into_dyn_search(mem)),
    )
    .await
    .expect("open");
    (search, handle)
}
