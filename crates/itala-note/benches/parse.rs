//! Parse budget benches for doc-parse (SPEC-doc-parse.md), targeting
//! CI-class hardware:
//!
//! - full parse of a 10 KB note: **< 10 ms**
//! - incremental re-parse on a 1-char edit: **< 2 ms**
//!
//! Run with `cargo bench -p itala-note`. Setup (the initial parse) runs
//! outside the measured routine via `iter_batched`.

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use itala_note::model::{Edit, Span};
use itala_note::parse::{IncrementalParser, SyntaxModel};

/// Markdown-flavored lines (two with multibyte content), repeated to
/// ~10.6 KB — same corpus as the CI-safe smoke bounds in tests/parse.rs.
const BLOCK: &str = "\
# Heading 見出し level two

Some *emphasis*, **strong**, `code span`, and a [link](https://example.com/page).

- 項目 one with [[Wiki Target|表示]] inline
- item 두 with #tag/中 and ![[embed.png]]

> quote 引用 with more text to pad the line out nicely
";

fn ten_kb_note() -> String {
    BLOCK.repeat(21)
}

/// A one-char edit at `at`, as the parser's edit contract shapes it.
fn one_char_edit(at: usize, text: &str) -> Edit {
    // Toggle: insert at an empty span; the next bench iteration deletes it.
    let existing = text.chars().nth(at).unwrap_or(' ');
    Edit {
        span: Span::new(at, at).expect("benches build valid spans"),
        text: if existing == 'x' {
            " ".into()
        } else {
            "x".into()
        },
    }
}

fn bench_full_parse_10kb(c: &mut Criterion) {
    let mut group = c.benchmark_group("budget/full_parse_10kb");
    group.bench_function("parse", |b| {
        b.iter_batched(
            ten_kb_note,
            |text| black_box(SyntaxModel::parse(&text).expect("parse produces a tree")),
            BatchSize::PerIteration,
        );
    });
    group.finish();
}

fn bench_incremental_1char_10kb(c: &mut Criterion) {
    let mut group = c.benchmark_group("budget/incremental_1char_10kb");
    group.bench_function("apply", |b| {
        b.iter_batched(
            || {
                let text = ten_kb_note();
                let mid = text.chars().count() / 2;
                let parser = IncrementalParser::new(&text).expect("parse produces a tree");
                (parser, mid)
            },
            |(mut parser, mid)| {
                let edit = one_char_edit(mid, parser.text());
                black_box(parser.apply(&[edit]).expect("edit fits the document"));
            },
            BatchSize::PerIteration,
        );
    });
    group.finish();
}

criterion_group!(benches, bench_full_parse_10kb, bench_incremental_1char_10kb);
criterion_main!(benches);
