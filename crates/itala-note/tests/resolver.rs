//! graph-resolver tests (GR-2): the layered resolution matrix over fixture
//! censuses — each layer in isolation, both `Ambiguous` shapes, layer
//! priority, and the seam conventions (`Url → External`, `Tag → Missing`,
//! embeds ≡ wikilinks, note-level anchors).

use itala_kernel::NoteId;
use itala_kernel::vfs_types::VfsPath;
use itala_note::links::{LinkResolver, LinkTarget, Resolution};
use itala_note::resolver::NoteCensus;

/// Distinct, valid fixture ULIDs (Crockford base32, 26 chars).
const A: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
const B: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAW";
const C: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAX";
const D: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAY";
const E: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAZ";
const F: &str = "01ARZ3NDEKTSV4RRFFQ69G5FB1";

fn nid(s: &str) -> NoteId {
    s.parse().expect("fixture ULIDs are valid")
}

fn path(s: &str) -> VfsPath {
    VfsPath::new(s).expect("fixture paths are vault-relative")
}

fn wiki(note: &str) -> LinkTarget {
    LinkTarget::Wiki {
        note: note.into(),
        anchor: None,
    }
}

fn embed(note: &str) -> LinkTarget {
    LinkTarget::Embed {
        note: note.into(),
        anchor: None,
    }
}

fn note_res(s: &str) -> Resolution {
    Resolution::Note(path(s))
}

fn ambiguous(paths: &[&str]) -> Resolution {
    Resolution::Ambiguous {
        candidates: paths.iter().map(|p| path(p)).collect(),
    }
}

/// The standard fixture census: one note per interesting shape — plain
/// note, nested note, `.markdown` extension, a slug colliding across
/// folders, a stem colliding across folders, a path-layer extension
/// collision, non-conforming (ULID-less) names, and a lowercase `shared`
/// slug under an uppercase `Shared` stem collision.
fn census() -> NoteCensus {
    let notes = vec![
        (nid(A), path(&format!("Notes/mornings-{A}.md"))),
        (nid(B), path(&format!("Notes/projects/tuesday-{B}.md"))),
        (nid(C), path(&format!("Journal/tuesday-{C}.markdown"))),
        (nid(D), path(&format!("Notes/report-{D}.md"))),
        (nid(D), path(&format!("Archive/report-{D}.md"))),
        (nid(E), path(&format!("flat-{E}.md"))),
        (nid(E), path(&format!("flat-{E}.markdown"))),
        (nid(F), path("Notes/Shared.md")),
        (nid(F), path("Archive/Shared.md")),
        (nid(F), path(&format!("Notes/shared-{F}.md"))),
    ];
    NoteCensus::from_notes(notes.iter().map(|(id, p)| (*id, p)))
}

/// The whole layer matrix: every layer in isolation, every extension form,
/// directory-bearing targets, both `Ambiguous` shapes, and the
/// case-sensitive policy.
#[test]
fn layer_matrix() {
    let c = census();
    let cases: Vec<(String, Resolution)> = vec![
        // Path layer — verbatim, `.md`-appended, `.markdown`-appended.
        (
            format!("Notes/mornings-{A}.md"),
            note_res(&format!("Notes/mornings-{A}.md")),
        ),
        (
            format!("Notes/mornings-{A}"),
            note_res(&format!("Notes/mornings-{A}.md")),
        ),
        (
            format!("Journal/tuesday-{C}"),
            note_res(&format!("Journal/tuesday-{C}.markdown")),
        ),
        // Exact path wins even though `tuesday`'s slug is ambiguous.
        (
            format!("Notes/projects/tuesday-{B}.md"),
            note_res(&format!("Notes/projects/tuesday-{B}.md")),
        ),
        // Path-layer ambiguity: both extension forms exist.
        (
            format!("flat-{E}"),
            ambiguous(&[&format!("flat-{E}.md"), &format!("flat-{E}.markdown")]),
        ),
        // A directory-bearing target that hits nothing anywhere is Missing.
        (format!("Nope/mornings-{A}"), Resolution::Missing),
        // Stem layer — full filename stem, directory-free.
        (
            format!("mornings-{A}"),
            note_res(&format!("Notes/mornings-{A}.md")),
        ),
        // Hand-collided stems across folders.
        (
            format!("report-{D}"),
            ambiguous(&[
                &format!("Notes/report-{D}.md"),
                &format!("Archive/report-{D}.md"),
            ]),
        ),
        // Ambiguous stem never falls through to the slug layer, even
        // though the lowercase slug `shared` resolves uniquely.
        (
            "Shared".to_string(),
            ambiguous(&["Notes/Shared.md", "Archive/Shared.md"]),
        ),
        // Slug layer — the `<slug>` prefix of the naming convention.
        (
            "mornings".to_string(),
            note_res(&format!("Notes/mornings-{A}.md")),
        ),
        // Duplicate slugs across folders.
        (
            "tuesday".to_string(),
            ambiguous(&[
                &format!("Notes/projects/tuesday-{B}.md"),
                &format!("Journal/tuesday-{C}.markdown"),
            ]),
        ),
        (
            "shared".to_string(),
            note_res(&format!("Notes/shared-{F}.md")),
        ),
        // Case-sensitive on every platform: typo'd case is a non-match.
        ("Mornings".to_string(), Resolution::Missing),
        ("nosuch".to_string(), Resolution::Missing),
        // Empty targets (same-note anchors carry `note: ""`) match nothing.
        (String::new(), Resolution::Missing),
    ];
    for (target, expected) in cases {
        assert_eq!(c.resolve(&wiki(&target)), expected, "target {target:?}");
    }
}

/// Embeds resolve identically to wikilinks (transclusion is not file-type
/// dispatch); attachments are not in the M3 census and resolve `Missing`.
#[test]
fn embeds_resolve_identically_to_wikilinks() {
    let c = census();
    assert_eq!(
        c.resolve(&embed("mornings")),
        note_res(&format!("Notes/mornings-{A}.md"))
    );
    // Attachment-shaped targets have no census entry (notes only in M3).
    assert_eq!(c.resolve(&embed("logo.png")), Resolution::Missing);
    assert_eq!(c.resolve(&wiki("logo.png")), Resolution::Missing);
}

/// Anchors stay note-level (the M2 convention): heading and block anchors
/// never change the note a target resolves to.
#[test]
fn anchors_are_ignored_at_note_level() {
    let c = census();
    for anchor in ["Intro heading", "^block-id"] {
        let target = LinkTarget::Wiki {
            note: "mornings".into(),
            anchor: Some(anchor.into()),
        };
        assert_eq!(
            c.resolve(&target),
            note_res(&format!("Notes/mornings-{A}.md"))
        );
    }
}

/// Seam conventions, pinned: URLs are external (never vault-resolved);
/// tags have no backing file and resolve `Missing`.
#[test]
fn url_and_tag_conventions_hold() {
    let c = census();
    assert_eq!(
        c.resolve(&LinkTarget::Url("https://example.com/x".into())),
        Resolution::External
    );
    assert_eq!(
        c.resolve(&LinkTarget::Url("image.png".into())),
        Resolution::External
    );
    assert_eq!(
        c.resolve(&LinkTarget::Tag("inbox".into())),
        Resolution::Missing
    );
}

/// Hostile targets are plain non-matches: traversal-shaped strings are
/// rejected by path validation (not errors), and link delimiters that
/// never appear inside an extracted note part simply match nothing.
#[test]
fn hostile_targets_are_plain_non_matches() {
    let c = census();
    for target in [
        "../mornings",
        "Notes/../../mornings",
        "a/../b",
        "#",
        "|",
        "a#b",
        "a|b",
        " ",
        "mornings/",
    ] {
        assert_eq!(
            c.resolve(&wiki(target)),
            Resolution::Missing,
            "target {target:?}"
        );
    }
}

/// `note_id_for` joins resolved paths back to their note ids — and only
/// census paths join.
#[test]
fn note_id_for_joins_paths_to_ids() {
    let c = census();
    assert_eq!(
        c.note_id_for(&path(&format!("Notes/mornings-{A}.md"))),
        Some(nid(A))
    );
    assert_eq!(
        c.note_id_for(&path(&format!("Journal/tuesday-{C}.markdown"))),
        Some(nid(C))
    );
    assert_eq!(c.note_id_for(&path("Notes/Gone.md")), None);
}

/// Building the census from a duplicated input stream is idempotent:
/// ambiguity sets never contain repeated candidates.
#[test]
fn duplicate_census_entries_are_idempotent() {
    let notes = vec![
        (nid(D), path(&format!("Notes/report-{D}.md"))),
        (nid(D), path(&format!("Archive/report-{D}.md"))),
    ];
    let doubled: Vec<_> = notes.iter().chain(&notes).map(|(id, p)| (*id, p)).collect();
    let once = NoteCensus::from_notes(notes.iter().map(|(id, p)| (*id, p)));
    let twice = NoteCensus::from_notes(doubled);
    assert_eq!(once, twice);
    assert_eq!(
        twice.resolve(&wiki(&format!("report-{D}"))),
        ambiguous(&[
            &format!("Notes/report-{D}.md"),
            &format!("Archive/report-{D}.md")
        ])
    );
}

// ---------------------------------------------------------------------------
// GR-3: corpus resolution snapshots + purity proptests
// ---------------------------------------------------------------------------

mod corpus_snapshots {
    use super::*;
    use itala_note::links::LinkIndex;
    use itala_note::parse::SyntaxModel;
    use serde::Serialize;
    use std::fs;

    /// Every corpus fixture (shared with `tests/links.rs`).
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

    /// One resolution decision per corpus link, pinned by snapshot.
    #[derive(Serialize)]
    struct Decision {
        kind: &'static str,
        target: String,
        resolution: String,
    }

    /// The fixed census every corpus decision resolves against: a
    /// root-level `Note.md` (path-layer hit for the corpus's `[[Note]]`
    /// links), the GR-2 shapes, and a slug-ambiguous `tuesday` pair.
    fn fixed_census() -> NoteCensus {
        let notes = [
            (nid(A), path("Note.md")),
            (nid(A), path(&format!("Notes/mornings-{A}.md"))),
            (nid(B), path(&format!("Notes/projects/tuesday-{B}.md"))),
            (nid(C), path(&format!("Journal/tuesday-{C}.markdown"))),
            (nid(D), path(&format!("Notes/report-{D}.md"))),
            (nid(D), path(&format!("Archive/report-{D}.md"))),
        ];
        NoteCensus::from_notes(notes.iter().map(|(id, p)| (*id, p)))
    }

    /// `note` or `note#anchor` — the decision's human-readable target.
    fn with_anchor(note: &str, anchor: Option<&str>) -> String {
        anchor.map_or_else(|| note.to_owned(), |a| format!("{note}#{a}"))
    }

    fn describe(target: &LinkTarget, census: &NoteCensus) -> Decision {
        let (kind, text) = match target {
            LinkTarget::Wiki { note, anchor } => ("wiki", with_anchor(note, anchor.as_deref())),
            LinkTarget::Embed { note, anchor } => ("embed", with_anchor(note, anchor.as_deref())),
            LinkTarget::Url(url) => ("url", url.to_string()),
            LinkTarget::Tag(tag) => ("tag", tag.to_string()),
            _ => ("other", String::new()),
        };
        Decision {
            kind,
            target: text,
            resolution: format!("{:?}", census.resolve(target)),
        }
    }

    /// One snapshot per fixture — the layer decision for every link in the
    /// doc-parse corpus against a fixed census, reviewed like the
    /// extraction snapshots.
    #[test]
    fn corpus_resolution_snapshots() {
        let census = fixed_census();
        for &name in FIXTURES {
            let file = format!("tests/corpus/{name}.md");
            let text = fs::read_to_string(&file).unwrap_or_else(|e| panic!("read {file}: {e}"));
            let model = SyntaxModel::parse(&text).expect("parse must produce a tree");
            let index = LinkIndex::extract(&model, &text);
            let decisions: Vec<Decision> = index
                .entries()
                .iter()
                .map(|e| describe(&e.target, &census))
                .collect();
            insta::assert_yaml_snapshot!(name, decisions);
        }
    }
}

mod proptest_resolver {
    use super::*;
    use proptest::prelude::*;

    /// A fixed pool of valid ULIDs for generated census entries.
    const ULIDS: &[&str] = &[
        "01ARZ3NDEKTSV4RRFFQ69G5FAV",
        "01ARZ3NDEKTSV4RRFFQ69G5FAW",
        "01ARZ3NDEKTSV4RRFFQ69G5FAX",
        "01ARZ3NDEKTSV4RRFFQ69G5FAY",
        "01ARZ3NDEKTSV4RRFFQ69G5FAZ",
        "01ARZ3NDEKTSV4RRFFQ69G5FB1",
    ];

    /// A name-character: ASCII alphanumeric or `-` — everything a
    /// conforming slug can hold (and nothing that forms `..` or a
    /// delimiter).
    fn name_char() -> impl Strategy<Value = char> {
        prop_oneof![
            proptest::char::range('a', 'z'),
            proptest::char::range('A', 'Z'),
            proptest::char::range('0', '9'),
            Just('-'),
        ]
    }

    /// One generated census note: a conforming `<name>-<ulid>.<ext>` under
    /// a random directory, or a non-conforming `<name>.<ext>` (ULID-less,
    /// like a hand-moved file).
    fn note_entry() -> impl Strategy<Value = (NoteId, VfsPath)> {
        let name = prop::collection::vec(name_char(), 1..=10);
        (
            name,
            proptest::sample::select(ULIDS.to_vec()),
            proptest::sample::select(vec!["", "Notes", "Journal", "Journal/deep"]),
            proptest::sample::select(vec!["md", "markdown"]),
            proptest::bool::ANY,
        )
            .prop_map(|(chars, ulid, dir, ext, conforming)| {
                let name: String = chars.into_iter().collect();
                let file = if conforming {
                    format!("{name}-{ulid}.{ext}")
                } else {
                    format!("{name}.{ext}")
                };
                let path = if dir.is_empty() {
                    file
                } else {
                    format!("{dir}/{file}")
                };
                (
                    nid(ulid),
                    VfsPath::new(path).expect("generated paths are vault-relative"),
                )
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        /// Resolution is a pure function of the census: same census +
        /// target always yields the same `Resolution`, a rebuilt census
        /// behaves identically, every resolved path joins back to an id,
        /// and nothing ever panics — including hostile targets.
        #[test]
        fn resolution_is_pure_and_joins_back(
            entries in prop::collection::vec(note_entry(), 0..=8),
            target_chars in prop::collection::vec(any::<char>(), 0..=24),
        ) {
            let target_str: String = target_chars.into_iter().collect();
            let target = LinkTarget::Wiki {
                note: target_str.as_str().into(),
                anchor: None,
            };
            let census_a = NoteCensus::from_notes(entries.iter().map(|(id, p)| (*id, p)));
            let census_b = NoteCensus::from_notes(entries.iter().map(|(id, p)| (*id, p)));

            let first = census_a.resolve(&target);
            let again = census_a.resolve(&target);
            let rebuilt = census_b.resolve(&target);
            // `==` borrows both sides, keeping `first` owned for the
            // join-back match below.
            prop_assert!(again == first, "same census, same target");
            prop_assert!(rebuilt == first, "rebuilt census");

            match &first {
                Resolution::Note(p) => {
                    prop_assert!(census_a.note_id_for(p).is_some(), "resolved path joins back");
                }
                Resolution::Ambiguous { candidates } => {
                    for p in candidates {
                        prop_assert!(census_a.note_id_for(p).is_some(), "candidate joins back");
                    }
                }
                _ => {}
            }
        }

        /// The hostile-target set is a plain non-match against any
        /// generated census: delimiters, empty, and traversal shapes are
        /// never errors and never resolve.
        #[test]
        fn hostile_targets_stay_missing_on_generated_censuses(
            entries in prop::collection::vec(note_entry(), 0..=8),
        ) {
            let census = NoteCensus::from_notes(entries.iter().map(|(id, p)| (*id, p)));
            for hostile in [
                "",
                "#",
                "|",
                "a#b",
                "a|b",
                "../x",
                "a/../b",
                "Notes/../../../etc/passwd",
                "mornings/",
            ] {
                prop_assert_eq!(
                    census.resolve(&wiki(hostile)),
                    Resolution::Missing,
                    "target {:?}",
                    hostile
                );
            }
        }
    }
}
