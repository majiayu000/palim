//! Standard operation emission for native array deltas.
use super::child;
use crate::delta::ArrayParts;
use json_patch::{AddOperation, PatchOperation, RemoveOperation, jsonptr::PointerBuf};
use serde_json::json;

pub(super) fn emit_removals(
    parts: &ArrayParts<'_>,
    path: &PointerBuf,
    out: &mut Vec<PatchOperation>,
) {
    for (&old, change) in parts.removals.iter().rev() {
        if change[2] == json!(0) {
            out.push(PatchOperation::Remove(RemoveOperation {
                path: child(path, old),
            }));
        }
    }
}

pub(super) fn emit_additions(
    parts: &ArrayParts<'_>,
    path: &PointerBuf,
    out: &mut Vec<PatchOperation>,
) {
    for (&new, value) in &parts.additions {
        out.push(PatchOperation::Add(AddOperation {
            path: child(path, new),
            value: (*value).clone(),
        }));
    }
}
