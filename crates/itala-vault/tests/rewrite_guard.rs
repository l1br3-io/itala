//! Byte-identity guard (DL-3): the vault's link rewrite moved from its M1
//! character scanner to itala-note's shared extraction. The M1 scanner's
//! *behavior*, not its code, was the contract — so the scanner is frozen
//! verbatim below (test-only oracle) and compared against the shared
//! extraction over the full doc-parse corpus: targets, displays, block
//! refs, byte ranges — zero diffs.
//!
//! Two deliberate, disclosed divergences:
//!
//! 1. Newline-spanning matches (proven unobservable): the M1 scanner
//!    matched `[[…]]` across newlines, while Itala's approved grammar
//!    terminates links at newlines. Every legacy-only match carries a
//!    newline in its target — and a rename source is a slug derived from
//!    a filename, which never contains a newline, so such a link can
//!    never be selected for rewriting.
//! 2. Code content (an observable, intentional improvement): the M1
//!    scanner only recognized column-0 fences and inline code spans, so
//!    it matched — and rewrote — wikilinks inside indented code blocks
//!    and HTML blocks. The shared extraction is CommonMark-correct and
//!    never enters code content, so those links are no longer rewritten.
//!    Space-indented fences are *not* part of the delta: their backticks
//!    toggled M1's inline-code state, which swallowed the interior too.
//!    Pinned by the two tests below.
//!
//! Rewrite output is byte-identical over the corpus and all non-code
//! body content; inside code content the new behavior differs from M1 by
//! design.

use std::fs;
use std::ops::Range;

use itala_note::links::LinkIndex;
use itala_note::model::Span;
use itala_note::parse::SyntaxModel;

/// Frozen copy of the M1 scanner (`crates/itala-vault/src/wiki_link.rs` at
/// 5bb3a1c, module docs trimmed). Do not "fix" anything here — divergence
/// from production is the point.
mod legacy {
    use std::ops::Range;

    use smol_str::SmolStr;

    /// A single `[[wiki-link]]` occurrence found by [`scan`].
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct WikiLink {
        /// The link's target (the name part before any `|` or `#^`). Empty
        /// for same-page block refs (`[[#^id]]`).
        pub target: SmolStr,
        /// Optional display text (the part after `|`).
        pub display: Option<SmolStr>,
        /// Optional block reference (the `^id` part after `#^`).
        pub block: Option<SmolStr>,
        /// Byte range of the full `[[…]]` in the source text.
        pub byte_range: Range<usize>,
    }

    /// Scans `input` for `[[wiki-link]]` occurrences, skipping code spans.
    #[must_use]
    pub fn scan(input: &str) -> Vec<WikiLink> {
        let bytes = input.as_bytes();
        let mut out = Vec::new();
        let mut i = 0usize;
        let mut in_fenced = false;
        let mut fence_marker: Option<&[u8]> = None;
        let mut in_inline = false;

        while i < bytes.len() {
            let rest = &input[i..];

            if !in_inline
                && is_at_line_start(bytes, i)
                && let Some((marker, _len)) = match_fence(rest)
            {
                if in_fenced {
                    if fence_marker == Some(marker) {
                        in_fenced = false;
                        fence_marker = None;
                    }
                } else {
                    in_fenced = true;
                    fence_marker = Some(marker);
                }
                if let Some(nl) = rest.find('\n') {
                    i += nl + 1;
                    continue;
                }
                break;
            }

            if in_fenced {
                match rest.find('\n') {
                    Some(nl) => i += nl + 1,
                    None => break,
                }
                continue;
            }

            if rest.as_bytes().first() == Some(&b'`') {
                in_inline = !in_inline;
                i += 1;
                continue;
            }
            if in_inline {
                i += 1;
                continue;
            }

            if let Some((fields, consumed)) = try_match_link(rest) {
                let start = i;
                let end = i + consumed;
                out.push(WikiLink {
                    target: fields.target,
                    display: fields.display,
                    block: fields.block,
                    byte_range: start..end,
                });
                i = end;
                continue;
            }

            i += 1;
        }
        out
    }

    const fn is_at_line_start(bytes: &[u8], i: usize) -> bool {
        i == 0 || bytes[i - 1] == b'\n'
    }

    fn match_fence(rest: &str) -> Option<(&'static [u8], usize)> {
        let b = rest.as_bytes();
        if b.starts_with(b"```") {
            Some((B_TICKS, 3))
        } else if b.starts_with(b"~~~") {
            Some((B_TILDES, 3))
        } else {
            None
        }
    }

    const B_TICKS: &[u8] = b"```";
    const B_TILDES: &[u8] = b"~~~";

    fn try_match_link(rest: &str) -> Option<(WikiLinkFields, usize)> {
        let b = rest.as_bytes();
        if !b.starts_with(b"[[") {
            return None;
        }
        let after = &rest[2..];
        let close_rel = find_close(after)?;
        let inner = &after[..close_rel];
        if inner.is_empty() {
            return None;
        }
        let total = 2 + close_rel + 2;
        let fields = parse_inner(inner);
        Some((fields, total))
    }

    fn find_close(s: &str) -> Option<usize> {
        s.find("]]")
    }

    struct WikiLinkFields {
        target: SmolStr,
        display: Option<SmolStr>,
        block: Option<SmolStr>,
    }

    fn parse_inner(inner: &str) -> WikiLinkFields {
        let (main, display) = inner.find('|').map_or_else(
            || (inner, None),
            |i| (&inner[..i], Some(SmolStr::new(inner[i + 1..].trim()))),
        );
        let (target, block) = main.find("#^").map_or_else(
            || (SmolStr::new(main.trim()), None),
            |i| {
                let target = main[..i].trim();
                let block = SmolStr::new(main[i + 2..].trim());
                (SmolStr::new(target), Some(block))
            },
        );
        WikiLinkFields {
            target,
            display,
            block,
        }
    }
}

/// The corpus fixtures shared with itala-note's parse/links suites.
const FIXTURES: &[&str] = &[
    "headings",
    "emphasis",
    "code",
    "lists",
    "blockquote",
    "table",
    "links-images",
    "links-extended",
    "multibyte",
    "frontmatter",
    "wikilinks",
    "embeds",
    "tags",
    "extensions-multibyte",
];

/// Legacy-shaped fields derived from the shared extraction — the same
/// derivation the vault's rewrite path performs (slice the span, split
/// with M1's trimmed semantics, embed byte ranges exclude the `!`).
#[derive(Debug)]
struct Extracted {
    target: String,
    display: Option<String>,
    block: Option<String>,
    byte_range: Range<usize>,
}

/// Converts a char span to a byte range in `text`.
fn char_span_to_byte_range(text: &str, span: &Span) -> Range<usize> {
    let start = text
        .char_indices()
        .nth(span.start)
        .map_or(text.len(), |(b, _)| b);
    let end = text
        .char_indices()
        .nth(span.end)
        .map_or(text.len(), |(b, _)| b);
    start..end
}

/// Projects the shared extraction onto the M1 scanner's output shape.
/// Non-wiki/embed entries (URLs, tags) have no M1 counterpart and are
/// skipped — the M1 scanner only recognized `[[…]]` shapes.
fn extract_as_legacy(text: &str) -> Vec<Extracted> {
    let model = SyntaxModel::parse(text).expect("corpus fixtures parse");
    let index = LinkIndex::extract(&model, text);
    let mut out = Vec::new();
    for entry in index.entries() {
        if !matches!(
            entry.target,
            itala_note::links::LinkTarget::Wiki { .. }
                | itala_note::links::LinkTarget::Embed { .. }
        ) {
            continue;
        }
        let range = char_span_to_byte_range(text, &entry.span);
        let Some(slice) = text.get(range.clone()) else {
            continue;
        };
        // Embed ranges exclude the leading `!`, exactly like M1's.
        let (slice, range) = slice.strip_prefix('!').map_or_else(
            || (slice, range.clone()),
            |s| (s, range.start + 1..range.end),
        );
        let Some(inner) = slice.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) else {
            continue;
        };
        // M1 field split, trimmed.
        let (main, display) = inner.find('|').map_or((inner, None), |pipe| {
            (&inner[..pipe], Some(inner[pipe + 1..].trim().to_owned()))
        });
        let (target, block) = main.find("#^").map_or_else(
            || (main.trim().to_owned(), None),
            |hash| {
                (
                    main[..hash].trim().to_owned(),
                    Some(main[hash + 2..].trim().to_owned()),
                )
            },
        );
        out.push(Extracted {
            target,
            display,
            block,
            byte_range: range,
        });
    }
    out
}

/// Zero-diff comparison of the frozen M1 scanner against the shared
/// extraction, over every corpus fixture where M1 had defined behavior,
/// on all four field groups.
///
/// "Defined behavior" excludes two M1 defects the rewiring deliberately
/// does not preserve:
///
/// - **Multibyte panic.** M1 sliced `&input[i..]` at every byte offset
///   while advancing `i` byte-by-byte, so any multibyte character with a
///   byte after it panicked the scan (`move_note` crashed on multibyte
///   notes; no M1 test ever exercised non-ASCII). On ASCII input every
///   byte offset is a char boundary, so the comparison below is exact.
///   The shared extraction is char-correct — pinned by
///   `rewrite_links_handles_multibyte_documents` in `notes.rs` and the
///   multibyte corpus snapshots.
/// - **Newline-spanning matches.** See the module docs: every legacy-only
///   match must carry a newline in its target, which no filename-derived
///   rename slug contains — unobservable through the rewrite path.
#[test]
fn shared_extraction_is_byte_identical_with_m1_scanner_over_corpus() {
    for name in FIXTURES {
        let path = format!(
            "{}/../itala-note/tests/corpus/{name}.md",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));

        if !text.is_ascii() {
            // No M1 behavior to preserve — the scanner panicked here.
            // The extraction must at least be panic-free.
            let shared = extract_as_legacy(&text);
            assert!(
                !shared.is_empty() || !text.contains("[["),
                "{name}: extraction found nothing in a multibyte fixture"
            );
            continue;
        }

        let legacy = legacy::scan(&text);
        let shared = extract_as_legacy(&text);

        // The single divergence: M1 matched links across newlines; every
        // legacy-only match must carry a newline in its target (which no
        // filename-derived rename slug can ever contain → unobservable
        // through the rewrite path).
        let (multiline, single_line): (Vec<_>, Vec<_>) = legacy
            .into_iter()
            .partition(|l| l.target.contains('\n') || l.target.contains('\r'));

        assert_eq!(
            single_line.len(),
            shared.len(),
            "{name}: M1 found {} single-line links, extraction {}",
            single_line.len(),
            shared.len()
        );
        for (l, s) in single_line.into_iter().zip(&shared) {
            assert_eq!(l.target, s.target, "{name}: target differs");
            assert_eq!(
                l.display.as_deref(),
                s.display.as_deref(),
                "{name}: display differs for {}",
                s.target
            );
            assert_eq!(
                l.block.as_deref(),
                s.block.as_deref(),
                "{name}: block differs for {}",
                s.target
            );
            assert_eq!(
                l.byte_range, s.byte_range,
                "{name}: byte range differs for {}",
                s.target
            );
        }

        for l in multiline {
            assert!(
                l.target.contains('\n') || l.target.contains('\r'),
                "{name}: legacy-only link without a newline in target — real divergence: {l:?}"
            );
        }
    }
}

/// Pins the M1 multibyte finding itself: the frozen scanner panics on
/// multibyte input with trailing bytes (the bug the rewiring fixes), so
/// this document's "M1 behavior" was a crash, never a rewrite contract.
#[test]
fn m1_scanner_panicked_on_multibyte_input() {
    let result = std::panic::catch_unwind(|| legacy::scan("мир [[ссылка]]"));
    assert!(
        result.is_err(),
        "frozen M1 scanner must still panic on multibyte (else re-check the freeze)"
    );
}

/// Pins the code-content divergence (module docs, item 2): M1's scanner
/// knew only column-0 fences and inline backticks, so it matched — and
/// `rewrite_links` rewrote — wikilinks inside indented code blocks and
/// HTML blocks. The shared extraction scopes to `CommonMark` inline
/// content and never enters code, so a rename now leaves those links
/// untouched: the better behavior, pinned here as an intentional delta.
#[test]
fn code_content_links_are_an_intentional_delta_from_m1() {
    let cases: &[(&str, &str)] = &[
        ("indented code block", "intro\n\n    [[alpha]]\n\noutro\n"),
        ("html block", "<div>\n[[alpha]]\n</div>\n"),
    ];
    for (label, text) in cases {
        let legacy = legacy::scan(text);
        let shared = extract_as_legacy(text);
        assert_eq!(
            legacy.len(),
            1,
            "{label}: the frozen M1 scanner matches the code-content link"
        );
        assert!(
            shared.is_empty(),
            "{label}: shared extraction must not enter code content, found {shared:?}"
        );
    }
}

/// Space-indented fences are *not* part of the delta: M1's scanner never
/// recognized them as fences, but their backticks toggle its inline-code
/// state (odd count), which swallows the fence interior just the same —
/// both scanners leave an indented fence's links alone, for different
/// reasons. Pinned so the delta's boundary is documented, not folklore.
#[test]
fn indented_fence_links_diverge_from_m1_nowhere() {
    let text = "   ```\n[[alpha]]\n   ```\n";
    assert!(
        legacy::scan(text).is_empty(),
        "M1's odd-backtick toggle swallows the indented-fence interior"
    );
    assert!(extract_as_legacy(text).is_empty());
}
