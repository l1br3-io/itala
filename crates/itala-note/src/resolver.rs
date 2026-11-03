//! Production wikilink resolution: a pure function of the note census.
//!
//! [`NoteCensus`] is an immutable snapshot of the vault's note set, keyed
//! by path, filename stem, and slug. Rebuilt whenever the census changes
//! (create/delete/move); never I/O. Resolution is layered and
//! case-sensitive — exact path, then exact stem, then unique slug — and
//! the first layer with any candidate decides: one candidate resolves,
//! more than one is [`Resolution::Ambiguous`], and an ambiguous or empty
//! layer never falls through to the next.

use std::collections::HashMap;

use itala_kernel::NoteId;
use itala_kernel::vfs_types::VfsPath;
use smol_str::SmolStr;

use crate::links::{LinkResolver, LinkTarget, Resolution};
use crate::naming::slug_from_path;

/// An immutable snapshot of the vault's note set for link resolution.
///
/// Built from `(NoteId, VfsPath)` pairs; duplicate pairs are ignored, so
/// the same input always yields the same census. Notes only — attachments
/// are not enumerated in M3 and resolve to [`Resolution::Missing`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteCensus {
    /// Exact vault-relative path → note id (the path layer's lookup).
    ids: HashMap<VfsPath, NoteId>,
    /// Filename stem (extension stripped) → candidate paths, census order.
    by_stem: HashMap<SmolStr, Vec<VfsPath>>,
    /// Convention slug (`<slug>-<ulid>` prefix) → candidate paths, census order.
    by_slug: HashMap<SmolStr, Vec<VfsPath>>,
}

impl NoteCensus {
    /// Builds a census from `(NoteId, VfsPath)` pairs.
    ///
    /// Pure: no I/O, no clock. Duplicate `(id, path)` pairs are
    /// idempotent — the second occurrence changes nothing.
    #[must_use]
    pub fn from_notes<'a>(notes: impl IntoIterator<Item = (NoteId, &'a VfsPath)>) -> Self {
        let mut census = Self {
            ids: HashMap::new(),
            by_stem: HashMap::new(),
            by_slug: HashMap::new(),
        };
        for (id, path) in notes {
            if census.ids.insert(path.clone(), id).is_some() {
                continue; // duplicate pair: the secondary maps already hold it
            }
            if let Some(name) = path.file_name() {
                let stem = name
                    .strip_suffix(".md")
                    .or_else(|| name.strip_suffix(".markdown"))
                    .unwrap_or(name);
                census
                    .by_stem
                    .entry(SmolStr::from(stem))
                    .or_default()
                    .push(path.clone());
            }
            if let Some(slug) = slug_from_path(path) {
                census.by_slug.entry(slug).or_default().push(path.clone());
            }
        }
        census
    }

    /// Reverse join for callers holding resolutions: the note id a path
    /// belongs to, or `None` when the path is not in the census.
    #[must_use]
    pub fn note_id_for(&self, path: &VfsPath) -> Option<NoteId> {
        self.ids.get(path).copied()
    }

    /// Layered resolution of a wikilink/embed note target.
    fn resolve_note(&self, note: &str) -> Resolution {
        if let Some(res) = Self::decide(self.path_candidates(note)) {
            return res;
        }
        if let Some(res) = Self::decide(self.stem_candidates(note)) {
            return res;
        }
        if let Some(res) = Self::decide(self.slug_candidates(note)) {
            return res;
        }
        Resolution::Missing
    }

    /// Path layer: the target read as a vault-root-relative path, tried
    /// verbatim, then with `.md`, then with `.markdown` appended. Targets
    /// that are not valid vault paths (traversal-shaped) yield no
    /// candidates — a plain non-match, never an error.
    fn path_candidates(&self, note: &str) -> Vec<VfsPath> {
        [
            note.to_owned(),
            format!("{note}.md"),
            format!("{note}.markdown"),
        ]
        .into_iter()
        .filter_map(|candidate| {
            let path = VfsPath::new(candidate).ok()?;
            self.ids.contains_key(&path).then_some(path)
        })
        .collect()
    }

    /// Stem layer: the target equals a full filename stem,
    /// directory-free.
    fn stem_candidates(&self, note: &str) -> Vec<VfsPath> {
        self.by_stem.get(note).cloned().unwrap_or_default()
    }

    /// Slug layer: the target equals a note's convention slug prefix.
    fn slug_candidates(&self, note: &str) -> Vec<VfsPath> {
        self.by_slug.get(note).cloned().unwrap_or_default()
    }

    /// Layer decision: zero candidates falls through (`None`), one
    /// resolves, more than one is ambiguous — never a silent pick.
    fn decide(candidates: Vec<VfsPath>) -> Option<Resolution> {
        match candidates.as_slice() {
            [] => None,
            [only] => Some(Resolution::Note(only.clone())),
            _ => Some(Resolution::Ambiguous { candidates }),
        }
    }
}

impl LinkResolver for NoteCensus {
    fn resolve(&self, target: &LinkTarget) -> Resolution {
        match target {
            LinkTarget::Url(_) => Resolution::External,
            LinkTarget::Tag(_) => Resolution::Missing,
            LinkTarget::Wiki { note, .. } | LinkTarget::Embed { note, .. } => {
                self.resolve_note(note)
            }
        }
    }
}
