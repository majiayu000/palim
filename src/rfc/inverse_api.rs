use super::{guard, invert_with_target};
use crate::{Error, Patch, delta};
use serde_json::Value;

/// Produce an inverse from the original operations and their complete baseline.
/// Tests make no changes and therefore produce no inverse operation. A move may
/// need remove/add/replace operations to restore a destination it overwrote.
pub fn invert_json_patch(left: &Value, patch: &Patch) -> Result<Patch, Error> {
    if patch.0.is_empty() {
        delta::check_depth(left, 128)?;
        return Ok(Patch(Vec::new()));
    }
    invert_with_target(left, patch).map(|(inverse, _)| inverse)
}

/// Generate an inverse with tests for the values and containers it will touch.
/// Guards are computed from the successfully patched baseline. They do not
/// authenticate unrelated document fields, and container tests can be large.
pub fn invert_json_patch_guarded(left: &Value, patch: &Patch) -> Result<Patch, Error> {
    if patch.0.is_empty() {
        delta::check_depth(left, 128)?;
        return Ok(Patch(Vec::new()));
    }
    let (inverse, right) = invert_with_target(left, patch)?;
    guard(right, &inverse)
}
