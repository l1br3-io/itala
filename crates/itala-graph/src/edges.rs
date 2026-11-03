//! The derived resolved-edge map — never persisted, rebuilt from
//! `(all raw projections, census)` whenever either changes.
//!
//! Every extracted entry is resolved against the [`NoteCensus`] once and
//! the verdict is indexed three ways: per-source outgoing lists, per-target
//! incoming lists (backlinks), and the unresolved roll (missing and
//! ambiguous, distinguished — ambiguity is actionable, absence is not the
//! same problem). Only note-shaped targets (wikilinks and embeds) enter
//! the unresolved roll: tags deliberately resolve to no path and md-link
//! destinations are external, so neither is an unresolved *note* link.

use std::collections::HashMap;

use itala_kernel::NoteId;
use itala_kernel::vfs_types::VfsPath;
use itala_note::links::{LinkResolver, LinkTarget, Resolution};
use itala_note::model::Span;
use itala_note::resolver::NoteCensus;

use crate::projection::NoteProjection;

/// One outgoing entry of a note, resolved against the census.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingLink {
    /// The target as written.
    pub target: LinkTarget,
    /// Char span in the source note, end-exclusive.
    pub span: Span,
    /// The census verdict for the target.
    pub resolution: Resolution,
}

/// One resolved incoming edge: a source note linking at a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backlink {
    /// The linking (source) note.
    pub source: NoteId,
    /// Char span in the source note's text, end-exclusive.
    pub span: Span,
    /// The entry's resolution — `Note` by construction (only resolved
    /// edges create backlinks).
    pub resolution: Resolution,
}

/// Why a note-shaped link resolved to nothing single.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnresolvedReason {
    /// Nothing in the vault matches the target.
    Missing,
    /// More than one note matched; the resolver never picks silently.
    Ambiguous {
        /// Every matching candidate path, in census order.
        candidates: Vec<VfsPath>,
    },
}

/// A note-shaped link that did not resolve to exactly one note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnresolvedLink {
    /// The linking (source) note.
    pub source: NoteId,
    /// The target as written.
    pub target: LinkTarget,
    /// Char span in the source note's text, end-exclusive.
    pub span: Span,
    /// The distinguished reason.
    pub reason: UnresolvedReason,
}

/// The derived edge map over one census generation.
///
/// Built by [`EdgeMap::build`] in walked (path-sorted) order, so every
/// query result is deterministic. Cheap to hold; queries clone out of it.
#[derive(Debug, Clone, Default)]
pub struct EdgeMap {
    outgoing: HashMap<NoteId, Vec<OutgoingLink>>,
    incoming: HashMap<VfsPath, Vec<Backlink>>,
    unresolved: Vec<UnresolvedLink>,
}

impl EdgeMap {
    /// Derives the map from the path-sorted walked set, the raw
    /// projections, and the census they resolve against.
    #[must_use]
    pub fn build(
        order: &[(NoteId, VfsPath)],
        projections: &HashMap<NoteId, NoteProjection>,
        census: &NoteCensus,
    ) -> Self {
        let mut map = Self::default();
        for (id, _path) in order {
            let Some(projection) = projections.get(id) else {
                continue; // walked but never projected (e.g. non-UTF-8)
            };
            for entry in projection.entries() {
                let target = LinkTarget::from(&entry.target);
                // Spans were validated at decode (start <= end).
                let span = Span {
                    start: entry.span.start,
                    end: entry.span.end,
                };
                let resolution = census.resolve(&target);
                if let Resolution::Note(target_path) = &resolution {
                    map.incoming
                        .entry(target_path.clone())
                        .or_default()
                        .push(Backlink {
                            source: *id,
                            span,
                            resolution: resolution.clone(),
                        });
                }
                if matches!(target, LinkTarget::Wiki { .. } | LinkTarget::Embed { .. }) {
                    let reason = match &resolution {
                        Resolution::Missing => Some(UnresolvedReason::Missing),
                        Resolution::Ambiguous { candidates } => Some(UnresolvedReason::Ambiguous {
                            candidates: candidates.clone(),
                        }),
                        _ => None,
                    };
                    if let Some(reason) = reason {
                        map.unresolved.push(UnresolvedLink {
                            source: *id,
                            target: target.clone(),
                            span,
                            reason,
                        });
                    }
                }
                map.outgoing.entry(*id).or_default().push(OutgoingLink {
                    target,
                    span,
                    resolution,
                });
            }
        }
        map
    }

    /// One note's outgoing links, span-ordered (empty for unknown ids).
    #[must_use]
    pub fn outgoing(&self, note: NoteId) -> Vec<OutgoingLink> {
        self.outgoing.get(&note).cloned().unwrap_or_default()
    }

    /// The resolved incoming edges at a path (empty when none).
    #[must_use]
    pub fn backlinks(&self, path: &VfsPath) -> Vec<Backlink> {
        self.incoming.get(path).cloned().unwrap_or_default()
    }

    /// Every unresolved note-shaped link, in walked order.
    #[must_use]
    pub fn unresolved(&self) -> Vec<UnresolvedLink> {
        self.unresolved.clone()
    }

    /// How many unresolved note-shaped links the map holds.
    #[must_use]
    pub const fn unresolved_count(&self) -> usize {
        self.unresolved.len()
    }

    /// Whether any resolved edge points at `path`.
    #[must_use]
    pub fn has_incoming(&self, path: &VfsPath) -> bool {
        self.incoming
            .get(path)
            .is_some_and(|links| !links.is_empty())
    }

    /// Total resolved edges (wikilinks and embeds alike).
    #[must_use]
    pub fn resolved_edge_count(&self) -> usize {
        self.incoming.values().map(Vec::len).sum()
    }
}
