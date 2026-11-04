//! `FilesSearchStore` — JSON-on-Vfs adapter for [`DynSearchStore`].
//!
//! Implements ADR-0004 §1/§5 for the M4 search port: one JSON file per note
//! at `.itala/index/notes/<note_id>.json` (the ARCHITECTURE §5 reserved
//! location), carrying the opaque search-document payload plus the
//! index-time BLAKE3 checksum. The payload is never interpreted here —
//! the search context owns its schema.
//!
//! Corruption policy: a per-note file that fails to parse is skipped with
//! a `tracing` warning; reconcile re-derives the record later. Store-level
//! failures (anything other than a missing file) surface as errors.

use async_trait::async_trait;
use bytes::Bytes;

use itala_kernel::search::{DynSearchStore, StoredSearchDoc};
use itala_kernel::vfs::DynVfs;
use itala_kernel::vfs_types::VfsPath;
use itala_kernel::{Error, NoteId, Result};

const NOTES_DIR: &str = ".itala/index/notes";

/// Serialized per-note record file. Private: the adapter owns its encoding.
#[derive(serde::Serialize, serde::Deserialize)]
struct SearchRecord {
    note_id: String,
    checksum: [u8; 32],
    payload: Vec<u8>,
}

impl SearchRecord {
    fn from_stored(stored: &StoredSearchDoc) -> Self {
        Self {
            note_id: stored.note_id.to_string(),
            checksum: stored.checksum,
            payload: stored.payload.to_vec(),
        }
    }

    fn to_stored(&self) -> Result<StoredSearchDoc> {
        Ok(StoredSearchDoc {
            note_id: self
                .note_id
                .parse()
                .map_err(|e| Error::invalid_id(format!("note id parse: {e}")))?,
            checksum: self.checksum,
            payload: Bytes::from(self.payload.clone()),
        })
    }
}

/// Parses one record-file body into a [`StoredSearchDoc`].
///
/// `None` means the file is not a healthy record: unparseable id, corrupt
/// JSON, or a body/filename id mismatch. Each case warns and lets `load`
/// skip the file — reconcile re-derives it later.
fn parse_record(id_str: &str, name: &str, bytes: &Bytes) -> Option<StoredSearchDoc> {
    let Ok(file_id) = id_str.parse::<NoteId>() else {
        tracing::warn!(
            file = name,
            "skipping corrupt search record: unparseable note id"
        );
        return None;
    };
    match serde_json::from_slice::<SearchRecord>(bytes) {
        Ok(record) => match record.to_stored() {
            Ok(stored) if stored.note_id == file_id => Some(stored),
            Ok(_) => {
                tracing::warn!(file = name, "skipping corrupt search record: id mismatch");
                None
            }
            Err(e) => {
                tracing::warn!(file = name, error = %e, "skipping corrupt search record");
                None
            }
        },
        Err(e) => {
            tracing::warn!(file = name, error = %e, "skipping corrupt search record");
            None
        }
    }
}

/// File-backed `DynSearchStore` adapter.
pub struct FilesSearchStore {
    vfs: Box<dyn DynVfs>,
}

impl FilesSearchStore {
    /// Creates an adapter over the given VFS. The VFS must be writeable.
    #[must_use]
    pub fn new(vfs: Box<dyn DynVfs>) -> Self {
        Self { vfs }
    }

    fn record_path(note_id: NoteId) -> Result<VfsPath> {
        VfsPath::new(NOTES_DIR)?.join(format!("{note_id}.json").as_str())
    }

    fn notes_dir() -> Result<VfsPath> {
        VfsPath::new(NOTES_DIR)
    }
}

#[async_trait]
impl DynSearchStore for FilesSearchStore {
    async fn put(&self, note_id: NoteId, checksum: [u8; 32], payload: Bytes) -> Result<()> {
        let stored = StoredSearchDoc {
            note_id,
            checksum,
            payload,
        };
        let raw = serde_json::to_vec(&SearchRecord::from_stored(&stored))
            .map_err(|e| Error::config(format!("serialize search record: {e}")))?;
        let path = Self::record_path(note_id)?;
        self.vfs.write(&path, Bytes::from(raw)).await
    }

    async fn remove(&self, note_id: NoteId) -> Result<()> {
        let path = Self::record_path(note_id)?;
        // Ok and NotFound both map to Ok: removing a never-indexed note is
        // not an error (idempotent evict — see `SearchStore::remove`).
        match self.vfs.remove(&path).await {
            Ok(()) | Err(Error::NotFound { .. }) => Ok(()),
            Err(e) => Err(e),
        }
    }

    async fn load(&self) -> Result<Vec<StoredSearchDoc>> {
        let dir = Self::notes_dir()?;
        let entries = match self.vfs.list(&dir).await {
            Ok(e) => e,
            // No stored search documents yet — empty store, not an error.
            Err(Error::NotFound { .. }) => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut out = Vec::with_capacity(entries.len());
        for entry in entries {
            if entry.metadata.is_dir {
                continue;
            }
            let Some(name) = entry.path.file_name() else {
                continue;
            };
            // Cheap filter before the read: only `<note_id>.json` files are
            // record candidates.
            let Some(id_str) = name.strip_suffix(".json") else {
                continue;
            };
            let bytes = match self.vfs.read(&entry.path).await {
                Ok(b) => b,
                Err(e) => {
                    tracing::warn!(
                        file = name,
                        error = %e,
                        "skipping corrupt search record: unreadable"
                    );
                    continue;
                }
            };
            if let Some(stored) = parse_record(id_str, name, &bytes) {
                out.push(stored);
            }
        }
        Ok(out)
    }

    async fn clear(&self) -> Result<()> {
        let dir = Self::notes_dir()?;
        let entries = match self.vfs.list(&dir).await {
            Ok(e) => e,
            // Nothing stored yet — already clear.
            Err(Error::NotFound { .. }) => return Ok(()),
            Err(e) => return Err(e),
        };
        for entry in entries {
            // A directory is never a record (load skips them too); a junk
            // dir must not abort the rebuild path.
            if entry.metadata.is_dir {
                continue;
            }
            self.vfs.remove(&entry.path).await?;
        }
        Ok(())
    }
}
