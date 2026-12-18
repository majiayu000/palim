use super::{guard, parent, resolve};
use crate::{Error, Patch, PatchOperation, delta, pointer};
use json_patch::{AddOperation, RemoveOperation, ReplaceOperation, jsonptr::Pointer};
use serde_json::{Value, json};
use std::borrow::Cow;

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

fn invert_with_target(left: &Value, patch: &Patch) -> Result<(Patch, Value), Error> {
    delta::check_depth(left, 128)?;
    let mut shadow = left.clone();
    let mut inverse = Vec::new();
    for (index, op) in patch.0.iter().enumerate() {
        let undo = record_inverse(&shadow, op, &mut inverse);
        // Validate the original step before reporting any inverse error.
        crate::apply_json_patch_step(&mut shadow, op, index)?;
        undo?;
    }
    inverse.reverse();
    Ok((Patch(inverse), shadow))
}

// Keep json!'s payload normalization, without a temporary operation object.
fn replacement(path: &Pointer, value: &Value) -> PatchOperation {
    PatchOperation::Replace(ReplaceOperation {
        path: path.to_owned(),
        value: json!(value),
    })
}

// Store operations in reverse execution order, then reverse the whole patch
// once. A move must undo the destination before reinserting the source.
fn record_inverse(
    before: &Value,
    op: &PatchOperation,
    inverse: &mut Vec<PatchOperation>,
) -> Result<(), Error> {
    let path = op.path();
    let old = |p: &Pointer| {
        p.resolve(before)
            .map_err(|_| Error::new(p.as_str(), "inverse source is missing"))
    };
    let reinsert = |p: &Pointer| -> Result<_, Error> {
        Ok(PatchOperation::Add(AddOperation {
            path: p.to_owned(),
            value: json!(old(p)?),
        }))
    };
    let undo = match op {
        PatchOperation::Test(_) => return Ok(()),
        PatchOperation::Remove(_) => reinsert(path)?,
        PatchOperation::Replace(_) => replacement(path, old(path)?),
        PatchOperation::Add(_) | PatchOperation::Copy(_) => undo_add(before, path, None)?,
        PatchOperation::Move(m) => {
            if m.from == m.path {
                return Ok(());
            }
            // Restoring an overwritten ancestor also restores the source.
            if m.from.starts_with(path)
                && path
                    .parent()
                    .is_none_or(|p| p.resolve(before).is_ok_and(Value::is_object))
            {
                replacement(path, old(path)?)
            } else {
                let destination = undo_add(before, path, Some(m.from.as_str()))?;
                inverse.push(reinsert(&m.from)?);
                destination
            }
        }
    };
    inverse.push(undo);
    Ok(())
}

// Translate a lookup in the document after a removal to the original document.
// Only removing an array element shifts a later sibling and its descendants.
fn before_removal_path<'a>(
    before: &Value,
    path: &'a str,
    removed: Option<&str>,
) -> Result<Cow<'a, str>, Error> {
    let Some(removed) = removed else {
        return Ok(Cow::Borrowed(path));
    };
    let Some((container, removed_index)) = removed.rsplit_once('/') else {
        return Ok(Cow::Borrowed(path));
    };
    if !resolve(before, container).is_some_and(Value::is_array)
        || path == container
        || !super::contains(container, path)
    {
        return Ok(Cow::Borrowed(path));
    }
    let removed_index = removed_index
        .parse::<usize>()
        .map_err(|_| Error::new(removed, "invalid removal index"))?;
    let suffix = &path[container.len() + 1..];
    // Keep the separator itself: /1 and /1/ name different values.
    // The second path selects an empty object key on the shifted item.
    let (index, remainder) = suffix.split_at(suffix.find('/').unwrap_or(suffix.len()));
    let index = index
        .parse::<usize>()
        .map_err(|_| Error::new(path, "invalid array index"))?;
    if index < removed_index {
        return Ok(Cow::Borrowed(path));
    }
    let index = index
        .checked_add(1)
        .ok_or_else(|| Error::new(path, "array index overflow"))?;
    let mut translated = pointer(container, index);
    translated.push_str(remainder);
    Ok(Cow::Owned(translated))
}

fn undo_add(
    before: &Value,
    path: &Pointer,
    removed: Option<&str>,
) -> Result<PatchOperation, Error> {
    let Some((container, token)) = path.split_back() else {
        return Ok(replacement(path, before));
    };
    let lookup_parent = before_removal_path(before, container.as_str(), removed)?;
    let parent_value = resolve(before, &lookup_parent)
        .ok_or_else(|| Error::new(path.as_str(), "inverse destination parent is missing"))?;
    if let Value::Array(values) = parent_value {
        let actual_path = if token.encoded() == "-" {
            let same_array = removed.is_some_and(|p| parent(p) == Some(container.as_str()));
            let index = values
                .len()
                .checked_sub(usize::from(same_array))
                .ok_or_else(|| Error::new(path.as_str(), "invalid append index"))?;
            let mut actual = container.to_owned();
            actual.push_back(index);
            actual
        } else {
            path.to_owned()
        };
        return Ok(PatchOperation::Remove(RemoveOperation {
            path: actual_path,
        }));
    }
    if !parent_value.is_object() {
        return Err(Error::new(
            path.as_str(),
            "inverse destination parent is not a container",
        ));
    }
    let lookup = before_removal_path(before, path.as_str(), removed)?;
    Ok(match resolve(before, &lookup) {
        Some(value) => replacement(path, value),
        None => PatchOperation::Remove(RemoveOperation {
            path: path.to_owned(),
        }),
    })
}
