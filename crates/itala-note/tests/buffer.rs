//! Property tests for the doc-buffer (M2): the oracle law — buffer content
//! equals the model's naive `String` application over the same delta
//! sequence — plus revision advancement and typed rejection (never a panic,
//! never a partial mutation) of stale or malformed deltas. See
//! SPEC-doc-buffer.md.

use itala_note::buffer::{BufferError, DocBuffer};
use itala_note::model::{self, DocumentDelta, Edit, Revision, Span};
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        ..ProptestConfig::default()
    })]

    /// Oracle law: across arbitrary delta sequences, the buffer's content
    /// equals naive String application of the same deltas, and each apply
    /// advances the revision by exactly one.
    #[test]
    fn buffer_matches_model_oracle_across_delta_sequences(
        doc in any_doc(),
        raw_batches in proptest::collection::vec(any_raw_batch(), 0..8),
    ) {
        let mut buffer = DocBuffer::new(&doc);
        let mut oracle = doc;
        prop_assert_eq!(buffer.text(), oracle.as_str());
        prop_assert_eq!(buffer.len_chars(), oracle.chars().count());

        for raw in raw_batches {
            let edits = normalized_edits(&raw, oracle.chars().count());
            let delta = DocumentDelta::new(buffer.revision(), edits)
                .expect("normalized batch is structurally valid");
            let before = buffer.revision();

            let applied = buffer.apply(&delta).expect("delta fits the buffer");
            oracle = model::apply(&delta, &oracle).expect("the same delta fits the oracle");

            prop_assert_eq!(applied.num, before.num + 1);
            prop_assert_eq!(buffer.revision(), applied);
            prop_assert_eq!(buffer.len_chars(), oracle.chars().count());
            prop_assert_eq!(buffer.text(), oracle.as_str());
        }
    }

    /// A base revision other than the buffer's current one is a typed
    /// error, never a panic, and leaves the buffer untouched.
    #[test]
    fn stale_base_revision_errors_and_leaves_buffer_untouched(
        doc in any_doc(),
        stale in any_revision(),
    ) {
        let mut buffer = DocBuffer::new(&doc);
        let text_before = buffer.text();
        let current = buffer.revision();
        prop_assume!(stale != current);

        let delta = DocumentDelta::new(stale, Vec::new()).expect("empty batch is valid");
        match buffer.apply(&delta) {
            Err(BufferError::StaleRevision { base, current: at }) => {
                prop_assert_eq!(base, stale);
                prop_assert_eq!(at, current);
            }
            other => panic!("expected StaleRevision, got {other:?}"),
        }
        prop_assert_eq!(buffer.text(), text_before);
        prop_assert_eq!(buffer.revision(), current);
    }

    /// Re-applying an already-applied delta is stale, and changes nothing.
    #[test]
    fn reapplying_an_applied_delta_is_stale(doc in any_doc(), raw in any_raw_batch()) {
        let mut buffer = DocBuffer::new(&doc);
        let edits = normalized_edits(&raw, buffer.len_chars());
        let delta =
            DocumentDelta::new(buffer.revision(), edits).expect("normalized batch is valid");
        buffer.apply(&delta).expect("first application succeeds");
        let after = buffer.text();
        let rev = buffer.revision();

        let reapplied = matches!(
            buffer.apply(&delta),
            Err(BufferError::StaleRevision { .. })
        );
        prop_assert!(reapplied, "re-applying an applied delta must be stale");
        prop_assert_eq!(buffer.text(), after);
        prop_assert_eq!(buffer.revision(), rev);
    }

    /// Arbitrarily malformed batches (unordered, overlapping, inverted,
    /// out-of-bounds spans) classify into typed errors — never a panic,
    /// never a partial mutation.
    #[test]
    fn applying_arbitrary_raw_deltas_never_panics_or_partially_mutates(
        doc in any_doc(),
        raw in proptest::collection::vec((any::<u32>(), any::<u32>(), ".{0,12}"), 0..8),
    ) {
        let mut buffer = DocBuffer::new(&doc);
        let text_before = buffer.text();
        let rev_before = buffer.revision();

        let edits: Vec<Edit> = raw
            .into_iter()
            .map(|(a, b, text)| Edit {
                span: Span {
                    start: a.min(b) as usize,
                    end: a.max(b) as usize,
                },
                text: text.into(),
            })
            .collect();
        let delta = DocumentDelta {
            base_rev: rev_before,
            edits,
        };

        if buffer.apply(&delta).is_err() {
            prop_assert_eq!(buffer.text(), text_before, "a rejected delta mutates nothing");
            prop_assert_eq!(buffer.revision(), rev_before);
        }
    }
}

#[test]
fn new_starts_at_revision_zero_with_blake3_checksum_of_content() {
    let buffer = DocBuffer::new("héllo");
    let rev = buffer.revision();
    assert_eq!(rev.num, 0);
    let expected: [u8; 32] = blake3::hash("héllo".as_bytes()).into();
    assert_eq!(rev.checksum, expected);
}

#[test]
fn apply_matches_model_on_multibyte_boundaries() {
    // Same fixture as the model suite: é is char 1, ö is char 7.
    let doc = "héllo wörld";
    let mut buffer = DocBuffer::new(doc);
    let delta = DocumentDelta::new(
        buffer.revision(),
        vec![
            Edit {
                span: Span::new(1, 1).expect("valid span"),
                text: "é".into(),
            },
            Edit {
                span: Span::new(7, 8).expect("valid span"),
                text: "Ö".into(),
            },
        ],
    )
    .expect("valid batch");
    let expected = model::apply(&delta, doc).expect("model applies its own delta");

    buffer.apply(&delta).expect("buffer applies the same delta");
    assert_eq!(buffer.text(), expected);
    assert_eq!(buffer.text(), "hééllo wÖrld");
}

#[test]
fn empty_batch_still_advances_the_revision_once() {
    let mut buffer = DocBuffer::new("abc");
    let rev = buffer.revision();
    let delta = DocumentDelta::new(rev, Vec::new()).expect("empty batch is valid");

    let applied = buffer.apply(&delta).expect("empty batch applies");
    assert_eq!(applied.num, rev.num + 1);
    assert_eq!(buffer.revision(), applied);
    assert_eq!(buffer.text(), "abc");
}

/// Documents mixing ASCII with multibyte chars (2-, 3-, and 4-byte) so char
/// (not byte) offset semantics are exercised — the same domain as the model
/// tests.
fn any_doc() -> impl Strategy<Value = String> {
    "[a-z äöüßé漢字かな𠮷]{0,150}"
}

fn any_revision() -> impl Strategy<Value = Revision> {
    (any::<u64>(), any::<[u8; 32]>()).prop_map(|(num, checksum)| Revision { num, checksum })
}

fn any_raw_batch() -> impl Strategy<Value = Vec<(u32, u32, String)>> {
    proptest::collection::vec((any::<u32>(), any::<u32>(), ".{0,24}"), 0..8)
}

/// Normalizes a raw batch into an ordered, non-overlapping, in-bounds batch
/// against a `max`-char document: clamp the sampled boundaries into range,
/// sort, dedup, pair into spans — the same construction the model tests
/// use, applied dynamically so every batch fits the oracle's evolving
/// length.
fn normalized_edits(raw: &[(u32, u32, String)], max: usize) -> Vec<Edit> {
    let bound = u32::try_from(max).expect("test docs stay small") + 1;
    let mut bounds: Vec<u32> = raw.iter().map(|&(a, b, _)| a.min(b) % bound).collect();
    bounds.sort_unstable();
    bounds.dedup();
    bounds
        .chunks(2)
        .zip(raw.iter())
        .map(|(chunk, (_, _, text))| Edit {
            span: Span {
                start: chunk[0] as usize,
                end: chunk[chunk.len() - 1] as usize,
            },
            text: text.as_str().into(),
        })
        .collect()
}
