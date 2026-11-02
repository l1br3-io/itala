//! Engine-level budget benches for the doc-buffer (SPEC-doc-buffer.md),
//! targeting 2020-class desktop hardware:
//!
//! - apply a 1-char edit on a 1 MB buffer: **< 1 ms**
//! - offset↔line/col query on 1 MB: **< 50 µs**
//! - construct from a 10 KB note: **< 5 ms**
//!
//! Run with `cargo bench -p itala-note`. Setup (building the buffer) runs
//! outside the measured routine via `iter_batched`.

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use itala_note::buffer::DocBuffer;
use itala_note::model::{DocumentDelta, Edit, Span};

/// A single 79-char note line (78 chars + LF).
const LINE: &str =
    "lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor\n";

/// ~1.05 MB of note-like text: 13 300 lines of 79 chars each.
fn one_mb_text() -> String {
    LINE.repeat(13_300)
}

/// ~10.3 KB of note-like text: 130 lines of 79 chars each.
fn ten_kb_text() -> String {
    LINE.repeat(130)
}

/// A one-char insertion at `at`, valid against `buffer`'s revision.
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

fn bench_apply_1_char_on_1mb(c: &mut Criterion) {
    let text = one_mb_text();
    let mut group = c.benchmark_group("budget/apply_1char_1mb");
    group.bench_function("apply", |b| {
        b.iter_batched(
            || {
                let buffer = DocBuffer::new(&text);
                let delta = one_char_insert(&buffer, buffer.len_chars() / 2);
                (buffer, delta)
            },
            |(mut buffer, delta)| black_box(buffer.apply(&delta).expect("delta fits its buffer")),
            BatchSize::PerIteration,
        );
    });
    group.finish();
}

fn bench_coordinate_queries_on_1mb(c: &mut Criterion) {
    let text = one_mb_text();
    let mut group = c.benchmark_group("budget/coords_1mb");

    group.bench_function("offset_to_position", |b| {
        b.iter_batched(
            || {
                let buffer = DocBuffer::new(&text);
                let mid = buffer.len_chars() / 2;
                (buffer, mid)
            },
            |(buffer, offset)| {
                black_box(
                    buffer
                        .offset_to_position(offset)
                        .expect("offset is in bounds"),
                )
            },
            BatchSize::PerIteration,
        );
    });

    group.bench_function("position_to_offset", |b| {
        b.iter_batched(
            || {
                let buffer = DocBuffer::new(&text);
                let position = itala_note::buffer::Position {
                    line: buffer.len_lines() / 2,
                    column: 40,
                };
                (buffer, position)
            },
            |(buffer, position)| {
                black_box(
                    buffer
                        .position_to_offset(position)
                        .expect("position is valid"),
                )
            },
            BatchSize::PerIteration,
        );
    });

    group.finish();
}

fn bench_construct_from_10kb(c: &mut Criterion) {
    let text = ten_kb_text();
    let mut group = c.benchmark_group("budget/construct_10kb");
    group.bench_function("new", |b| {
        b.iter(|| black_box(DocBuffer::new(black_box(&text))));
    });
    group.finish();
}

criterion_group!(
    benches,
    bench_apply_1_char_on_1mb,
    bench_coordinate_queries_on_1mb,
    bench_construct_from_10kb,
);
criterion_main!(benches);
