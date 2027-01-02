use super::{
    guard,
    inverse_plan::{invert_terminal_replace, invert_with_target},
};
use crate::{Error, JsonPatchApplyOptions, Patch, PatchOperation, apply_standard};
use serde_json::Value;
use std::borrow::Cow;

/// Produce an inverse from the original operations and their complete baseline.
/// Tests make no changes and therefore produce no inverse operation. A move may
/// need remove/add/replace operations to restore a destination it overwrote.
pub fn invert_json_patch(left: &Value, patch: &Patch) -> Result<Patch, Error> {
    if validate_test_only(left, patch)? {
        return Ok(Patch(Vec::new()));
    }
    if let Some(inverse) = invert_terminal_replace(left, patch, false)? {
        return Ok(inverse);
    }
    invert_with_target(left, patch).map(|(inverse, _)| inverse)
}

/// Generate an inverse with tests for the values and containers it will touch.
/// Guards are computed from the successfully patched baseline. They do not
/// authenticate unrelated document fields, and container tests can be large.
pub fn invert_json_patch_guarded(left: &Value, patch: &Patch) -> Result<Patch, Error> {
    if validate_test_only(left, patch)? {
        return Ok(Patch(Vec::new()));
    }
    if let Some(inverse) = invert_terminal_replace(left, patch, true)? {
        return Ok(inverse);
    }
    let (inverse, right) = invert_with_target(left, patch)?;
    guard(right, inverse)
}

// A test-only patch has no inverse operations, but its tests must still run in
// order. Use the same borrowed replay as in-place application so equality,
// depth validation and error paths remain identical without copying the input.
fn validate_test_only(left: &Value, patch: &Patch) -> Result<bool, Error> {
    if !patch
        .0
        .iter()
        .all(|op| matches!(op, PatchOperation::Test(_)))
    {
        return Ok(false);
    }
    apply_standard(
        Cow::Borrowed(left),
        patch,
        &JsonPatchApplyOptions::default(),
    )?;
    Ok(true)
}
