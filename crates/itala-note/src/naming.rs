//! The Itala note filename convention: `<slug>-<ulid>.md`.
//!
//! The helpers here convert between titles, filenames, and note ids. They
//! lived in `itala-vault` from M1 until M3 moved them here: the convention
//! is part of the note model, and the graph context (which must not depend
//! on the vault) needs the same derivation for its note census. The vault
//! re-exports them, so existing `itala_vault` paths keep working.

use itala_kernel::vfs_types::VfsPath;
use itala_kernel::{NoteId, Result};
use smol_str::SmolStr;

/// Converts `title` into a lowercase, hyphen-separated, ASCII-only slug.
///
/// Adjacent non-alphanumeric runs collapse to a single `-`. Leading and
/// trailing hyphens are stripped. The empty title maps to `"untitled"`.
///
/// ```
/// use itala_note::naming::slugify;
/// assert_eq!(slugify("Hello, World!"), "hello-world");
/// assert_eq!(slugify("  multiple   spaces "), "multiple-spaces");
/// assert_eq!(slugify(""), "untitled");
/// ```
#[must_use]
pub fn slugify(title: &str) -> SmolStr {
    let mut out = String::with_capacity(title.len());
    let mut prev_dash = true; // start in "dash" state so leading dashes get stripped
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        out.push_str("untitled");
    }
    SmolStr::from(out)
}

/// Parses a `NoteId` from a note file's path, expecting the filename to
/// contain a ULID segment (e.g. `Notes/hello-01JPTULIDXXX.md`).
///
/// The first 26-character ASCII-alphanumeric run inside the filename is
/// taken as the ULID. Returns [`Error::InvalidId`](itala_kernel::Error::InvalidId)
/// if no such segment is found.
///
/// # Errors
/// Returns [`Error::InvalidId`](itala_kernel::Error::InvalidId) when the
/// filename carries no 26-character ULID segment or the segment is not a
/// valid ULID.
pub fn note_id_from_path(path: &VfsPath) -> Result<NoteId> {
    let name = path
        .file_name()
        .ok_or_else(|| itala_kernel::Error::invalid_id(format!("no filename in {path}")))?;
    // Scan byte windows: an all-ASCII window's endpoints are char
    // boundaries by construction, so a multibyte slug can never put the
    // cursor mid-char the way a str slice at the same offsets would.
    let bytes = name.as_bytes();
    for (i, window) in bytes.windows(26).enumerate() {
        if window.iter().all(u8::is_ascii_alphanumeric) {
            let candidate = &name[i..i + 26];
            let upper: String = candidate.chars().map(|c| c.to_ascii_uppercase()).collect();
            return upper
                .parse()
                .map_err(|e| itala_kernel::Error::invalid_id(format!("path ulid parse: {e}")));
        }
    }
    Err(itala_kernel::Error::invalid_id(format!(
        "no 26-char ULID segment in {name}"
    )))
}

/// Extracts the human-readable slug portion of a note filename.
///
/// Given the convention `<slug>-<ulid>.md`, returns the `<slug>` part.
/// Returns `None` if the convention is not matched (no `.md`/`.markdown`
/// extension or no ULID suffix).
#[must_use]
pub fn slug_from_path(path: &VfsPath) -> Option<SmolStr> {
    let name = path.file_name()?;
    let stem = name
        .strip_suffix(".md")
        .or_else(|| name.strip_suffix(".markdown"))?;
    // Need at least "-<26 alphanumerics>" before stem end.
    if stem.len() < 27 {
        return None;
    }
    let ulid_start = stem.len() - 26;
    let dash_idx = ulid_start - 1;
    let bytes = stem.as_bytes();
    if bytes.get(dash_idx) != Some(&b'-') {
        return None;
    }
    let ulid_part = &stem[ulid_start..];
    if !ulid_part.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(SmolStr::new(&stem[..dash_idx]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic() {
        assert_eq!(slugify("Hello, World!"), "hello-world");
    }

    #[test]
    fn collapses_repeated_separators() {
        assert_eq!(slugify("a---b"), "a-b");
        assert_eq!(slugify("  multiple   spaces "), "multiple-spaces");
    }

    #[test]
    fn empty_title() {
        assert_eq!(slugify(""), "untitled");
        assert_eq!(slugify("   "), "untitled");
        assert_eq!(slugify("---"), "untitled");
    }

    #[test]
    fn drops_non_ascii() {
        // Non-ASCII dropped; adjacent alphanumerics stay separated by dashes.
        assert_eq!(slugify("café"), "caf");
        assert_eq!(slugify("Japanese 日本語"), "japanese");
    }

    #[test]
    fn preserves_digits() {
        assert_eq!(slugify("Note 42"), "note-42");
    }

    #[test]
    fn slug_from_path_extracts_slug() {
        let id = NoteId::new().to_string();
        let p = VfsPath::new(format!("Notes/hello-world-{id}.md")).unwrap();
        assert_eq!(slug_from_path(&p).as_deref(), Some("hello-world"));
    }

    #[test]
    fn slug_from_path_rejects_non_conforming() {
        let p = VfsPath::new("Notes/just-a-name.md").unwrap();
        assert!(slug_from_path(&p).is_none());
    }

    #[test]
    fn note_id_from_path_round_trips() {
        let id = NoteId::new();
        let s = id.to_string();
        let path_str = format!("Notes/anything-{s}.md");
        let path = VfsPath::new(&path_str).unwrap();
        let parsed = note_id_from_path(&path).unwrap();
        assert_eq!(parsed, id);
    }

    #[test]
    fn note_id_from_lowercase_path_round_trips() {
        let id = NoteId::new();
        let lower = id.to_string().to_lowercase();
        let path_str = format!("Notes/x-{lower}.md");
        let path = VfsPath::new(&path_str).unwrap();
        let parsed = note_id_from_path(&path).unwrap();
        assert_eq!(parsed, id);
    }

    #[test]
    fn note_id_from_path_without_ulid_errors() {
        let path = VfsPath::new("Notes/just-a-name.md").unwrap();
        let err = note_id_from_path(&path).unwrap_err();
        assert!(matches!(err, itala_kernel::Error::InvalidId(_)));
    }

    #[test]
    fn note_id_from_path_multibyte_slug_round_trips() {
        // A multibyte slug before the ULID puts the scan's byte cursor
        // mid-char; slicing there must not panic.
        let id = NoteId::new();
        let s = id.to_string();
        let path = VfsPath::new(format!("Notes/日本語-{s}.md")).unwrap();
        assert_eq!(note_id_from_path(&path).unwrap(), id);
    }

    #[test]
    fn note_id_from_path_multibyte_without_ulid_errors() {
        // 39 bytes (≥ 26) with no 26-char ASCII-alnum run: the scan must
        // reject it, not panic. Shorter names never enter the loop at all.
        let path = VfsPath::new("Notes/日本語のノートブック名前.md").unwrap();
        let err = note_id_from_path(&path).unwrap_err();
        assert!(matches!(err, itala_kernel::Error::InvalidId(_)));
    }

    #[test]
    fn note_id_from_path_multibyte_after_ulid_round_trips() {
        // Multibyte after the ULID is never reached: the scan stops at the
        // first ASCII-alnum run. Guards the scan direction.
        let id = NoteId::new();
        let s = id.to_string();
        let path = VfsPath::new(format!("Notes/x-{s}-日本語.md")).unwrap();
        assert_eq!(note_id_from_path(&path).unwrap(), id);
    }
}
