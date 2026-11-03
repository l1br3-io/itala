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
