//! Property tests for the doc-model (M2): serde round-trips here, delta
//! laws as the module grows. See SPEC-doc-model.md.

use itala_note::model::{DocumentDelta, Edit, Revision, Span};
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        ..ProptestConfig::default()
    })]

    #[test]
    fn revision_serde_roundtrips(num in any::<u64>(), checksum in any::<[u8; 32]>()) {
        let revision = Revision { num, checksum };
        let json = serde_json::to_string(&revision).unwrap();
        let back: Revision = serde_json::from_str(&json).unwrap();
        prop_assert_eq!(revision, back);
    }

    #[test]
    fn span_serde_roundtrips(a in any::<u32>(), b in any::<u32>()) {
        let span = Span { start: a.min(b) as usize, end: a.max(b) as usize };
        let json = serde_json::to_string(&span).unwrap();
        let back: Span = serde_json::from_str(&json).unwrap();
        prop_assert_eq!(span, back);
    }

    #[test]
    fn edit_serde_roundtrips(edit in any_edit()) {
        let json = serde_json::to_string(&edit).unwrap();
        let back: Edit = serde_json::from_str(&json).unwrap();
        prop_assert_eq!(edit, back);
    }

    #[test]
    fn document_delta_serde_roundtrips(delta in any_delta()) {
        let json = serde_json::to_string(&delta).unwrap();
        let back: DocumentDelta = serde_json::from_str(&json).unwrap();
        prop_assert_eq!(delta, back);
    }
}

fn any_revision() -> impl Strategy<Value = Revision> {
    (any::<u64>(), any::<[u8; 32]>()).prop_map(|(num, checksum)| Revision { num, checksum })
}

fn any_span() -> impl Strategy<Value = Span> {
    (any::<u32>(), any::<u32>()).prop_map(|(a, b)| Span {
        start: a.min(b) as usize,
        end: a.max(b) as usize,
    })
}

fn any_edit() -> impl Strategy<Value = Edit> {
    (any_span(), ".{0,64}").prop_map(|(span, text)| Edit {
        span,
        text: text.into(),
    })
}

/// Valid edit batches: boundaries sampled in `0..=max`, sorted and deduped,
/// then paired into `[start, end)` spans — ordered and non-overlapping by
/// construction.
fn ordered_edits(max: u32) -> impl Strategy<Value = Vec<Edit>> {
    (
        proptest::collection::vec(0..=max, 0..16),
        proptest::collection::vec(".{0,24}", 0..16),
    )
        .prop_map(|(bounds, texts)| {
            let mut bounds = bounds;
            bounds.sort_unstable();
            bounds.dedup();
            bounds
                .chunks(2)
                .zip(texts.iter())
                .map(|(chunk, text)| Edit {
                    span: Span {
                        start: chunk[0] as usize,
                        end: chunk[chunk.len() - 1] as usize,
                    },
                    text: text.as_str().into(),
                })
                .collect()
        })
}

fn any_delta() -> impl Strategy<Value = DocumentDelta> {
    (any_revision(), ordered_edits(1024)).prop_map(|(base_rev, edits)| {
        DocumentDelta::new(base_rev, edits).expect("strategy builds valid deltas")
    })
}

#[test]
fn types_reexported_at_crate_root() {
    let revision = itala_note::Revision {
        num: 0,
        checksum: [0; 32],
    };
    let delta = itala_note::DocumentDelta::new(revision, Vec::new()).expect("empty batch is valid");
    assert_eq!(
        delta.base_rev,
        itala_note::model::Revision {
            num: 0,
            checksum: [0; 32]
        }
    );

    let bad_edits = vec![
        itala_note::Edit {
            span: itala_note::Span { start: 0, end: 5 },
            text: "a".into(),
        },
        itala_note::Edit {
            span: itala_note::Span { start: 3, end: 6 },
            text: "b".into(),
        },
    ];
    assert!(matches!(
        itala_note::DocumentDelta::new(revision, bad_edits),
        Err(itala_note::ModelError::EditsOverlap { index: 1, .. })
    ));
}
