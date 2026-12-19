//! Standard operations for disjoint primitive arrays.
use super::child;
use crate::Error;
use json_patch::{
    AddOperation, Patch, PatchOperation, RemoveOperation, ReplaceOperation, jsonptr::PointerBuf,
};
use serde_json::Value;
use std::collections::HashSet;

// Standard generation need not construct reversible tuples when no
// primitive item can survive. Containers and caller-defined pairing stay on
// the native matching path. Check the first target before allocating a set so
// that common reorders usually return immediately.
pub(crate) fn disjoint_array_patch(
    left: &Value,
    right: &Value,
    positional: bool,
) -> Result<Option<Patch>, Error> {
    let (Some(source), Some(target)) = (left.as_array(), right.as_array()) else {
        return Ok(None);
    };
    if let Some(first) = target.first() {
        if first.is_array() || first.is_object() || source.contains(first) {
            return Ok(None);
        }
    }
    if let Some(first) = source.first() {
        if first.is_array() || first.is_object() || target.contains(first) {
            return Ok(None);
        }
    }
    if source
        .iter()
        .chain(target)
        .any(|value| value.is_array() || value.is_object())
    {
        return Ok(None);
    }
    crate::diff::check_array_capacity(source, target, "")?;
    let (smaller, larger) = if source.len() <= target.len() {
        (source, target)
    } else {
        (target, source)
    };
    if !smaller.is_empty() {
        let originals: HashSet<_> = smaller.iter().collect();
        if larger.iter().any(|value| originals.contains(value)) {
            return Ok(None);
        }
    }
    let mut output = Vec::new();
    if positional {
        replace_disjoint(source, target, &PointerBuf::new(), &mut output);
    } else {
        output.reserve(source.len() + target.len());
        for index in (0..source.len()).rev() {
            output.push(PatchOperation::Remove(RemoveOperation {
                path: child(&PointerBuf::new(), index),
            }));
        }
        for (index, value) in target.iter().enumerate() {
            output.push(PatchOperation::Add(AddOperation {
                path: child(&PointerBuf::new(), index),
                value: value.clone(),
            }));
        }
    }
    Ok(Some(Patch(output)))
}

pub(super) fn replace_disjoint(
    source: &[Value],
    target: &[Value],
    path: &PointerBuf,
    out: &mut Vec<PatchOperation>,
) {
    let overlap = source.len().min(target.len());
    out.reserve(source.len().max(target.len()));
    for (index, value) in target.iter().take(overlap).enumerate() {
        out.push(PatchOperation::Replace(ReplaceOperation {
            path: child(path, index),
            value: value.clone(),
        }));
    }
    for index in (overlap..source.len()).rev() {
        out.push(PatchOperation::Remove(RemoveOperation {
            path: child(path, index),
        }));
    }
    for (index, value) in target.iter().enumerate().skip(overlap) {
        out.push(PatchOperation::Add(AddOperation {
            path: child(path, index),
            value: value.clone(),
        }));
    }
}
