//! Port-conformance for the graph-store port, run against the reference
//! in-memory backend (GS-2). Every other backend runs the same shared suite
//! from its own test target.

use std::sync::Arc;

use bytes::Bytes;
use itala_kernel::NoteId;
use itala_kernel::graph::{DynGraphStore, into_dyn_graph};
use itala_kernel::test_support::MemoryGraphStore;
use itala_kernel::test_support::graph_conformance::{
    assert_corruption_skips_record, assert_graph_store_conformance, assert_payload_opacity,
};
use proptest::prelude::*;

#[tokio::test]
async fn memory_backend_passes_port_conformance() {
    let base = MemoryGraphStore::new();
    assert_graph_store_conformance(|| Arc::from(into_dyn_graph(base.clone()))).await;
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
        let store = into_dyn_graph(MemoryGraphStore::new());
        rt.block_on(assert_payload_opacity(&*store, &Bytes::from(payload)));
    }
}

#[tokio::test]
async fn memory_backend_skips_corrupt_records() {
    let mem = MemoryGraphStore::new();
    let store: Arc<dyn DynGraphStore> = Arc::from(into_dyn_graph(mem.clone()));
    assert_corruption_skips_record(&*store, || {
        let mem = mem.clone();
        async move {
            mem.inject_raw_record(NoteId::new(), Bytes::from_static(b"{ not json"));
        }
    })
    .await;
}
