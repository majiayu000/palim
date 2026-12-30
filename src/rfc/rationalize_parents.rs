use super::{parent, path};
use crate::{Patch, PatchOperation};
use std::collections::BTreeSet;

/// Collect distinct ancestor candidates in the order required by rationalization.
pub(super) fn ordered_parents(patch: &Patch, tests: bool) -> Vec<String> {
    let mut parents = BTreeSet::new();
    for op in &patch.0 {
        let mut cursor = path(op);
        while let Some(ancestor) = parent(cursor) {
            // Adjacent edits often share long ancestor paths. Only copy
            // the path when it becomes a new candidate.
            if !parents.contains(ancestor) {
                parents.insert(ancestor.to_owned());
            }
            cursor = ancestor;
        }
    }
    if parents.is_empty() {
        return Vec::new();
    }
    let mut parents: Vec<_> = parents.into_iter().collect();
    let broad_first = tests
        && patch
            .0
            .iter()
            .any(|op| matches!(op, PatchOperation::Move(_)));
    parents.sort_by(|a, b| {
        let depth = a.matches('/').count().cmp(&b.matches('/').count());
        // Guarded array moves can snapshot the whole container for every
        // candidate. Try broad replacements first so an accepted parent removes
        // its descendants before they trigger those repeated simulations.
        // Other patches retain the finer-first compression heuristic.
        (if broad_first { depth } else { depth.reverse() }).then_with(|| a.cmp(b))
    });
    parents
}
