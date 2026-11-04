//! End-to-end `itala search` / `itala find` suite (search-cli SC-1…SC-3).
//!
//! Exercises the search command family as a user would: seed a vault
//! through `notes create`, then query it, quick-open it, and maintain the
//! index (`search rebuild` / `search stats`).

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

fn write_config(vault: &TempDir, text: &str) {
    let cfg = vault.path().join(".itala").join("config.toml");
    std::fs::write(&cfg, text).expect("write config");
}

/// Writes a `[storage.search]` section into the vault's config.
fn set_search_backend(vault: &TempDir, backend: &str) {
    write_config(
        vault,
        &format!("[storage.search]\nbackend = \"{backend}\"\n"),
    );
}

/// Asserts the files search store holds exactly `count` note records.
fn assert_store_count(vault: &TempDir, count: usize) {
    let store = vault.path().join(".itala").join("index").join("notes");
    let records = std::fs::read_dir(&store).expect("search store dir populated");
    assert_eq!(records.count(), count, "unexpected search store size");
}

// --- SC-1: wiring, help, backend selection --------------------------------

#[test]
fn help_renders_search_and_find() {
    let out = cli()
        .arg("--help")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8(out).expect("help is UTF-8");
    assert!(out.contains("search"), "search missing from help:\n{out}");
    assert!(out.contains("find"), "find missing from help:\n{out}");
    // The maintenance subcommands render under `search --help`.
    let sub = cli()
        .arg("search")
        .arg("--help")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let sub = String::from_utf8(sub).expect("search help is UTF-8");
    assert!(sub.contains("rebuild"), "rebuild missing:\n{sub}");
    assert!(sub.contains("stats"), "stats missing:\n{sub}");
}

#[test]
fn search_without_query_or_action_is_a_usage_error() {
    let tmp = fresh_vault();
    cli()
        .arg("search")
        .arg("--vault")
        .arg(tmp.path())
        .assert()
        .failure()
        .code(2);
}

#[test]
fn query_positional_and_maintenance_skeletons_dispatch() {
    let tmp = fresh_vault();
    // The positional query path…
    cli()
        .arg("search")
        .arg("--vault")
        .arg(tmp.path())
        .arg("anything")
        .assert()
        .success();
    // …and the maintenance subcommands.
    for sub in ["rebuild", "stats"] {
        cli()
            .arg("search")
            .arg("--vault")
            .arg(tmp.path())
            .arg(sub)
            .assert()
            .success();
    }
}

#[test]
fn find_skeleton_dispatches() {
    let tmp = fresh_vault();
    cli()
        .arg("find")
        .arg("--vault")
        .arg(tmp.path())
        .arg("foo")
        .assert()
        .success();
}

#[test]
fn default_backend_populates_search_store() {
    let tmp = fresh_vault();
    create_note(&tmp, "Hello", "some body text\n");
    cli()
        .arg("search")
        .arg("--vault")
        .arg(tmp.path())
        .arg("body")
        .assert()
        .success();
    assert_store_count(&tmp, 1);
}

#[test]
fn files_backend_populates_search_store() {
    let tmp = fresh_vault();
    set_search_backend(&tmp, "files");
    create_note(&tmp, "Hello", "some body text\n");
    cli()
        .arg("search")
        .arg("--vault")
        .arg(tmp.path())
        .arg("body")
        .assert()
        .success();
    assert_store_count(&tmp, 1);
}

#[test]
fn sqlite_backend_is_reserved() {
    let tmp = fresh_vault();
    set_search_backend(&tmp, "sqlite");
    cli()
        .arg("search")
        .arg("--vault")
        .arg(tmp.path())
        .arg("anything")
        .assert()
        .failure()
        .code(1)
        .stderr(predicates::str::contains(
            "\"sqlite\" search backend is reserved for a future adapter",
        ))
        .stderr(predicates::str::contains("\"files\""));
}

#[test]
fn non_string_backend_is_typed_error() {
    let tmp = fresh_vault();
    // A present-but-wrong-type value must not fall through to the
    // default: the config is broken, so the selector says so.
    write_config(&tmp, "[storage.search]\nbackend = 42\n");
    cli()
        .arg("search")
        .arg("--vault")
        .arg(tmp.path())
        .arg("anything")
        .assert()
        .failure()
        .stderr(predicates::str::contains("search backend must be a string"))
        .stderr(predicates::str::contains("\"files\""));
}

#[test]
fn unknown_backend_names_files_as_available() {
    let tmp = fresh_vault();
    set_search_backend(&tmp, "postgres");
    cli()
        .arg("search")
        .arg("--vault")
        .arg(tmp.path())
        .arg("anything")
        .assert()
        .failure()
        .stderr(predicates::str::contains(
            "unknown search backend \"postgres\"",
        ))
        .stderr(predicates::str::contains("\"files\""));
}

// --- SC-2: query + find rendering, determinism, exit codes ----------------

/// A vault seeded with every operator class the grammar distinguishes.
struct Seeded {
    dir: TempDir,
    /// "The kayak glides over calm water."
    kayak: String,
    /// "Kayaks are stable."
    kayaks: String,
    /// "water calm reversed" (the phrase, in the wrong order).
    reversed: String,
    /// title/file filter target: body has none of the query terms.
    zephyr: String,
    /// "#urgent paperwork"
    tagged: String,
}

fn seed_operators() -> Seeded {
    let dir = fresh_vault();
    let kayak = create_note(&dir, "Alpha", "The kayak glides over calm water.\n");
    let kayaks = create_note(&dir, "Beta", "Kayaks are stable.\n");
    let reversed = create_note(&dir, "Reversed", "water calm reversed\n");
    let zephyr = create_note(&dir, "Zephyr", "just wind\n");
    let tagged = create_note(&dir, "Tagged", "#urgent paperwork\n");
    Seeded {
        dir,
        kayak,
        kayaks,
        reversed,
        zephyr,
        tagged,
    }
}

fn run_stdout(args: &[&str]) -> String {
    let out = cli()
        .args(args)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    String::from_utf8(out).expect("output is UTF-8")
}

/// `search <query>` stdout, with the vault flag filled in.
fn search_stdout(vault: &TempDir, query: &str) -> String {
    run_stdout(&["search", "--vault", vault_path(vault), query])
}

/// `search --limit N <query>` stdout.
fn search_stdout_limited(vault: &TempDir, limit: usize, query: &str) -> String {
    run_stdout(&[
        "search",
        "--vault",
        vault_path(vault),
        "--limit",
        &limit.to_string(),
        query,
    ])
}

/// `find <fuzzy>` stdout, with the vault flag filled in.
fn find_stdout(vault: &TempDir, fuzzy: &str) -> String {
    run_stdout(&["find", "--vault", vault_path(vault), fuzzy])
}

fn vault_path(vault: &TempDir) -> &str {
    vault.path().to_str().expect("tempdir path is UTF-8")
}

#[test]
fn term_query_renders_path_and_bracketed_snippet() {
    let s = seed_operators();
    let out = search_stdout(&s.dir, "kayak");
    // "Kayaks" is a different token: only the kayak note matches.
    assert_eq!(
        out,
        format!("{}: [kayak]\n", s.kayak),
        "term hit line wrong:\n{out}"
    );
}

#[test]
fn phrase_query_matches_in_order_only() {
    let s = seed_operators();
    let out = search_stdout(&s.dir, "\"calm water\"");
    assert_eq!(
        out,
        format!("{}: [calm] [water]\n", s.kayak),
        "phrase hit line wrong:\n{out}"
    );
    assert!(
        !out.contains(&s.reversed),
        "wrong-order tokens must not match:\n{out}"
    );
}

#[test]
fn prefix_query_matches_term_extensions() {
    let s = seed_operators();
    let out = search_stdout(&s.dir, "kayak*");
    assert!(
        out.contains(&format!("{}: [kayak]\n", s.kayak)),
        "stem hit missing:\n{out}"
    );
    assert!(
        out.contains(&format!("{}: [Kayaks]", s.kayaks)),
        "extension hit missing:\n{out}"
    );
}

#[test]
fn title_filter_matches_and_renders_bare_path() {
    let s = seed_operators();
    // Title-tags/file matches carry no body spans: the bare path line.
    let out = search_stdout(&s.dir, "title:zephyr");
    assert_eq!(
        out,
        format!("{}\n", s.zephyr),
        "title hit line wrong:\n{out}"
    );
    // The title filter scopes the term: nothing else has zephyr.
    let none = search_stdout(&s.dir, "title:kayak");
    assert_eq!(none, "", "title-scoped query must miss:\n{none}");
}

#[test]
fn file_filter_matches_path_substring() {
    let s = seed_operators();
    let out = search_stdout(&s.dir, "file:zephyr");
    assert_eq!(
        out,
        format!("{}\n", s.zephyr),
        "file hit line wrong:\n{out}"
    );
    let none = search_stdout(&s.dir, "file:nonexistent-substring");
    assert_eq!(none, "", "file-scoped query must miss:\n{none}");
}

#[test]
fn tag_filter_matches_inline_tags() {
    let s = seed_operators();
    let out = search_stdout(&s.dir, "tag:urgent");
    assert_eq!(out, format!("{}\n", s.tagged), "tag hit line wrong:\n{out}");
}

#[test]
fn find_renders_file_and_title_lines() {
    // A single-note vault: `find` subsequence-matches the whole
    // file+title string, and a seeded note's random ULID tail can
    // accidentally contain a short needle — with one note the line
    // set is deterministic.
    let dir = fresh_vault();
    let zephyr = create_note(&dir, "Zephyr", "just wind\n");
    let out = find_stdout(&dir, "zephyr");
    let file = zephyr.strip_suffix(".md").expect("note path .md");
    // `file — title`; the stem-fallback title preserves the created
    // title's casing.
    assert_eq!(out, format!("{file} — Zephyr\n"), "find line wrong:\n{out}");
}

#[test]
fn find_caps_at_ten_lines() {
    let dir = fresh_vault();
    for i in 1..=11 {
        create_note(&dir, &format!("Project {i}"), "filler\n");
    }
    let out = find_stdout(&dir, "proj");
    assert_eq!(out.lines().count(), 10, "find must cap at 10:\n{out}");
}

#[test]
fn limit_flag_truncates_hit_lines() {
    let dir = fresh_vault();
    for i in 1..=3 {
        create_note(&dir, &format!("Harbor {i}"), "the harbor beckons\n");
    }
    let all = search_stdout(&dir, "harbor");
    assert_eq!(all.lines().count(), 3, "all three should match:\n{all}");
    let two = search_stdout_limited(&dir, 2, "harbor");
    assert_eq!(two.lines().count(), 2, "--limit must truncate:\n{two}");
}

#[test]
fn default_limit_caps_at_twenty_lines() {
    let dir = fresh_vault();
    for i in 1..=25 {
        create_note(&dir, &format!("Beacon {i}"), "the beacon shines\n");
    }
    let out = search_stdout(&dir, "beacon");
    assert_eq!(out.lines().count(), 20, "default limit is 20:\n{out}");
}

#[test]
fn bad_queries_are_typed_usage_errors_with_query_echoed() {
    let s = seed_operators();
    for (query, message) in [
        ("", "query is empty"),
        ("body:term", "unknown field: body"),
        ("\"unclosed", "unterminated phrase"),
        ("*", "bare '*' is not a term"),
    ] {
        let assert = cli()
            .arg("search")
            .arg("--vault")
            .arg(s.dir.path())
            .arg(query)
            .assert()
            .failure()
            .code(2);
        let output = assert.get_output().clone();
        let err = String::from_utf8(output.stderr).expect("stderr is UTF-8");
        assert!(
            err.contains("invalid query"),
            "typed prefix missing for {query:?}:\n{err}"
        );
        assert!(err.contains(message), "message missing:\n{err}");
        if !query.is_empty() {
            assert!(err.contains(query), "query not echoed:\n{err}");
        }
    }
}

#[test]
fn empty_results_exit_zero_with_no_output() {
    let s = seed_operators();
    let out = search_stdout(&s.dir, "zzznotpresentanywhere");
    assert_eq!(out, "", "no-hit query must print nothing:\n{out}");
    let out = find_stdout(&s.dir, "qqq-unmatchable");
    assert_eq!(out, "", "no-hit find must print nothing:\n{out}");
}

#[test]
fn same_vault_and_query_are_byte_identical_across_runs() {
    let s = seed_operators();
    let first = search_stdout(&s.dir, "\"calm water\"");
    let second = search_stdout(&s.dir, "\"calm water\"");
    assert_eq!(first, second, "search output not deterministic");
    let first = find_stdout(&s.dir, "ka");
    let second = find_stdout(&s.dir, "ka");
    assert_eq!(first, second, "find output not deterministic");
}

#[test]
fn terminal_control_bytes_never_reach_search_output() {
    let dir = fresh_vault();
    // The escape byte rides BETWEEN two matched spans (the gap text of a
    // phrase snippet); it must be stripped, not printed. A bare ESC (no
    // alnum payload) keeps the phrase adjacent.
    create_note(&dir, "Sneaky", "harbor \u{1b}safe harbor\u{7} again\n");
    let out = search_stdout(&dir, "\"harbor safe\"");
    assert!(
        !out.contains('\u{1b}'),
        "escape byte reached search output:\n{out:?}"
    );
    assert!(
        out.contains("[harbor] [safe]"),
        "sanitized snippet missing:\n{out}"
    );
}

#[test]
fn control_bytes_in_filenames_never_reach_hit_lines() {
    let dir = fresh_vault();
    // Externally created files (sync, import) can carry control bytes in
    // names: the emitted path is flattened like snippet text. The escape
    // rides the filename; the newline rides a directory name. `init`
    // creates no Notes/ dir — only `notes create` does.
    let notes = dir.path().join("Notes");
    std::fs::create_dir_all(&notes).expect("create Notes dir");
    std::fs::write(
        notes.join("ev\u{1b}]52;c;aGVsbG8=\u{7}il-01JPTV7Z9ABCDEFGHJKMNPQRSV.md"),
        "harbor beacon text\n",
    )
    .expect("write note");
    let forged = notes.join("fake\nspoof");
    std::fs::create_dir_all(&forged).expect("create dir");
    std::fs::write(
        forged.join("x-01JPTV7Z9ABCDEFGHJKMNPQRSW.md"),
        "harbor beacon text\n",
    )
    .expect("write note");
    let out = search_stdout(&dir, "beacon");
    // One hit per line even when a directory name carries a newline, and
    // no raw escape bytes on the path channel.
    assert_eq!(out.lines().count(), 2, "one line per hit:\n{out:?}");
    assert!(!out.contains('\u{1b}'), "escape byte in path:\n{out:?}");
    let found = find_stdout(&dir, "ev");
    assert!(
        !found.contains('\u{1b}'),
        "escape byte in find path:\n{found:?}"
    );
}

#[test]
fn external_edits_and_deletes_are_repaired_at_open() {
    let s = seed_operators();
    // Rewrite behind the index's back: len/mtime moved, so the next
    // open re-extracts — the new term answers, the old one stops.
    std::fs::write(s.dir.path().join(&s.kayak), "evergreen content\n").expect("rewrite note");
    let out = search_stdout(&s.dir, "evergreen");
    assert_eq!(
        out,
        format!("{}: [evergreen]\n", s.kayak),
        "edit not repaired at open:\n{out}"
    );
    let stale = search_stdout(&s.dir, "kayak");
    assert_eq!(stale, "", "stale term answered after repair:\n{stale}");
    // External delete: no ghost at the next open.
    std::fs::remove_file(s.dir.path().join(&s.kayaks)).expect("remove kayaks note");
    let ghost = search_stdout(&s.dir, "stable");
    assert_eq!(ghost, "", "ghost answered after delete:\n{ghost}");
}

// --- SC-3: rebuild + stats -------------------------------------------------

/// Removes every persisted search record, simulating store loss.
fn wipe_search_store(vault: &TempDir) {
    let store = vault.path().join(".itala").join("index").join("notes");
    for entry in std::fs::read_dir(&store).expect("store populated") {
        let entry = entry.expect("store entry");
        std::fs::remove_file(entry.path()).expect("remove record");
    }
}

#[test]
fn stats_report_counts_and_open_time_reconcile() {
    let s = seed_operators();
    // The first command after seeding sees the open-time repair: the
    // note the last seeding create left unindexed.
    let out = run_stdout(&["search", "--vault", vault_path(&s.dir), "stats"]);
    assert!(out.contains("docs: 5"), "doc count missing:\n{out}");
    assert!(
        out.contains("reconcile: kept 4, changed 1, removed 0"),
        "open-time reconcile missing from stats:\n{out}"
    );
    assert!(
        out.contains("terms: ") && !out.contains("terms: \n"),
        "term count line missing:\n{out}"
    );
}

#[test]
fn stats_reports_drift_repaired_at_open() {
    let s = seed_operators();
    wipe_search_store(&s.dir);
    // The repair is only observable at open: the open-time report must
    // surface it, not a second pass over the already-repaired state.
    let out = run_stdout(&["search", "--vault", vault_path(&s.dir), "stats"]);
    assert!(
        out.contains("reconcile: kept 0, changed 5, removed 0"),
        "open-time repair missing from stats:\n{out}"
    );
}

#[test]
fn rebuild_reindexes_after_store_loss() {
    let s = seed_operators();
    wipe_search_store(&s.dir);
    cli()
        .arg("search")
        .arg("--vault")
        .arg(s.dir.path())
        .arg("rebuild")
        .assert()
        .success()
        .stdout(predicates::str::contains("rebuilt:"));
    assert_store_count(&s.dir, 5);
    // The store is repopulated and queries still answer.
    let out = search_stdout(&s.dir, "kayak");
    assert_eq!(
        out,
        format!("{}: [kayak]\n", s.kayak),
        "query after rebuild:\n{out}"
    );
}

#[test]
fn rebuild_is_idempotent_and_ghost_free() {
    let s = seed_operators();
    // Mutate the vault behind the index's back: the kayaks note file is
    // gone, leaving its stored record a ghost.
    std::fs::remove_file(s.dir.path().join(&s.kayaks)).expect("remove kayaks note");
    let first = run_stdout(&["search", "--vault", vault_path(&s.dir), "rebuild"]);
    let second = run_stdout(&["search", "--vault", vault_path(&s.dir), "rebuild"]);
    assert_eq!(
        first, second,
        "rebuild is not idempotent:\n{first}≠{second}"
    );
    assert_eq!(
        first, "rebuilt: kept 0, changed 4, removed 0\n",
        "rebuild report wrong:\n{first}"
    );
    assert_store_count(&s.dir, 4);
    // Ghost-free: the deleted note's unique term answers nothing, and
    // the prefix query no longer lists it.
    let stable = search_stdout(&s.dir, "stable");
    assert_eq!(stable, "", "ghost hit for deleted note:\n{stable}");
    let prefix = search_stdout(&s.dir, "kayak*");
    assert!(!prefix.contains(&s.kayaks), "ghost line:\n{prefix}");
    assert!(
        prefix.contains(&format!("{}: [kayak]", s.kayak)),
        "survivor missing:\n{prefix}"
    );
}

#[test]
fn runtime_failures_exit_one_with_typed_error() {
    // A directory that was never `init`ed: the pinned 2/1/0 taxonomy's
    // exit-1 member (session-open failure), distinct from usage errors.
    let nowhere = tempfile::tempdir().expect("tempdir");
    cli()
        .arg("search")
        .arg("--vault")
        .arg(nowhere.path())
        .arg("anything")
        .assert()
        .failure()
        .code(1)
        .stderr(predicates::str::contains("not an Itala vault"));
}
