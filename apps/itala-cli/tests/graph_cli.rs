//! End-to-end `itala graph` suite (graph-cli GC-2/GC-3).
//!
//! Exercises the subcommand family as a user would: seed a vault through
//! `notes create`, then ask the graph for backlinks, per-link resolution,
//! mentions, unresolved links, orphans, stats, and a rebuild.

use assert_cmd::Command;
use tempfile::TempDir;

fn cli() -> Command {
    Command::cargo_bin("itala").expect("itala binary built")
}

fn fresh_vault() -> TempDir {
    let tmp = TempDir::new().expect("tempdir");
    cli().arg("init").arg(tmp.path()).assert().success();
    tmp
}

/// Creates a note, returning its vault-relative path from stdout.
fn create_note(vault: &TempDir, title: &str, body: &str) -> String {
    let out = cli()
        .arg("notes")
        .arg("create")
        .arg("--vault")
        .arg(vault.path())
        .arg("--body")
        .arg(body)
        .arg(title)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let line = String::from_utf8(out).expect("create output is UTF-8");
    line.trim()
        .strip_prefix("created: ")
        .and_then(|rest| rest.split(' ').next())
        .expect("path in create output")
        .to_string()
}

/// A vault seeded with every link shape the graph distinguishes:
/// - alpha: one resolved wikilink + one embed to beta, a missing link,
///   an external URL, and a tag;
/// - gamma: prose that mentions alpha's key without linking it;
/// - two notes sharing the `tuesday` slug, so diary's `[[tuesday]]` is
///   ambiguous;
/// - delta: nothing links to it (an orphan).
///
/// Resolvable links are written in slug form (`[[beta]]`): resolution is
/// layered case-sensitive exact match (path → stem → slug), so a
/// title-cased `[[Beta]]` would be *missing*, not resolved. The external
/// link is a real md-link — bare URLs in prose are not links.
struct Seeded {
    dir: TempDir,
    alpha: String,
    beta: String,
    gamma: String,
    tuesday_one: String,
    tuesday_two: String,
    diary: String,
    delta: String,
}

fn seed() -> Seeded {
    let dir = fresh_vault();
    let alpha = create_note(
        &dir,
        "Alpha",
        "See [[beta]] and ![[beta]].\nAlso [[Missing Note]], [site](https://example.com/x) and #tag.\n",
    );
    let beta = create_note(&dir, "Beta", "Back to [[alpha]].\n");
    let gamma = create_note(&dir, "Gamma", "The Alpha approach works unlinked.\n");
    let tuesday_one = create_note(&dir, "Tuesday", "one\n");
    let tuesday_two = create_note(&dir, "Tuesday", "two\n");
    let diary = create_note(&dir, "Diary", "Went to [[tuesday]] again.\n");
    let delta = create_note(&dir, "Delta", "standalone\n");
    Seeded {
        dir,
        alpha,
        beta,
        gamma,
        tuesday_one,
        tuesday_two,
        diary,
        delta,
    }
}

#[test]
fn backlinks_list_sources_and_snippets() {
    let s = seed();
    let out = cli()
        .arg("graph")
        .arg("backlinks")
        .arg("--vault")
        .arg(s.dir.path())
        .arg(&s.beta)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8(out).unwrap();
    assert!(
        out.contains(&format!("{}: [[beta]]", s.alpha)),
        "alpha wikilink backlink missing:\n{out}"
    );
    assert!(
        out.contains(&format!("{}: ![[beta]]", s.alpha)),
        "alpha embed backlink missing:\n{out}"
    );
}

#[test]
fn backlinks_accepts_ulid_note_args() {
    let s = seed();
    // `notes list` prints `<ulid>\t<path>`; take beta's id.
    let list = cli()
        .arg("notes")
        .arg("list")
        .arg("--vault")
        .arg(s.dir.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let list = String::from_utf8(list).unwrap();
    let beta_id = list
        .lines()
        .find(|l| l.contains(&s.beta))
        .and_then(|l| l.split('\t').next())
        .expect("beta in notes list")
        .to_string();
    cli()
        .arg("graph")
        .arg("backlinks")
        .arg("--vault")
        .arg(s.dir.path())
        .arg(&beta_id)
        .assert()
        .success()
        .stdout(predicates::str::contains(format!("{}: [[beta]]", s.alpha)));
}

#[test]
fn links_report_resolution_status_per_link() {
    let s = seed();
    let out = cli()
        .arg("graph")
        .arg("links")
        .arg("--vault")
        .arg(s.dir.path())
        .arg(&s.alpha)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8(out).unwrap();
    assert!(
        out.contains(&format!("[[beta]] → {}", s.beta)),
        "resolved line missing:\n{out}"
    );
    assert!(
        out.contains("[[Missing Note]] → missing"),
        "missing line missing:\n{out}"
    );
    assert!(
        out.contains("https://example.com/x → external"),
        "external line missing:\n{out}"
    );
    assert!(out.contains("#tag → tag"), "tag line missing:\n{out}");
    assert!(
        out.contains(&format!("![[beta]] → {}", s.beta)),
        "embed line missing:\n{out}"
    );
}

#[test]
fn links_mark_ambiguous_targets_with_candidates() {
    let s = seed();
    let out = cli()
        .arg("graph")
        .arg("links")
        .arg("--vault")
        .arg(s.dir.path())
        .arg(&s.diary)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8(out).unwrap();
    assert!(
        out.contains("[[tuesday]] → ambiguous"),
        "ambiguous status missing:\n{out}"
    );
    assert!(
        out.contains(&s.tuesday_one) && out.contains(&s.tuesday_two),
        "both candidates should be listed:\n{out}"
    );
}

#[test]
fn mentions_find_prose_references() {
    let s = seed();
    let out = cli()
        .arg("graph")
        .arg("mentions")
        .arg("--vault")
        .arg(s.dir.path())
        .arg(&s.alpha)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8(out).unwrap();
    assert!(
        out.contains(&format!("{}: ", s.gamma)),
        "gamma prose mention missing:\n{out}"
    );
    // Beta references alpha only through a link — that is not a mention.
    assert!(
        !out.contains(&format!("{}: ", s.beta)),
        "linked reference must not count as a mention:\n{out}"
    );
}

#[test]
fn unresolved_list_missing_and_ambiguous_vault_wide() {
    let s = seed();
    let out = cli()
        .arg("graph")
        .arg("unresolved")
        .arg("--vault")
        .arg(s.dir.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8(out).unwrap();
    assert!(
        out.contains(&format!("{}: [[Missing Note]] (missing)", s.alpha)),
        "missing entry missing:\n{out}"
    );
    assert!(
        out.contains(&format!("{}: [[tuesday]] (ambiguous", s.diary)),
        "ambiguous entry missing:\n{out}"
    );
}

#[test]
fn orphans_list_notes_without_incoming_edges() {
    let s = seed();
    let out = cli()
        .arg("graph")
        .arg("orphans")
        .arg("--vault")
        .arg(s.dir.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains(&s.gamma), "gamma should be an orphan:\n{out}");
    assert!(out.contains(&s.delta), "delta should be an orphan:\n{out}");
    assert!(
        out.contains(&s.tuesday_one) && out.contains(&s.tuesday_two),
        "ambiguous targets create no edges, so both tuesdays are orphans:\n{out}"
    );
    assert!(!out.contains(&s.alpha), "alpha is linked by beta:\n{out}");
    assert!(!out.contains(&s.beta), "beta is linked by alpha:\n{out}");
}

#[test]
fn stats_report_counts_and_reconcile() {
    let s = seed();
    let out = cli()
        .arg("graph")
        .arg("stats")
        .arg("--vault")
        .arg(s.dir.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("notes: 7"), "note count missing:\n{out}");
    assert!(
        out.contains("resolved links: 3"),
        "alpha→beta wikilink + embed + beta→alpha:\n{out}"
    );
    assert!(
        out.contains("unresolved links: 2"),
        "missing + ambiguous:\n{out}"
    );
    assert!(
        out.contains("reconcile: kept 6, changed 1, removed 0"),
        "open-time reconcile caught up the note the last seeding create left unindexed:\n{out}"
    );
}

#[test]
fn stats_reports_drift_repaired_at_open() {
    let s = seed();
    wipe_graph_store(&s);
    // The repair is only observable at open: the open-time report must
    // surface it, not a second pass over the already-repaired state.
    let out = cli()
        .arg("graph")
        .arg("stats")
        .arg("--vault")
        .arg(s.dir.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8(out).unwrap();
    assert!(
        out.contains("reconcile: kept 0, changed 7, removed 0"),
        "open-time repair missing from stats:\n{out}"
    );
}

/// Removes every persisted projection, simulating store loss.
fn wipe_graph_store(s: &Seeded) {
    let store = s.dir.path().join(".itala").join("graph").join("notes");
    for entry in std::fs::read_dir(&store).expect("store populated") {
        let entry = entry.expect("store entry");
        std::fs::remove_file(entry.path()).expect("remove record");
    }
}

#[test]
fn rebuild_reindexes_after_store_loss() {
    let s = seed();
    wipe_graph_store(&s);
    cli()
        .arg("graph")
        .arg("rebuild")
        .arg("--vault")
        .arg(s.dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("rebuilt:"));
    // The store is repopulated and queries still answer.
    let store = s.dir.path().join(".itala").join("graph").join("notes");
    let records = std::fs::read_dir(&store).expect("store dir after rebuild");
    assert!(records.count() >= 7, "records re-persisted");
    cli()
        .arg("graph")
        .arg("backlinks")
        .arg("--vault")
        .arg(s.dir.path())
        .arg(&s.beta)
        .assert()
        .success()
        .stdout(predicates::str::contains(format!("{}: [[beta]]", s.alpha)));
}

#[test]
fn empty_vault_queries_print_placeholders() {
    let tmp = fresh_vault();
    for sub in ["unresolved", "orphans"] {
        cli()
            .arg("graph")
            .arg(sub)
            .arg("--vault")
            .arg(tmp.path())
            .assert()
            .success()
            .stdout(predicates::str::starts_with("(no "));
    }
}

// --- GC-3: aligned moves, idempotence, sanitization --------------------

#[test]
fn cli_move_rewrites_backlinks_with_new_slug() {
    let s = seed();
    let dest = format!("Notes/beta-moved-{}.md", itala_kernel::VaultId::new());
    cli()
        .arg("notes")
        .arg("move")
        .arg("--vault")
        .arg(s.dir.path())
        .arg(&s.beta)
        .arg(&dest)
        .assert()
        .success()
        // Alpha links beta twice (wikilink + embed) — one rewritten note.
        .stdout(predicates::str::contains("rewrote 1 note(s)"));
    let alpha_text =
        std::fs::read_to_string(s.dir.path().join(&s.alpha)).expect("alpha survives the move");
    assert!(
        alpha_text.contains("[[beta-moved]]"),
        "slug-form rewrite missing: {alpha_text}"
    );
    assert!(
        alpha_text.contains("![[beta-moved]]"),
        "embed rewrite missing: {alpha_text}"
    );
    assert!(
        !alpha_text.contains("[[beta]]") && !alpha_text.contains("![[beta]]"),
        "old links left behind: {alpha_text}"
    );
    // The graph answers over the moved world: backlinks now come from the
    // new slug form.
    cli()
        .arg("graph")
        .arg("backlinks")
        .arg("--vault")
        .arg(s.dir.path())
        .arg(&dest)
        .assert()
        .success()
        .stdout(predicates::str::contains(format!(
            "{}: [[beta-moved]]",
            s.alpha
        )));
}

/// Captures every read command's stdout concatenated, in a fixed order.
fn snapshot_reads(s: &Seeded) -> String {
    let cases: [(&str, Option<&str>); 7] = [
        ("backlinks", Some(&s.beta)),
        ("links", Some(&s.alpha)),
        ("links", Some(&s.diary)),
        ("mentions", Some(&s.alpha)),
        ("unresolved", None),
        ("orphans", None),
        ("stats", None),
    ];
    let mut out = String::new();
    for (sub, note) in cases {
        let mut cmd = cli();
        cmd.arg("graph").arg(sub).arg("--vault").arg(s.dir.path());
        if let Some(note) = note {
            cmd.arg(note);
        }
        let bytes = cmd.assert().success().get_output().stdout.clone();
        out.push_str(&String::from_utf8(bytes).expect("graph output is UTF-8"));
    }
    out
}

#[test]
fn rebuild_is_idempotent_across_read_commands() {
    let s = seed();
    let before = snapshot_reads(&s);
    for _ in 0..2 {
        cli()
            .arg("graph")
            .arg("rebuild")
            .arg("--vault")
            .arg(s.dir.path())
            .assert()
            .success();
    }
    let after = snapshot_reads(&s);
    assert_eq!(before, after, "rebuild changed command output");
}

#[test]
fn terminal_control_bytes_never_reach_graph_output() {
    let s = seed();
    // The display part rides inside the span (backlink snippet path); the
    // ESC-laced target rides the unresolved/links path.
    let sneaky = create_note(
        &s.dir,
        "Sneaky",
        "See [[beta|safe \u{1b}]52;c;pwned\u{7} display]] and [[be\u{1b}[31mta]].\n",
    );
    let outputs = [
        {
            let bytes = cli()
                .arg("graph")
                .arg("backlinks")
                .arg("--vault")
                .arg(s.dir.path())
                .arg(&s.beta)
                .assert()
                .success()
                .get_output()
                .stdout
                .clone();
            String::from_utf8(bytes).expect("backlinks output is UTF-8")
        },
        {
            let bytes = cli()
                .arg("graph")
                .arg("links")
                .arg("--vault")
                .arg(s.dir.path())
                .arg(&sneaky)
                .assert()
                .success()
                .get_output()
                .stdout
                .clone();
            String::from_utf8(bytes).expect("links output is UTF-8")
        },
        {
            let bytes = cli()
                .arg("graph")
                .arg("unresolved")
                .arg("--vault")
                .arg(s.dir.path())
                .assert()
                .success()
                .get_output()
                .stdout
                .clone();
            String::from_utf8(bytes).expect("unresolved output is UTF-8")
        },
    ];
    for (i, out) in outputs.iter().enumerate() {
        assert!(
            !out.contains('\u{1b}'),
            "escape byte reached output {i}:\n{out:?}"
        );
    }
    // The sanitized text is still readable, not swallowed whole.
    assert!(
        outputs[0].contains(&format!("{sneaky}: [[beta|safe ")),
        "sanitized backlink snippet missing:\n{}",
        outputs[0]
    );
    assert!(
        outputs[2].contains(&format!("{sneaky}: [[be")),
        "sanitized unresolved target missing:\n{}",
        outputs[2]
    );
}
