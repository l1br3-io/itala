//! Property tests for the doc-model (M2): serde round-trips here, delta
//! laws as the module grows. See SPEC-doc-model.md.

use itala_note::model::{
    DocumentDelta, Edit, History, ModelError, Revision, Span, apply, compose, invert,
};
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

    #[test]
    fn undo_law_roundtrips((doc, delta) in doc_and_delta()) {
        let applied = apply(&delta, &doc).expect("delta is valid for its doc");
        let inverted = invert(&delta, &doc).expect("invert of a valid delta");
        let undone = apply(&inverted, &applied).expect("inverse applies to the applied doc");
        prop_assert_eq!(undone, doc);
    }

    #[test]
    fn invert_preserves_delta_invariants((doc, delta) in doc_and_delta()) {
        let inverted = invert(&delta, &doc).expect("invert of a valid delta");
        prop_assert!(DocumentDelta::new(delta.base_rev, inverted.edits).is_ok());
    }

    #[test]
    fn apply_arbitrary_raw_edits_never_panics(
        doc in any_doc(),
        raw in proptest::collection::vec((any::<u32>(), any::<u32>(), ".{0,12}"), 0..8)
    ) {
        // Raw pairs may be inverted, unordered, overlapping, or out of
        // bounds: apply must classify, never panic.
        let edits: Vec<Edit> = raw
            .into_iter()
            .map(|(a, b, text)| Edit {
                span: Span { start: a.min(b) as usize, end: a.max(b) as usize },
                text: text.into(),
            })
            .collect();
        let delta = DocumentDelta {
            base_rev: Revision { num: 0, checksum: [0; 32] },
            edits,
        };
        let _result = apply(&delta, &doc);
    }

    #[test]
    fn apply_rejects_span_past_eof(doc in any_doc()) {
        let len = doc.chars().count();
        let edits = vec![Edit {
            span: Span { start: len, end: len + 1 },
            text: "".into(),
        }];
        let delta = DocumentDelta {
            base_rev: Revision { num: 0, checksum: [0; 32] },
            edits,
        };
        let err = apply(&delta, &doc).expect_err("span past EOF is rejected");
        match err {
            ModelError::SpanOutOfBounds { span_end, char_len } => {
                prop_assert_eq!(span_end, len + 1);
                prop_assert_eq!(char_len, len);
            }
            other => panic!("expected SpanOutOfBounds, got {other:?}"),
        }
    }

    #[test]
    fn compose_law_matches_sequential_application((doc, first, second) in doc_and_sequential_deltas()) {
        let composed = compose(&first, &second).expect("sequential deltas compose");
        // The composed delta is a valid delta anchored at `first`'s base.
        prop_assert_eq!(composed.base_rev, first.base_rev);
        prop_assert!(DocumentDelta::new(composed.base_rev, composed.edits.clone()).is_ok());

        let after_first = apply(&first, &doc).expect("first is valid for its doc");
        let sequential = apply(&second, &after_first).expect("second is valid for after-first");
        prop_assert_eq!(apply(&composed, &doc).expect("composed is valid"), sequential);
    }

    #[test]
    fn history_undo_redo_roundtrips((doc, first, second) in doc_and_sequential_deltas()) {
        let rev0 = Revision { num: 0, checksum: [0; 32] };
        let mut history = History::new(rev0);

        history.record(first.clone(), &doc).expect("record computes the inverse");
        let content = apply(&first, &doc).expect("first is valid for its doc");
        history.record(second.clone(), &content).expect("record computes the inverse");
        let after_both = apply(&second, &content).expect("second is valid for its content");

        // Undo `second`, then redo it: content is restored.
        let rev_before_undo = history.revision().num;
        let undo_delta = history.undo().expect("stack is non-empty");
        let undone = apply(&undo_delta, &after_both).expect("inverse applies to current content");
        prop_assert_eq!(undone.as_str(), content.as_str());
        prop_assert!(history.revision().num > rev_before_undo);

        let rev_before_redo = history.revision().num;
        let redo_delta = history.redo(&undone).expect("redo is available after undo").expect("redo stack non-empty");
        let redone = apply(&redo_delta, &undone).expect("redo applies to the undone content");
        prop_assert_eq!(redone.as_str(), after_both.as_str());
        prop_assert!(history.revision().num > rev_before_redo);
        prop_assert!(!history.can_redo());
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

/// Documents mixing ASCII with multibyte chars (2-, 3-, and 4-byte) so char
/// (not byte) offset semantics are exercised.
fn any_doc() -> impl Strategy<Value = String> {
    "[a-z äöüßé漢字かな𠮷]{0,150}"
}

/// A delta whose spans are valid and in bounds for the paired document.
fn delta_for(doc_len: usize) -> impl Strategy<Value = DocumentDelta> {
    let max = u32::try_from(doc_len).expect("test docs are short");
    (any_revision(), ordered_edits(max)).prop_map(|(base_rev, edits)| {
        DocumentDelta::new(base_rev, edits).expect("strategy builds valid deltas")
    })
}

fn doc_and_delta() -> impl Strategy<Value = (String, DocumentDelta)> {
    any_doc().prop_flat_map(|doc| {
        let len = doc.chars().count();
        (Just(doc), delta_for(len))
    })
}

/// A document plus two deltas where `second` is valid against the result of
/// applying `first` — the precondition `compose` and the history tests need.
fn doc_and_sequential_deltas() -> impl Strategy<Value = (String, DocumentDelta, DocumentDelta)> {
    doc_and_delta().prop_flat_map(|(doc, first)| {
        let after_first = apply(&first, &doc).expect("first is valid for its doc");
        let len = after_first.chars().count();
        (Just(doc), Just(first), delta_for(len))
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
