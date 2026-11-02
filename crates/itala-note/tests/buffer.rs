//! Property tests for the doc-buffer (M2): the oracle law — buffer content
//! equals the model's naive `String` application over the same delta
//! sequence — plus revision advancement and typed rejection (never a panic,
//! never a partial mutation) of stale or malformed deltas. See
//! SPEC-doc-buffer.md.

use itala_note::buffer::{BufferError, DocBuffer, Position};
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

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        ..ProptestConfig::default()
    })]

    /// Round-trip law: for every valid offset, mapping to a position and
    /// back is the identity.
    #[test]
    fn position_mapping_round_trips(doc_and_offset in doc_with_offset()) {
        let (doc, offset) = doc_and_offset;
        let buffer = DocBuffer::new(&doc);

        let position = buffer
            .offset_to_position(offset)
            .expect("offset within bounds maps");
        let back = buffer
            .position_to_offset(position)
            .expect("a mapped position is valid");
        prop_assert_eq!(back, offset);
    }

    /// Arbitrary positions either classify into a typed error or map to an
    /// offset that maps back to the same position — never a panic, never a
    /// silent wrong line.
    #[test]
    fn arbitrary_positions_never_panic_and_round_trip_when_valid(
        doc in any_multiline_doc(),
        line in any::<u32>(),
        column in any::<u32>(),
    ) {
        let buffer = DocBuffer::new(&doc);
        let position = Position { line: line as usize, column: column as usize };

        if let Ok(offset) = buffer.position_to_offset(position) {
            let back = buffer
                .offset_to_position(offset)
                .expect("an offset produced by the buffer is in bounds");
            prop_assert_eq!(back, position);
        }
    }

    /// Chunks reassemble to exactly the full content, char for char.
    #[test]
    fn chunks_reassemble_to_the_full_content(doc in any_multiline_doc()) {
        let buffer = DocBuffer::new(&doc);
        let rejoined: String = buffer.chunks().collect();
        prop_assert_eq!(rejoined.as_str(), doc.as_str());
        prop_assert_eq!(
            buffer.chunks().map(<str>::len).sum::<usize>(),
            doc.len()
        );
    }
}

#[test]
fn position_mapping_counts_multibyte_chars_not_bytes() {
    // h=0, é=1, l=2, l=3, o=4, \n=5, w=6, ö=7, r=8, l=9, d=10.
    let buffer = DocBuffer::new("héllo\nwörld");
    assert_eq!(buffer.len_lines(), 2);

    // The ö is column 1 of line 1 — one char in, not three bytes in.
    assert_eq!(
        buffer.offset_to_position(7).expect("in bounds"),
        Position { line: 1, column: 1 }
    );
    // Offsets on the multibyte-heavy first line round-trip exactly.
    for offset in 0..=5 {
        let pos = buffer.offset_to_position(offset).expect("in bounds");
        assert_eq!(
            buffer
                .position_to_offset(pos)
                .expect("mapped positions are valid"),
            offset
        );
    }
    // Column 5 of line 0 is the position at the line break.
    assert_eq!(
        buffer.offset_to_position(5).expect("in bounds"),
        Position { line: 0, column: 5 }
    );
}

#[test]
fn carriage_return_is_an_ordinary_char_not_a_line_break() {
    // Lines break on \n exactly: the \r of a \r\n pair belongs to the line
    // it ends, so line 0 is "a\r" — two chars.
    let buffer = DocBuffer::new("a\r\nb");
    assert_eq!(buffer.len_lines(), 2);

    assert_eq!(
        buffer.offset_to_position(2).expect("in bounds"),
        Position { line: 0, column: 2 }
    );
    assert_eq!(
        buffer
            .position_to_offset(Position { line: 0, column: 2 })
            .expect("column at the line break is valid"),
        2
    );
    // Column 3 would sit past the \n, inside line 1.
    assert!(matches!(
        buffer.position_to_offset(Position { line: 0, column: 3 }),
        Err(BufferError::PositionOutOfBounds {
            line: 0,
            column: 3,
            lines: 2
        })
    ));
}

#[test]
fn empty_and_trailing_newline_documents_have_the_documented_lines() {
    let empty = DocBuffer::new("");
    assert_eq!(empty.len_lines(), 1);
    assert_eq!(
        empty.offset_to_position(0).expect("in bounds"),
        Position { line: 0, column: 0 }
    );

    // Content ending in a line break has a final empty line.
    let trailing = DocBuffer::new("a\n");
    assert_eq!(trailing.len_lines(), 2);
    assert_eq!(
        trailing.offset_to_position(2).expect("in bounds"),
        Position { line: 1, column: 0 }
    );
}

#[test]
fn out_of_bounds_offsets_and_positions_are_typed_errors() {
    let buffer = DocBuffer::new("ab\ncd"); // len 5, 2 lines
    assert!(matches!(
        buffer.offset_to_position(6),
        Err(BufferError::OutOfBounds {
            offset: 6,
            len_chars: 5
        })
    ));
    // The end-of-buffer offset itself is valid.
    assert!(buffer.offset_to_position(5).is_ok());

    assert!(matches!(
        buffer.position_to_offset(Position { line: 2, column: 0 }),
        Err(BufferError::PositionOutOfBounds {
            line: 2,
            column: 0,
            lines: 2
        })
    ));
    // Line 1 is "cd": column 3 is past its end.
    assert!(matches!(
        buffer.position_to_offset(Position { line: 1, column: 3 }),
        Err(BufferError::PositionOutOfBounds {
            line: 1,
            column: 3,
            ..
        })
    ));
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

/// A document paired with a valid offset into it — `0..=len_chars`.
fn doc_with_offset() -> impl Strategy<Value = (String, usize)> {
    any_multiline_doc().prop_flat_map(|doc| {
        let len = doc.chars().count();
        (Just(doc), 0..=len)
    })
}

/// Like [`any_doc`] but with line breaks, so line/column mapping sees real
/// multi-line documents.
fn any_multiline_doc() -> impl Strategy<Value = String> {
    "[a-z äöüßé漢字かな𠮷\n]{0,150}"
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

mod budget_smoke {
    //! CI-safe mirrors of the spec budgets at >= 10x the bench targets, so
    //! gross regressions surface in `just test` without timing flakiness.
    //! The real budgets are measured by `cargo bench -p itala-note`
    //! (benches/buffer.rs); these bounds only catch order-of-magnitude
    //! regressions.

    use std::time::{Duration, Instant};

    use itala_note::buffer::{DocBuffer, Position};
    use itala_note::model::{DocumentDelta, Edit, Span};

    /// A single 79-char note line (78 chars + LF) — same corpus as the
    /// benches.
    const LINE: &str =
        "lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor\n";

    fn one_mb_text() -> String {
        LINE.repeat(13_300)
    }

    fn ten_kb_text() -> String {
        LINE.repeat(130)
    }

    fn one_char_insert(buffer: &DocBuffer, at: usize) -> DocumentDelta {
        DocumentDelta::new(
            buffer.revision(),
            vec![Edit {
                span: Span::new(at, at).expect("tests build valid spans"),
                text: "x".into(),
            }],
        )
        .expect("tests build valid deltas")
    }

    #[test]
    fn apply_1char_on_1mb_within_10x_of_1ms_budget() {
        let text = one_mb_text();
        let mut buffer = DocBuffer::new(&text);
        let delta = one_char_insert(&buffer, buffer.len_chars() / 2);

        let start = Instant::now();
        buffer.apply(&delta).expect("delta fits its buffer");
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_millis(10),
            "apply took {elapsed:?}, over 10x the 1 ms budget"
        );
    }

    #[test]
    fn coordinate_queries_on_1mb_within_10x_of_50us_budget() {
        let text = one_mb_text();
        let buffer = DocBuffer::new(&text);
        let mid = buffer.len_chars() / 2;
        let position = Position {
            line: buffer.len_lines() / 2,
            column: 40,
        };

        let start = Instant::now();
        let mapped = buffer.offset_to_position(mid).expect("offset is in bounds");
        let back = buffer
            .position_to_offset(position)
            .expect("position is valid");
        let elapsed = start.elapsed();
        assert_eq!(buffer.position_to_offset(mapped).expect("round trips"), mid);
        assert!(back >= mid.saturating_sub(80));
        assert!(
            elapsed < Duration::from_micros(500),
            "two queries took {elapsed:?}, over 10x the 50 us budget"
        );
    }

    #[test]
    fn construct_from_10kb_within_10x_of_5ms_budget() {
        let text = ten_kb_text();

        let start = Instant::now();
        let buffer = DocBuffer::new(&text);
        let elapsed = start.elapsed();
        assert_eq!(buffer.len_chars(), 130 * LINE.chars().count());
        assert!(
            elapsed < Duration::from_millis(50),
            "construction took {elapsed:?}, over 10x the 5 ms budget"
        );
    }
}
