//! Property suite for the search-text tokenizer (ST-2): extraction of
//! arbitrary strings is total, spans stay in-bounds and non-overlapping,
//! positions are dense, and case folding is idempotent. Field-extraction
//! fixtures (ST-3) join this file as the module grows.

use itala_search::text::tokenize;
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn tokenization_total_span_position_consistent(s in ".*") {
        let tokens = tokenize(&s);
        let char_count = s.chars().count();
        for (i, tok) in tokens.iter().enumerate() {
            // Spans are in-bounds, non-empty, and point at the source run.
            prop_assert!(tok.span.end <= char_count);
            prop_assert!(tok.span.start < tok.span.end);
            let slice: String = s
                .chars()
                .skip(tok.span.start)
                .take(tok.span.len())
                .collect();
            prop_assert_eq!(slice.to_lowercase(), tok.text.as_str());
            // Positions are dense from 0.
            prop_assert_eq!(
                tok.position,
                u32::try_from(i).expect("bounded input keeps indices in u32")
            );
            // Folding is idempotent on already-folded token text.
            prop_assert_eq!(tok.text.to_lowercase(), tok.text.as_str());
        }
        // Runs are maximal: consecutive tokens never touch, so nothing
        // alnum was split mid-run and nothing overlaps.
        for pair in tokens.windows(2) {
            prop_assert!(pair[0].span.end < pair[1].span.start);
        }
    }
}

#[test]
fn lowercase_expansion_stays_one_token() {
    // 'İ' folds to "i" + U+0307 (a non-alnum combining mark): the source
    // run is one alnum char pair, so the token keeps the folded text even
    // though it is no longer a single alphanumeric run. Pinned so the
    // run/fold split stays observable.
    let tokens = tokenize("İx");
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].text, "i̇x");
    assert_eq!(tokens[0].span, itala_note::Span::new(0, 2).unwrap());
}
