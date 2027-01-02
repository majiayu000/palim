use super::{contains, parent, resolve};
use crate::{Error, Patch, PatchOperation, delta};
use json_patch::{
    AddOperation, RemoveOperation, ReplaceOperation,
    jsonptr::{Pointer, PointerBuf},
};
use serde_json::{Value, json};
use std::{borrow::Cow, fmt::Write};

/// A terminal replacement after read-only guards does not need a private
/// copy of the document. Its old value supplies the inverse, and its new
/// value supplies the only guard if requested. More general histories still
/// use sequential replay. Failed proofs also retain the ordinary error path.
pub(super) fn invert_terminal_replace(
    left: &Value,
    patch: &Patch,
    guarded: bool,
) -> Result<Option<Patch>, Error> {
    let Some((PatchOperation::Replace(edit), prefix)) = patch.0.split_last() else {
        return Ok(None);
    };
    if !prefix
        .iter()
        .all(|op| matches!(op, PatchOperation::Test(_)))
    {
        return Ok(None);
    }
    delta::check_depth(left, 128)?;
    for (index, op) in prefix.iter().enumerate() {
        let PatchOperation::Test(test) = op else {
            unreachable!()
        };
        crate::test_standard(left, test, index, 128)?;
    }

    // Inverse planning uses jsonptr, while json-patch replaces via
    // serde_json::pointer_mut. Only bypass replay when both identify the
    // very same existing slot. The path's parent is unaffected by replace.
    let Some(old) = edit.path.resolve(left).ok() else {
        return Ok(None);
    };
    if !left
        .pointer(edit.path.as_str())
        .is_some_and(|slot| std::ptr::eq(slot, old))
    {
        return Ok(None);
    }
    let target_depth = edit.path.as_str().bytes().filter(|b| *b == b'/').count();
    let Some(remaining) = 128usize.checked_sub(target_depth) else {
        return Ok(None);
    };
    if delta::measure_depth(&edit.value, remaining).is_err() {
        return Ok(None);
    }
    let inverse = replacement(&edit.path, old);
    if !guarded {
        return Ok(Some(Patch(vec![inverse])));
    }

    // guard() would read this exact replacement from the patched document
    // and then replay the inverse. Keep its payload normalization and depth
    // proof, without copying the unrelated document or replaying either edit.
    let PatchOperation::Replace(undo) = &inverse else {
        unreachable!()
    };
    if delta::measure_depth(&undo.value, remaining).is_err() {
        return Ok(None);
    }
    let test = PatchOperation::Test(json_patch::TestOperation {
        path: edit.path.to_owned(),
        value: crate::export::copy_addition(&edit.value),
    });
    Ok(Some(Patch(vec![test, inverse])))
}

pub(super) fn invert_with_target(left: &Value, patch: &Patch) -> Result<(Patch, Value), Error> {
    delta::check_depth(left, 128)?;
    let mut shadow = Cow::Borrowed(left);
    let mut inverse = Vec::new();
    for (index, op) in patch.0.iter().enumerate() {
        // A failed leading test cannot need an inverse or a mutable snapshot.
        if let (Cow::Borrowed(source), PatchOperation::Test(test)) = (&shadow, op) {
            crate::test_standard(source, test, index, 128)?;
            continue;
        }
        let undo = record_inverse(&shadow, op, &mut inverse);
        // Validate the original step before reporting any inverse error.
        crate::apply_json_patch_step(shadow.to_mut(), op, index)?;
        undo?;
    }
    inverse.reverse();
    Ok((Patch(inverse), shadow.into_owned()))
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
        || !contains(container, path)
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
    // The container and remainder are already escaped. Reserve the entire
    // translated pointer, including up to 20 decimal digits, before copying.
    let mut translated = String::with_capacity(container.len() + 1 + 20 + remainder.len());
    translated.push_str(container);
    write!(translated, "/{index}").expect("writing to String cannot fail");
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
            // The encoded parent is already valid. Reserve enough space for
            // the separator and numeric token before copying a long path.
            let mut actual = String::with_capacity(container.as_str().len() + 1 + 20);
            actual.push_str(container.as_str());
            write!(actual, "/{index}").expect("writing to String cannot fail");
            PointerBuf::parse(actual)
                .map_err(|error| Error::new(path.as_str(), error.to_string()))?
        } else {
            path.to_owned()
        };
        return Ok(PatchOperation::Remove(RemoveOperation {
            path: actual_path,
        }));
    }
    let Value::Object(values) = parent_value else {
        return Err(Error::new(
            path.as_str(),
            "inverse destination parent is not a container",
        ));
    };
    // The parent already accounts for any array shift. Resolve only the
    // final decoded key instead of translating and traversing the full path again.
    Ok(match values.get(token.decoded().as_ref()) {
        Some(value) => replacement(path, value),
        None => PatchOperation::Remove(RemoveOperation {
            path: path.to_owned(),
        }),
    })
}
