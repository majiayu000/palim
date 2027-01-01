use crate::{Error, delta::check_depth};
use serde_json::{Map, Value};

const MAX_DEPTH: usize = 128;

/// Apply an RFC 7396 JSON Merge Patch without changing the source.
///
/// Object members with null patch values are removed. Other members are merged
/// recursively; an object patch treats a non-object source as an empty object.
/// A non-object patch replaces the entire source, including a root null patch.
/// Source and patch nesting must not exceed 128 containers.
pub fn merge_patch(source: &Value, patch: &Value) -> Result<Value, Error> {
    check_depth(source, MAX_DEPTH)?;
    check_depth(patch, MAX_DEPTH)?;
    Ok(apply_borrowed(source, patch))
}

fn apply_borrowed(source: &Value, patch: &Value) -> Value {
    let (Value::Object(previous), Value::Object(changes)) = (source, patch) else {
        let mut result = Value::Null;
        apply(&mut result, patch);
        return result;
    };

    // When every original member is removed and none are added, do not
    // allocate the intermediate member slots just to remove them.
    if !previous.is_empty()
        && changes.len() >= previous.len()
        && changes.values().all(Value::is_null)
        && previous.keys().all(|key| changes.contains_key(key))
    {
        return Value::Object(Map::new());
    }

    // Deleting only a suffix of the original key order cannot reorder
    // any retained key, even when serde_json uses insertion-ordered maps
    // with swap-removal. Clone just the retained prefix in that case.
    if changes.len() > 1
        && previous
            .keys()
            .next_back()
            .is_some_and(|key| changes.get(key).is_some_and(Value::is_null))
        && changes.values().all(Value::is_null)
    {
        let suffix = previous
            .keys()
            .rev()
            .take_while(|key| changes.contains_key(*key))
            .count();
        let prefix = previous.len() - suffix;
        if previous
            .keys()
            .take(prefix)
            .all(|key| !changes.contains_key(key))
        {
            return Value::Object(
                previous
                    .iter()
                    .take(prefix)
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
            );
        }
    }

    // Reserve existing slots without cloning values the patch changes. Apply
    // removals in patch order to preserve Map::remove's ordering behavior.
    let mut result: Map<String, Value> = previous
        .iter()
        .map(|(key, old)| {
            let value = if changes.contains_key(key) {
                Value::Null
            } else {
                old.clone()
            };
            (key.clone(), value)
        })
        .collect();
    for (key, change) in changes {
        if change.is_null() {
            result.remove(key);
        } else {
            let value = apply_borrowed(previous.get(key).unwrap_or(&Value::Null), change);
            if let Some(slot) = result.get_mut(key) {
                *slot = value;
            } else {
                result.insert(key.clone(), value);
            }
        }
    }
    Value::Object(result)
}

/// Apply an RFC 7396 merge patch atomically to a mutable source.
///
/// On error the source is unchanged. Both inputs are validated before
/// applying changes to the source.
pub fn merge_patch_in_place(source: &mut Value, patch: &Value) -> Result<(), Error> {
    check_depth(source, MAX_DEPTH)?;
    check_depth(patch, MAX_DEPTH)?;
    apply(source, patch);
    Ok(())
}

/// Generate an RFC 7396 merge patch transforming left into right.
///
/// Null in an object patch means deletion, so a newly added null-valued object
/// member or an existing member changed to null cannot be represented. Those
/// cases return an error at the affected JSON Pointer. Unchanged null members,
/// root null replacements, and nulls inside replaced arrays are supported.
/// Unchanged object roots yield `{}`; unchanged non-object roots yield that
/// same value, because applying `{}` would turn them into an object.
pub fn diff_merge_patch(left: &Value, right: &Value) -> Result<Value, Error> {
    check_depth(left, MAX_DEPTH)?;
    check_depth(right, MAX_DEPTH)?;
    difference(left, right, None)
}

/// Compose two RFC 7396 merge patches for every possible source document.
///
/// The result has the same effect as applying first and then second. RFC 7396
/// cannot encode every composition: an object patch following a replacement
/// or deletion must discard unknown source members, while a single object
/// patch would preserve them. Such compositions return an error at the first
/// unrepresentable node rather than silently changing their meaning.
pub fn compose_merge_patches(first: &Value, second: &Value) -> Result<Value, Error> {
    check_depth(first, MAX_DEPTH)?;
    check_depth(second, MAX_DEPTH)?;
    compose(first, second, None)
}

fn apply(target: &mut Value, patch: &Value) {
    let Value::Object(changes) = patch else {
        // Equal-byte-length string replacements fit the existing allocation.
        // Keep the old behavior for shorter replacements so large discarded
        // buffers are not retained, and for longer replacements.
        if let (Value::String(current), Value::String(next)) = (&mut *target, patch) {
            if current.len() == next.len() {
                if current != next {
                    current.clone_from(next);
                }
                return;
            }
        }
        // Equal-size arrays with a full backing vector can replace each
        // element exactly while reusing the outer allocation. Do not retain
        // excess capacity or alter shorter/longer replacement behavior.
        if let (Value::Array(current), Value::Array(next)) = (&mut *target, patch) {
            if current.len() == next.len() && current.capacity() == current.len() {
                // Array elements are literal replacements, not recursive
                // merge patches. Reuse full string buffers only; never keep
                // spare capacity from an oversized previous element.
                for (slot, replacement) in current.iter_mut().zip(next) {
                    match (slot, replacement) {
                        (Value::String(old), Value::String(new))
                            if old.len() == new.len() && old.capacity() == old.len() =>
                        {
                            if old != new {
                                old.clone_from(new);
                            }
                        }
                        (slot, value) => slot.clone_from(value),
                    }
                }
                return;
            }
        }
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Map::new());
    }
    if let Value::Object(values) = target {
        for (key, change) in changes {
            if change.is_null() {
                values.remove(key);
            } else if let Some(value) = values.get_mut(key) {
                apply(value, change);
            } else {
                let mut value = Value::Null;
                apply(&mut value, change);
                values.insert(key.clone(), value);
            }
        }
    }
}

fn difference(left: &Value, right: &Value, path: Option<&Segment<'_>>) -> Result<Value, Error> {
    let Value::Object(target) = right else {
        return Ok(right.clone());
    };
    let source = left.as_object();
    let mut changes = Map::new();
    if let Some(source) = source {
        for key in source.keys() {
            if !target.contains_key(key) {
                changes.insert(key.clone(), Value::Null);
            }
        }
    }
    for (key, value) in target {
        let previous = source.and_then(|values| values.get(key));
        if previous == Some(value) {
            continue;
        }
        if value.is_null() {
            return Err(Error {
                path: escaped_path(Some(&Segment { key, parent: path })),
                message: "RFC 7396 cannot assign null to an object member; null means deletion"
                    .into(),
            });
        }
        let patch = if value.is_object() {
            difference(
                previous.unwrap_or(&Value::Null),
                value,
                Some(&Segment { key, parent: path }),
            )?
        } else {
            value.clone()
        };
        changes.insert(key.clone(), patch);
    }
    Ok(Value::Object(changes))
}

fn compose(first: &Value, second: &Value, path: Option<&Segment<'_>>) -> Result<Value, Error> {
    let Value::Object(next) = second else {
        return Ok(second.clone());
    };
    let Value::Object(previous) = first else {
        return Err(Error {
            path: escaped_path(path),
            message: "RFC 7396 cannot compose an object patch after a replacement or deletion for every source".into(),
        });
    };
    // An empty second object leaves an object patch unchanged.
    if next.is_empty() {
        return Ok(first.clone());
    }
    // An empty first object performs the same object coercion as next,
    // so the second object patch is already the composition. Clone its
    // map directly instead of rebuilding and looking up every member.
    if previous.is_empty() {
        return Ok(second.clone());
    }
    // Reserve existing keys in their original order, but do not copy a
    // value that the second patch will replace or recursively compose.
    let mut combined: Map<String, Value> = previous
        .iter()
        .map(|(key, value)| {
            let value = if next.contains_key(key) {
                Value::Null
            } else {
                value.clone()
            };
            (key.clone(), value)
        })
        .collect();
    for (key, value) in next {
        let merged = match previous.get(key) {
            Some(old) if value.is_object() => {
                compose(old, value, Some(&Segment { key, parent: path }))?
            }
            _ => value.clone(),
        };
        // Null remains a deletion instruction. Keep the existing owned key
        // (and its position for insertion-ordered maps) when replacing a value.
        if let Some(slot) = combined.get_mut(key) {
            *slot = merged;
        } else {
            combined.insert(key.clone(), merged);
        }
    }
    Ok(Value::Object(combined))
}

// Each recursive call lends its segment to the next one. Successful
// operations never need heap storage for the diagnostic path.
struct Segment<'a> {
    key: &'a str,
    parent: Option<&'a Segment<'a>>,
}

fn escaped_path(mut segment: Option<&Segment<'_>>) -> String {
    // The public entry points have already checked the 128-container limit.
    let mut keys = [""; MAX_DEPTH];
    let mut start = keys.len();
    while let Some(current) = segment {
        start -= 1;
        keys[start] = current.key;
        segment = current.parent;
    }
    let path = &keys[start..];
    let bytes = path
        .iter()
        .map(|key| 1 + key.len() + key.bytes().filter(|b| matches!(b, b'~' | b'/')).count())
        .sum();
    let mut escaped = String::with_capacity(bytes);
    for key in path.iter() {
        escaped.push('/');
        for ch in key.chars() {
            match ch {
                '~' => escaped.push_str("~0"),
                '/' => escaped.push_str("~1"),
                _ => escaped.push(ch),
            }
        }
    }
    escaped
}
