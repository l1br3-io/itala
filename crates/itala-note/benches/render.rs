//! Render budget benches for doc-render (SPEC-doc-render.md), targeting
//! CI-class hardware:
//!
//! - build the IR for a 10 KB note: **< 5 ms**
//!
//! Run with `cargo bench -p itala-note`. Setup (the parse) runs outside the
//! measured routine via `iter_batched`; only the IR build is measured.

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use itala_note::parse::SyntaxModel;
use itala_note::render::RenderTree;

/// Markdown-flavored lines (two with multibyte content), repeated to
/// ~10.6 KB — same corpus as the CI-safe smoke bounds in tests/render.rs.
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

fn bench_build_ir_10kb(c: &mut Criterion) {
    let mut group = c.benchmark_group("budget/render_build_ir_10kb");
    group.bench_function("build", |b| {
        b.iter_batched(
            || {
                let text = ten_kb_note();
                let model = SyntaxModel::parse(&text).expect("parse produces a tree");
                (model, text)
            },
            |(model, text)| black_box(RenderTree::build(&model, &text)),
            BatchSize::PerIteration,
        );
    });
    group.finish();
}

criterion_group!(benches, bench_build_ir_10kb);
criterion_main!(benches);
