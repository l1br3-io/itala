//! doc-links tests (M2): [`LinkIndex`] extraction over the doc-parse corpus
//! plus link-specific fixtures, and the resolution seam (DL-2).

use std::fs;

use itala_note::links::{LinkIndex, LinkTarget};
use itala_note::model::Span;
use itala_note::parse::SyntaxModel;

/// Every corpus fixture (shared with `tests/parse.rs`), plus the DL-1
/// link-specific additions (`links-extended`).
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

fn corpus(name: &str) -> String {
    let path = format!("tests/corpus/{name}.md");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

fn extract_corpus(name: &str) -> (String, LinkIndex) {
    let text = corpus(name);
    let model = SyntaxModel::parse(&text).expect("parse must produce a tree");
    (text.clone(), LinkIndex::extract(&model, &text))
}

/// Slices `text` by char offsets, mirroring the model's coordinate system.
fn char_slice(text: &str, span: &Span) -> String {
    text.chars().skip(span.start).take(span.len()).collect()
}

/// One [`LinkIndex`] snapshot per fixture — the extraction contract over
/// the whole corpus, reviewed like the parse snapshots.
#[test]
fn corpus_link_snapshots() {
    for &name in FIXTURES {
        let (_, index) = extract_corpus(name);
        insta::assert_yaml_snapshot!(name, index);
    }
}

/// Wikilink variants map to `Wiki { note, anchor }` with verbatim parts;
/// block anchors keep their `^` (lossless, shared rules with doc-parse).
#[test]
fn wikilink_extraction_maps_note_and_anchor() {
    let (_, index) = extract_corpus("wikilinks");
    let wiki: Vec<_> = index
        .entries()
        .iter()
        .filter_map(|e| match &e.target {
            LinkTarget::Wiki { note, anchor } => Some((note.as_str(), anchor.as_deref())),
            _ => None,
        })
        .collect();

    assert_eq!(
        wiki,
        vec![
            ("Note", None),
            ("Note", None), // display form — display is recoverable from the span
            ("Note", Some("Section Title")),
            ("Note", Some("^block-id")),
            ("", Some("local anchor")), // same-note anchor
        ]
    );
}

/// Embed targets split into note + anchor at the first `#` (block anchors
/// keep `^`); a `|display` suffix is dropped from the target (mirrors the
/// wikilink split; the display stays recoverable from the span).
#[test]
fn embed_extraction_splits_anchor_and_drops_display() {
    let (text, index) = extract_corpus("embeds");
    let embeds: Vec<(String, &str, Option<&str>)> = index
        .entries()
        .iter()
        .filter_map(|e| match &e.target {
            LinkTarget::Embed { note, anchor } => {
                let slice = char_slice(&text, &e.span);
                Some((slice, note.as_str(), anchor.as_deref()))
            }
            _ => None,
        })
        .collect();
    let expected = [
        ("![[Note.png]]", "Note.png", None),
        ("![[Note#Section]]", "Note", Some("Section")),
        ("![[media/video.mp4]]", "media/video.mp4", None),
    ];
    assert_eq!(embeds.len(), expected.len());
    for ((slice, note, anchor), (want_slice, want_note, want_anchor)) in embeds.iter().zip(expected)
    {
        assert_eq!(slice, want_slice);
        assert_eq!(*note, want_note);
        assert_eq!(*anchor, want_anchor);
    }

    // The `|caption text` display in links-extended is dropped from `note`.
    let (_, extended) = extract_corpus("links-extended");
    let with_display = extended
        .entries()
        .iter()
        .filter(|e| matches!(&e.target, LinkTarget::Embed { note, .. } if note == "Note.png"))
        .count();
    assert_eq!(with_display, 1, "exactly one Note.png embed");
}

/// The embed-vs-wikilink decision (spec open question): an embed stays an
/// embed regardless of its target's extension — `![[x]]` is transclusion,
/// not file-type dispatch (mirrors Obsidian's observable behavior), while
/// `[[x]]` stays a wikilink for every extension. Classification by
/// extension is the resolver's job, not extraction's.
#[test]
fn embeds_remain_embeds_regardless_of_target_extension() {
    let text = "A ![[Note.md]] B ![[image.png]] C ![[media/clip.mp4]] D [[plain.md]] E";
    let model = SyntaxModel::parse(text).expect("parse must produce a tree");
    let index = LinkIndex::extract(&model, text);
    let kinds: Vec<&str> = index
        .entries()
        .iter()
        .map(|e| match &e.target {
            LinkTarget::Embed { .. } => "embed",
            LinkTarget::Wiki { .. } => "wiki",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, vec!["embed", "embed", "embed", "wiki"]);
}

/// Tags are extracted without their leading `#` (the `#` is delimiter
/// syntax, like `[[`/`]]`; the raw text stays recoverable from the span).
#[test]
fn tags_are_extracted_without_leading_hash() {
    let (_, index) = extract_corpus("tags");
    let tags: Vec<_> = index
        .entries()
        .iter()
        .filter_map(|e| match &e.target {
            LinkTarget::Tag(name) => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        tags,
        vec![
            "inbox",
            "project/active",
            "中文标签",
            "tag_with_underscore",
            "tag-with-dash",
        ]
    );
}

/// Standard md-link destinations are extracted verbatim (no url crate):
/// inline (title dropped), angle-bracketed, autolinks (URI + mailto), and
/// image destinations (absolute and relative — classification is the
/// resolver's job).
#[test]
fn md_link_destinations_are_extracted_verbatim() {
    let (_, index) = extract_corpus("links-extended");
    let urls: Vec<&str> = index
        .entries()
        .iter()
        .filter_map(|e| match &e.target {
            LinkTarget::Url(url) => Some(url.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        urls,
        vec![
            "https://example.com/titled",
            "https://example.com/a b",
            "https://example.com/auto",
            "mailto:someone@example.com",
            "https://example.com/logo.png",
            "image.png",
        ]
    );
    // …and the base corpus's inline/autolink pair round out the forms.
    let (_, images) = extract_corpus("links-images");
    let urls: Vec<&str> = images
        .entries()
        .iter()
        .filter_map(|e| match &e.target {
            LinkTarget::Url(url) => Some(url.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        urls,
        vec![
            "https://example.com/page",
            "https://example.com/auto",
            "image.png"
        ]
    );
}

/// Reference links carry no destination in-node (definitions live
/// elsewhere) and empty destinations resolve to nothing — neither yields a
/// `Url` entry.
#[test]
fn reference_links_and_empty_destinations_yield_no_entry() {
    let (_, index) = extract_corpus("links-extended");
    let has = |needle: &str| {
        index
            .entries()
            .iter()
            .any(|e| matches!(&e.target, LinkTarget::Url(u) if u.as_str() == needle))
    };
    // `[reference link][ref]` and `[nothing]()` produce no entries.
    assert!(
        index
            .entries()
            .iter()
            .filter(|e| matches!(&e.target, LinkTarget::Url(_)))
            .count()
            == 6,
        "exactly the six destinations asserted above"
    );
    assert!(!has(""));
}

/// Scope exclusions, shared with the doc-parse corpus: every link form
/// inside a code span — wikilink, embed, tag, md link — is not extracted.
#[test]
fn code_spans_exclude_every_link_form() {
    let text = "`[[Wiki]]` and `![[Em.png]]` and `#tag` and `[a](https://x)` stay inert.";
    let model = SyntaxModel::parse(text).expect("parse must produce a tree");
    let index = LinkIndex::extract(&model, text);
    assert!(
        index.entries().is_empty(),
        "code spans must exclude every link form, got {:?}",
        index.entries()
    );
}

/// Every entry's span slices back to its exact source text (span validity
/// across the corpus, including multibyte + frontmatter-shifted fixtures).
#[test]
fn every_entry_span_slices_back_to_source() {
    for name in FIXTURES {
        let (text, index) = extract_corpus(name);
        for entry in index.entries() {
            let sliced = char_slice(&text, &entry.span);
            assert!(
                !sliced.is_empty(),
                "{name}: entry {entry:?} sliced to empty text"
            );
            match &entry.target {
                LinkTarget::Wiki { .. } => {
                    assert!(
                        sliced.starts_with("[[") && sliced.ends_with("]]"),
                        "{name}: wiki span slice was {sliced:?}"
                    );
                }
                LinkTarget::Embed { .. } => {
                    assert!(
                        sliced.starts_with("![[") && sliced.ends_with("]]"),
                        "{name}: embed span slice was {sliced:?}"
                    );
                }
                LinkTarget::Tag(tag) => {
                    assert_eq!(sliced, format!("#{tag}"), "{name}: tag slice mismatch");
                }
                LinkTarget::Url(_) => {
                    assert!(
                        sliced.starts_with('[')
                            || sliced.starts_with('!')
                            || sliced.starts_with('<'),
                        "{name}: url span slice was {sliced:?}"
                    );
                }
                _ => {}
            }
        }
    }
}

/// Generated documents with planted extension links: extraction recovers
/// exactly the planted set — count, note, and anchor — no more, no less.
mod proptest_links {
    use super::*;
    use proptest::prelude::*;
    use std::fmt::Write as _;

    /// A wikilink-name character: alphanumeric (Unicode) or `_`/`-`, and
    /// never a delimiter/whitespace character that would split the link.
    fn name_char() -> impl Strategy<Value = char> {
        any::<char>().prop_filter("wikilink-name char", |&c| {
            (c.is_alphanumeric() || matches!(c, '_' | '-'))
                && !matches!(c, '#' | '|' | '[' | ']' | '\n' | '\r')
        })
    }

    fn name_strategy() -> impl Strategy<Value = String> {
        prop::collection::vec(name_char(), 1..=12).prop_map(|cs| cs.into_iter().collect())
    }

    fn anchor_strategy() -> impl Strategy<Value = Option<String>> {
        prop::option::of(name_strategy().prop_map(|n| format!("^{n}")))
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]
        #[test]
        fn planted_wikilinks_and_embeds_are_recovered_exactly(
            links in prop::collection::vec((name_strategy(), anchor_strategy(), prop::option::of(name_strategy())), 0..=8),
            trailing in prop::bool::ANY,
        ) {
            let mut text = String::from("# Doc\n\n");
            let mut planted = Vec::new();
            for (note, anchor, display) in &links {
                let anchor_part = anchor.as_ref().map_or(String::new(), |a| format!("#{a}"));
                let display_part = display.as_ref().map_or(String::new(), |d| format!("|{d}"));
                // One planted entry per link; each yields a wiki + an embed.
                write!(text, "[[{note}{anchor_part}{display_part}]] ").expect("String writes");
                write!(text, "![[{note}{anchor_part}]] ").expect("String writes");
                planted.push((note.clone(), anchor.clone()));
            }
            if trailing {
                text.push_str("plain tail with no links");
            }

            let model = SyntaxModel::parse(&text).expect("parse must produce a tree");
            let index = LinkIndex::extract(&model, &text);

            let found: Vec<_> = index.entries().iter().filter_map(|e| match &e.target {
                LinkTarget::Wiki { note, anchor } => Some(("wiki", note.to_string(), anchor.as_deref().map(str::to_string))),
                LinkTarget::Embed { note, anchor } => Some(("embed", note.to_string(), anchor.as_deref().map(str::to_string))),
                _ => None,
            }).collect();
            prop_assert_eq!(found.len(), planted.len() * 2, "exactly the planted links");
            for (i, (note, anchor)) in planted.iter().enumerate() {
                prop_assert_eq!(&found[i * 2], &("wiki", note.clone(), anchor.clone()));
                prop_assert_eq!(&found[i * 2 + 1], &("embed", note.clone(), anchor.clone()));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// DL-2: resolution seam — LinkResolver proven by a tempdir fixture vault
// ---------------------------------------------------------------------------

mod resolution_seam {
    use super::*;
    use itala_kernel::vfs_types::VfsPath;
    use itala_note::links::{LinkResolver, Resolution};

    /// Minimal vault-side resolver over a real tempdir — the seam's
    /// reference implementor, test-only.
    ///
    /// Resolution policy (deliberately simple; the seam is the contract,
    /// not this policy): extensionless targets resolve note-first
    /// (`.md`, then `.markdown`), attachment targets carry their extension
    /// verbatim; URLs are external; tags are not path-shaped and have no
    /// backing file, so they report [`Resolution::Missing`].
    struct FixtureVault {
        root: std::path::PathBuf,
    }

    impl FixtureVault {
        /// Creates the vault plus a note, an attachment, and a nested
        /// attachment on disk.
        fn new() -> (tempfile::TempDir, Self) {
            let tmp = tempfile::tempdir().expect("tempdir");
            let root = tmp.path().to_path_buf();
            std::fs::write(root.join("Note.md"), "the target note\n").expect("write note");
            std::fs::write(root.join("logo.png"), b"\x89PNG-not-really").expect("write png");
            std::fs::create_dir_all(root.join("media")).expect("mkdir media");
            std::fs::write(root.join("media/clip.mp4"), b"clip").expect("write clip");
            (tmp, Self { root })
        }
    }

    impl LinkResolver for FixtureVault {
        fn resolve(&self, target: &LinkTarget) -> Resolution {
            match target {
                LinkTarget::Url(_) => Resolution::External,
                LinkTarget::Wiki { note, .. } | LinkTarget::Embed { note, .. } => {
                    // VfsPath::new rejects traversal (`..`) outright; the
                    // is_file check then requires a real file under root.
                    let candidates = [
                        format!("{note}.md"),
                        format!("{note}.markdown"),
                        note.to_string(),
                    ];
                    candidates
                        .iter()
                        .find_map(|candidate| {
                            let path = VfsPath::new(candidate).ok()?;
                            self.root.join(candidate).is_file().then_some(path)
                        })
                        .map_or(Resolution::Missing, Resolution::Note)
                }
                // Tags (no backing file) and future target kinds
                // (non_exhaustive) default to missing in this fixture.
                _ => Resolution::Missing,
            }
        }
    }

    fn wiki(note: &str, anchor: Option<&str>) -> LinkTarget {
        LinkTarget::Wiki {
            note: note.into(),
            anchor: anchor.map(Into::into),
        }
    }

    fn embed(note: &str) -> LinkTarget {
        LinkTarget::Embed {
            note: note.into(),
            anchor: None,
        }
    }

    fn note_path(relative: &str) -> Resolution {
        Resolution::Note(VfsPath::new(relative).expect("fixture paths are vault-relative"))
    }

    #[test]
    fn fixture_vault_resolves_every_target_kind_against_real_files() {
        let (_tmp, vault) = FixtureVault::new();

        // Wiki targets resolve note-first; anchors are ignored (resolution
        // is note-level — heading/block checks happen downstream).
        assert_eq!(vault.resolve(&wiki("Note", None)), note_path("Note.md"));
        assert_eq!(
            vault.resolve(&wiki("Note", Some("^block-id"))),
            note_path("Note.md")
        );

        // Embeds resolve to their file — note or attachment (extension
        // stays visible in the path; classifying is the consumer's job).
        assert_eq!(vault.resolve(&embed("logo.png")), note_path("logo.png"));
        assert_eq!(
            vault.resolve(&embed("media/clip.mp4")),
            note_path("media/clip.mp4")
        );

        // Unknown notes are missing, not an error.
        assert_eq!(vault.resolve(&wiki("Gone", None)), Resolution::Missing);

        // URLs are external — never vault-resolved.
        assert_eq!(
            vault.resolve(&LinkTarget::Url("https://example.com/x".into())),
            Resolution::External
        );

        // Tags are not path-shaped: no backing file, so Missing.
        assert_eq!(
            vault.resolve(&LinkTarget::Tag("inbox".into())),
            Resolution::Missing
        );
    }

    #[test]
    fn fixture_vault_rejects_traversal_targets_as_missing() {
        let (_tmp, vault) = FixtureVault::new();
        // A wiki target cannot smuggle a path escape past the seam: the
        // resolver's validated paths keep it inside the vault root.
        assert_eq!(vault.resolve(&wiki("../Note", None)), Resolution::Missing);
    }
}
