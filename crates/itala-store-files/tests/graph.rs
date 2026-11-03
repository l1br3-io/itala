//! Port-conformance + on-disk layout pins for `FilesGraphStore` (GS-3).
//!
//! The shared suite runs against a real local filesystem (reopen = fresh
//! adapter over the same tempdir); layout tests pin the
//! `.itala/graph/notes/<note_id>.json` contract.

use std::sync::Arc;

use bytes::Bytes;
use itala_kernel::NoteId;
use itala_kernel::graph::DynGraphStore;
use itala_kernel::test_support::graph_conformance::{
    assert_corruption_skips_record, assert_graph_store_conformance, assert_payload_opacity,
};
use itala_kernel::vfs::{Vfs, into_dyn};
use itala_kernel::vfs_types::VfsPath;
use itala_store_files::FilesGraphStore;

fn notes_dir() -> VfsPath {
    VfsPath::new(".itala/graph/notes").expect("valid notes dir path")
}

#[tokio::test]
async fn files_backend_passes_port_conformance() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().to_path_buf();
    assert_graph_store_conformance(move || {
        let vfs = itala_vfs_fs::LocalFsVfs::new(&root).expect("local vfs");
        Arc::new(FilesGraphStore::new(into_dyn(vfs)))
    })
    .await;
}

#[tokio::test]
async fn files_backend_round_trips_opaque_payload_bytes() {
    // Deterministic adversarial matrix rather than a proptest runner: the
    // arbitrary-byte property is already proven at the port level (kernel
    // test target); keeping this crate proptest-free keeps `Cargo.lock`
    // unchanged, a graph-store checkpoint bar.
    let matrix: Vec<Bytes> = vec![
        Bytes::new(),
        Bytes::from_static(b"\xff"),
        Bytes::from((0u8..=255).collect::<Vec<u8>>()),
        // Payload bytes that *look like* a valid record must still pass
        // through untouched — the store never interprets them.
        Bytes::from_static(b"{\"note_id\":\"fake\",\"checksum\":[0],\"payload\":[0]}"),
        Bytes::from(vec![0xa5u8; 4096]),
    ];
    for payload in &matrix {
        let tmp = tempfile::tempdir().expect("tempdir");
        let store = FilesGraphStore::new(into_dyn(
            itala_vfs_fs::LocalFsVfs::new(tmp.path()).expect("local vfs"),
        ));
        assert_payload_opacity(&store, payload).await;
    }
}

#[tokio::test]
async fn files_backend_skips_corrupt_records() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().to_path_buf();
    let store = FilesGraphStore::new(into_dyn(
        itala_vfs_fs::LocalFsVfs::new(&root).expect("local vfs"),
    ));
    assert_corruption_skips_record(&store, || {
        let root = root.clone();
        async move {
            let vfs = itala_vfs_fs::LocalFsVfs::new(&root).expect("local vfs");
            let garbage = notes_dir()
                .join(format!("{}.json", NoteId::new()).as_str())
                .expect("valid garbage path");
            vfs.write(&garbage, Bytes::from_static(b"{ not json"))
                .await
                .expect("write garbage record");
        }
    })
    .await;
}

#[tokio::test]
async fn layout_pins_one_json_file_per_note() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let store = FilesGraphStore::new(into_dyn(
        itala_vfs_fs::LocalFsVfs::new(tmp.path()).expect("local vfs"),
    ));
    let a = NoteId::new();
    let b = NoteId::new();
    store
        .put(a, [1u8; 32], Bytes::from_static(b"pa"))
        .await
        .expect("put a");
    store
        .put(b, [2u8; 32], Bytes::from_static(b"pb"))
        .await
        .expect("put b");

    let vfs = itala_vfs_fs::LocalFsVfs::new(tmp.path()).expect("local vfs");
    let entries = vfs.list(&notes_dir()).await.expect("list notes dir");
    let mut names: Vec<String> = entries
        .iter()
        .map(|e| e.path.file_name().unwrap_or_default().to_string())
        .collect();
    names.sort();
    let mut expected = vec![format!("{a}.json"), format!("{b}.json")];
    expected.sort();
    assert_eq!(names, expected, "one <note_id>.json file per note");

    // remove deletes exactly that file.
    store.remove(a).await.expect("remove a");
    let entries = vfs.list(&notes_dir()).await.expect("list after remove");
    assert_eq!(entries.len(), 1, "remove must delete the file");
    assert_eq!(
        entries[0].path.file_name(),
        Some(format!("{b}.json").as_str())
    );

    // clear removes the directory contents.
    store.clear().await.expect("clear");
    let entries = vfs.list(&notes_dir()).await.expect("list after clear");
    assert!(entries.is_empty(), "clear must remove directory contents");
}

#[tokio::test]
async fn clear_skips_junk_subdirectories_instead_of_erroring() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let store = FilesGraphStore::new(into_dyn(
        itala_vfs_fs::LocalFsVfs::new(tmp.path()).expect("local vfs"),
    ));
    store
        .put(NoteId::new(), [1u8; 32], Bytes::from_static(b"x"))
        .await
        .expect("put");

    // A junk non-empty subdirectory inside the notes dir — never a record,
    // but `vfs.remove` cannot delete it (remove_dir on a non-empty dir).
    let setup = itala_vfs_fs::LocalFsVfs::new(tmp.path()).expect("local vfs");
    let junk = notes_dir()
        .join("junk")
        .expect("junk dir path")
        .join("inner.txt")
        .expect("junk file path");
    setup
        .write(&junk, Bytes::from_static(b"junk"))
        .await
        .expect("write junk");

    // Records are discarded; the junk dir is left alone, not an error.
    store
        .clear()
        .await
        .expect("clear must not error on a junk subdirectory");
    let check = itala_vfs_fs::LocalFsVfs::new(tmp.path()).expect("local vfs");
    let entries = check.list(&notes_dir()).await.expect("list after clear");
    assert_eq!(entries.len(), 1, "only the junk dir remains");
    assert!(entries[0].metadata.is_dir, "the junk dir is untouched");
    assert!(
        store.load().await.expect("load").is_empty(),
        "store reports empty after clear"
    );
}

#[tokio::test]
async fn works_over_any_vfs_backend() {
    // Vfs-only construction: the same adapter over the in-memory VFS (the
    // wasm-relevant shape) behaves identically.
    let store = FilesGraphStore::new(into_dyn(itala_kernel::test_support::MemoryVfs::new()));
    let note = NoteId::new();
    store
        .put(note, [4u8; 32], Bytes::from_static(b"mem"))
        .await
        .expect("put");
    let loaded = store.load().await.expect("load");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].note_id, note);
    assert_eq!(loaded[0].payload, Bytes::from_static(b"mem"));
}
