//! Port-conformance for the search-store port, run against the reference
//! in-memory backend (SS-2). Every other backend runs the same shared suite
//! from its own test target.

use std::sync::Arc;

use bytes::Bytes;
use itala_kernel::NoteId;
use itala_kernel::search::{DynSearchStore, into_dyn_search};
use itala_kernel::test_support::MemorySearchStore;
use itala_kernel::test_support::search_conformance::{
    assert_corruption_skips_record, assert_payload_opacity, assert_search_store_conformance,
};
use proptest::prelude::*;

#[tokio::test]
async fn memory_backend_passes_port_conformance() {
    let base = MemorySearchStore::new();
    assert_search_store_conformance(|| Arc::from(into_dyn_search(base.clone()))).await;
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]
    #[test]
    fn memory_backend_round_trips_arbitrary_payloads(
        payload in proptest::collection::vec(any::<u8>(), 0..256),
    ) {
        // `proptest!` bodies are sync; drive the async store on a per-case
        // current-thread runtime.
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let store = into_dyn_search(MemorySearchStore::new());
        rt.block_on(assert_payload_opacity(&*store, &Bytes::from(payload)));
    }
}

#[tokio::test]
async fn memory_backend_skips_corrupt_records() {
    let mem = MemorySearchStore::new();
    let store: Arc<dyn DynSearchStore> = Arc::from(into_dyn_search(mem.clone()));
    assert_corruption_skips_record(&*store, || {
        let mem = mem.clone();
        async move {
            mem.inject_raw_record(NoteId::new(), Bytes::from_static(b"{ not json"));
        }
    })
    .await;
}
