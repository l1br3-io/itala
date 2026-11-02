//! Render budget benches for doc-render (SPEC-doc-render.md), targeting
//! CI-class hardware:
//!
//! - build the IR for a 10 KB note: **< 5 ms**
//! - rebase a decoration set on a 1-char edit: **< 1 ms**
//!
//! Run with `cargo bench -p itala-note`. Setup (the parse) runs outside the
//! measured routine via `iter_batched`; only the IR build is measured.

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use itala_note::model::{DocumentDelta, Edit, Revision, Span};
use itala_note::parse::SyntaxModel;
use itala_note::render::{Decoration, DecorationKind, DecorationSet, RenderTree};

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

fn bench_rebase_1char(c: &mut Criterion) {
    let mut group = c.benchmark_group("budget/render_rebase_1char");
    group.bench_function("rebase", |b| {
        b.iter_batched(
            || {
                // ~165 decorations over the 10 KB note, one per 64 chars.
                let n = ten_kb_note().chars().count();
                let decorations: Vec<Decoration> = (0..n)
                    .step_by(64)
                    .map(|i| Decoration {
                        span: Span::new(i, (i + 16).min(n)).expect("benches build valid spans"),
                        kind: DecorationKind::Underline,
                        payload: "p".into(),
                    })
                    .collect();
                let set = DecorationSet::new(decorations, n).expect("in-bounds by construction");
                let mid = n / 2;
                let delta = DocumentDelta::new(
                    Revision {
                        num: 0,
                        checksum: [0; 32],
                    },
                    vec![Edit {
                        span: Span::new(mid, mid).expect("benches build valid spans"),
                        text: "x".into(),
                    }],
                )
                .expect("valid batch");
                (set, delta)
            },
            |(set, delta)| black_box(set.rebase(&delta).expect("in-bounds delta")),
            BatchSize::PerIteration,
        );
    });
    group.finish();
}

criterion_group!(benches, bench_build_ir_10kb, bench_rebase_1char);
criterion_main!(benches);
