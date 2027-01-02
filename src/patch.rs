use crate::{Error, delta, pointer, text};
use serde_json::{Map, Value, json};

pub(crate) fn apply(left: &Value, change: &Value, strict: bool) -> Result<Value, Error> {
    apply_borrowed(left, change, strict, None)
}
pub(crate) fn apply_owned(left: Value, change: &Value, strict: bool) -> Result<Value, Error> {
    delta::check_depth(&left, 128)?;
    apply_checked(left, change, strict, None)
}
pub(crate) fn apply_fuzzy(
    left: &Value,
    change: &Value,
    options: &crate::TextPatchOptions,
) -> Result<Value, Error> {
    apply_borrowed(left, change, true, Some(options))
}
fn apply_borrowed(
    left: &Value,
    change: &Value,
    strict: bool,
    fuzzy: Option<&crate::TextPatchOptions>,
) -> Result<Value, Error> {
    delta::check_depth(left, 128)?;
    if let Some([new]) = change.as_array().map(Vec::as_slice) {
        // A root addition also discards the old value.
        return Ok(new.clone());
    }
    if let Some([old, new]) = change.as_array().map(Vec::as_slice) {
        // Root replacement discards the input; validate it without cloning it.
        if strict && left != old {
            return Err(Error::new("", "replacement old value does not match"));
        }
        return Ok(new.clone());
    }
    if let Some([Value::String(patch), _, marker]) = change.as_array().map(Vec::as_slice) {
        if marker == &json!(2) {
            let current = left
                .as_str()
                .ok_or_else(|| Error::new("", "text patch requires a string"))?;
            // The text engines borrow their source. Avoid copying the entire
            // root only to borrow that temporary copy again.
            return apply_text_node(current, patch, "", fuzzy);
        }
    }
    if let (Value::Array(source), Value::Object(edits)) = (left, change) {
        if delta::is_array(edits) {
            return array_borrowed(source, edits, "", strict, fuzzy).map(Value::Array);
        }
    }
    if let (Value::Object(source), Value::Object(edits)) = (left, change) {
        if let Some(depth) = borrowed_object_depth(source, edits) {
            return object_borrowed(source, edits, "", strict, fuzzy, depth).map(Value::Object);
        }
    }
    apply_checked(left.clone(), change, strict, fuzzy)
}
// Keep the direct-discard path unchanged. For a single-child object chain,
// borrow only when a terminal edit discards a substantial existing string.
// Return its depth to avoid repeating the scan during nested application.
fn borrowed_object_depth(
    mut source: &Map<String, Value>,
    mut edits: &Map<String, Value>,
) -> Option<usize> {
    let mut depth = 0;
    loop {
        if delta::is_array(edits) {
            return None;
        }
        if edits.iter().any(|(key, edit)| {
            // Small descendant-only edits can be cheaper through owned
            // application. Inspect only direct string payloads, never subtrees.
            (depth == 0
                || source
                    .get(key)
                    .and_then(Value::as_str)
                    .is_some_and(|text| text.len() >= 64 * 1024))
                && match edit.as_array().map(Vec::as_slice) {
                    Some([_, _]) => true,
                    Some([_, zero, marker]) => zero == &json!(0) && marker == &json!(0),
                    _ => false,
                }
        }) {
            return Some(depth);
        }
        if edits.len() != 1 {
            return None;
        }
        let (key, edit) = edits.iter().next()?;
        source = source.get(key)?.as_object()?;
        edits = edit.as_object()?;
        depth += 1;
    }
}

fn object_borrowed(
    source: &Map<String, Value>,
    edits: &Map<String, Value>,
    path: &str,
    strict: bool,
    fuzzy: Option<&crate::TextPatchOptions>,
    descendant_depth: usize,
) -> Result<Map<String, Value>, Error> {
    // A proven single-child chain needs no placeholder/removal when the
    // original map also contains just that one existing object member.
    if descendant_depth > 0 && source.len() == 1 && edits.len() == 1 {
        if let (Some((key, Value::Object(child))), Some((edit_key, Value::Object(child_edits)))) =
            (source.iter().next(), edits.iter().next())
        {
            if key == edit_key {
                let value = object_borrowed(
                    child,
                    child_edits,
                    &pointer(path, key),
                    strict,
                    fuzzy,
                    descendant_depth - 1,
                )?;
                let mut result = Map::new();
                result.insert(key.clone(), Value::Object(value));
                return Ok(result);
            }
        }
    }
    // Keep every original key slot until its edit is processed, just as
    // owned application does. Borrow changed values so discarded payloads
    // need no owned copy. This also applies to nested object edits.
    let mut result: Map<String, Value> = source
        .iter()
        .map(|(key, value)| {
            let value = if edits.contains_key(key) {
                Value::Null
            } else {
                value.clone()
            };
            (key.clone(), value)
        })
        .collect();
    for (key, edit) in edits {
        let stored_key = result.remove_entry(key).map(|(key, _)| key);
        let child_path = pointer(path, key);
        let value = match (source.get(key), edit) {
            (Some(Value::Object(child)), Value::Object(child_edits)) if descendant_depth > 0 => {
                Some(Value::Object(object_borrowed(
                    child,
                    child_edits,
                    &child_path,
                    strict,
                    fuzzy,
                    descendant_depth - 1,
                )?))
            }
            (current, _) => apply_node(current, edit, &child_path, strict, fuzzy)?,
        };
        if let Some(value) = value {
            result.insert(stored_key.unwrap_or_else(|| key.clone()), value);
        }
    }
    Ok(result)
}

fn apply_checked(
    left: Value,
    change: &Value,
    strict: bool,
    fuzzy: Option<&crate::TextPatchOptions>,
) -> Result<Value, Error> {
    apply_node_owned(Some(left), change, "", strict, fuzzy)?.ok_or_else(|| {
        Error::new(
            "",
            "root deletion has no JSON value; use a containing object",
        )
    })
}
fn apply_node(
    left: Option<&Value>,
    change: &Value,
    path: &str,
    strict: bool,
    fuzzy: Option<&crate::TextPatchOptions>,
) -> Result<Option<Value>, Error> {
    // A moved value can be replaced before its payload is stored in the
    // inverse. Validate the borrowed old value rather than cloning a payload
    // that the replacement immediately discards.
    if let Some([old, new]) = change.as_array().map(Vec::as_slice) {
        let current =
            left.ok_or_else(|| Error::new(path, "replacement targets a missing value"))?;
        if strict && current != old {
            return Err(Error::new(path, "replacement old value does not match"));
        }
        return Ok(Some(new.clone()));
    }
    if let Some([old, zero, marker]) = change.as_array().map(Vec::as_slice) {
        if zero == &json!(0) && marker == &json!(0) {
            let current =
                left.ok_or_else(|| Error::new(path, "deletion targets a missing value"))?;
            if strict && current != old {
                return Err(Error::new(path, "deletion old value does not match"));
            }
            return Ok(None);
        }
    }
    if let Some([Value::String(patch), _, marker]) = change.as_array().map(Vec::as_slice) {
        if marker == &json!(2) {
            let current = left
                .and_then(Value::as_str)
                .ok_or_else(|| Error::new(path, "text patch requires a string"))?;
            // Borrow edited child strings just as the root text path does.
            return apply_text_node(current, patch, path, fuzzy).map(Some);
        }
    }
    if let (Some(Value::Array(source)), Value::Object(edits)) = (left, change) {
        if delta::is_array(edits) {
            return array_borrowed(source, edits, path, strict, fuzzy)
                .map(|values| Some(Value::Array(values)));
        }
    }
    if let (Some(Value::Object(source)), Value::Object(edits)) = (left, change) {
        if let Some(depth) = borrowed_object_depth(source, edits) {
            return object_borrowed(source, edits, path, strict, fuzzy, depth)
                .map(|values| Some(Value::Object(values)));
        }
    }
    apply_node_owned(left.cloned(), change, path, strict, fuzzy)
}
fn apply_node_owned(
    left: Option<Value>,
    change: &Value,
    path: &str,
    strict: bool,
    fuzzy: Option<&crate::TextPatchOptions>,
) -> Result<Option<Value>, Error> {
    match change {
        Value::Array(a) => match a.as_slice() {
            [new] => {
                if left.is_some() && !path.is_empty() {
                    return Err(Error::new(path, "addition targets an existing value"));
                }
                Ok(Some(new.clone()))
            }
            [old, new] => {
                let current =
                    left.ok_or_else(|| Error::new(path, "replacement targets a missing value"))?;
                if strict && current != *old {
                    return Err(Error::new(path, "replacement old value does not match"));
                }
                Ok(Some(new.clone()))
            }
            [old, zero, marker] if zero == &json!(0) && marker == &json!(0) => {
                let current =
                    left.ok_or_else(|| Error::new(path, "deletion targets a missing value"))?;
                if strict && current != *old {
                    return Err(Error::new(path, "deletion old value does not match"));
                }
                Ok(None)
            }
            [Value::String(patch), _, marker] if marker == &json!(2) => {
                let Some(Value::String(current)) = left else {
                    return Err(Error::new(path, "text patch requires a string"));
                };
                apply_text_node(&current, patch, path, fuzzy).map(Some)
            }
            _ => Err(Error::new(path, "invalid leaf delta")),
        },
        Value::Object(map) if delta::is_array(map) => {
            let Some(Value::Array(source)) = left else {
                return Err(Error::new(path, "array delta requires an array"));
            };
            array(source, map, path, strict, fuzzy).map(|v| Some(Value::Array(v)))
        }
        Value::Object(map) => {
            let Some(Value::Object(mut result)) = left else {
                return Err(Error::new(path, "object delta requires an object"));
            };
            for (key, child) in map {
                // Match remove/reinsert semantics while retaining the owned key.
                let (stored_key, current) = match result.remove_entry(key) {
                    Some((stored_key, current)) => (Some(stored_key), Some(current)),
                    None => (None, None),
                };
                if let Some(value) =
                    apply_node_owned(current, child, &pointer(path, key), strict, fuzzy)?
                {
                    result.insert(stored_key.unwrap_or_else(|| key.clone()), value);
                }
            }
            Ok(Some(Value::Object(result)))
        }
        _ => Err(Error::new(path, "invalid delta")),
    }
}
fn apply_text_node(
    current: &str,
    patch: &str,
    path: &str,
    fuzzy: Option<&crate::TextPatchOptions>,
) -> Result<Value, Error> {
    Ok(Value::String(match fuzzy {
        Some(options) => text::apply_fuzzy(current, patch, path, options)?,
        None => text::apply(current, patch, path)?,
    }))
}

fn array_layout(
    source: &[Value],
    parts: &delta::ArrayParts<'_>,
    path: &str,
    strict: bool,
) -> Result<usize, Error> {
    for (&index, change) in &parts.removals {
        let current = source.get(index).ok_or_else(|| {
            Error::new(&pointer(path, index), "original array index out of bounds")
        })?;
        if strict
            && (delta::is_marker(&change[2], 0) || change[0] != json!(""))
            && *current != change[0]
        {
            return Err(Error::new(
                &pointer(path, index),
                "array operation old value does not match",
            ));
        }
    }
    let len = source
        .len()
        .checked_sub(parts.removals.len())
        .and_then(|n| n.checked_add(parts.moves.len()))
        .and_then(|n| n.checked_add(parts.additions.len()))
        .ok_or_else(|| Error::new(path, "array length overflow"))?;
    for &index in parts
        .additions
        .keys()
        .chain(parts.moves.keys())
        .chain(parts.changes.keys())
    {
        if index >= len {
            return Err(Error::new(
                &pointer(path, index),
                "target array index out of bounds",
            ));
        }
    }
    Ok(len)
}

fn array_borrowed(
    source: &[Value],
    change: &Map<String, Value>,
    path: &str,
    strict: bool,
    fuzzy: Option<&crate::TextPatchOptions>,
) -> Result<Vec<Value>, Error> {
    let parts = delta::parts(change, path)?;
    let len = array_layout(source, &parts, path, strict)?;
    // Moves are already excluded from survivors by their removal entries.
    // Borrow them directly from validated source indices, so edits at their
    // destinations need not clone data that is about to be discarded.
    let mut result = Vec::with_capacity(len);
    let mut removals = parts.removals.keys().copied().peekable();
    let mut survivors = source.iter().enumerate().filter_map(|(index, value)| {
        if removals.peek() == Some(&index) {
            removals.next();
            None
        } else {
            Some(value)
        }
    });
    let mut additions = parts.additions.into_iter().peekable();
    let mut moves = parts.moves.into_iter().peekable();
    let mut changes = parts.changes.into_iter().peekable();
    for target in 0..len {
        if additions.peek().is_some_and(|(i, _)| *i == target) {
            let (_, added) = additions.next().unwrap();
            result.push(added.clone());
            continue;
        }
        let value = if let Some((_, original)) = moves.next_if(|(i, _)| *i == target) {
            &source[original]
        } else {
            survivors
                .next()
                .ok_or_else(|| Error::new(path, "array delta leaves an unfilled position"))?
        };
        let value = if changes.peek().is_some_and(|(i, _)| *i == target) {
            let (_, child) = changes.next().unwrap();
            let at = pointer(path, target);
            apply_node(Some(value), child, &at, strict, fuzzy)?
                .ok_or_else(|| Error::new(&at, "target array deletion is invalid"))?
        } else {
            value.clone()
        };
        result.push(value);
    }
    if survivors.next().is_some() {
        return Err(Error::new(path, "array delta leaves unconsumed values"));
    }
    Ok(result)
}

fn array(
    source: Vec<Value>,
    change: &Map<String, Value>,
    path: &str,
    strict: bool,
    fuzzy: Option<&crate::TextPatchOptions>,
) -> Result<Vec<Value>, Error> {
    let parts = delta::parts(change, path)?;
    let len = array_layout(&source, &parts, path, strict)?;
    array_owned(source, parts, len, path, strict, fuzzy)
}

fn array_owned(
    source: Vec<Value>,
    parts: delta::ArrayParts<'_>,
    len: usize,
    path: &str,
    strict: bool,
    fuzzy: Option<&crate::TextPatchOptions>,
) -> Result<Vec<Value>, Error> {
    // Compact in place for deletions. With insertions, reuse the buffer
    // only for an exact fit: no growth or retention of spare capacity.
    if parts.moves.is_empty() && (parts.additions.is_empty() || source.capacity() == len) {
        let mut source = source;
        if !parts.removals.is_empty() {
            let mut removals = parts.removals.keys().copied().peekable();
            let mut index = 0;
            source.retain(|_| {
                let keep = removals.peek() != Some(&index);
                if !keep {
                    removals.next();
                }
                index += 1;
                keep
            });
        }
        if !parts.additions.is_empty() {
            // Fill backwards so each survivor moves at most once, into
            // a vacant slot. The prefix before the first addition stays put.
            let mut read = source.len();
            source.resize(len, Value::Null);
            let mut write = len;
            for (index, added) in parts.additions.into_iter().rev() {
                while write > index + 1 {
                    read -= 1;
                    write -= 1;
                    source.swap(read, write);
                }
                source[index] = added.clone();
                write = index;
            }
        }
        for (index, child) in parts.changes {
            let at = pointer(path, index);
            let slot = &mut source[index];
            *slot = apply_node_owned(Some(slot.take()), child, &at, strict, fuzzy)?
                .ok_or_else(|| Error::new(&at, "target array deletion is invalid"))?;
        }
        return Ok(source);
    }
    // Every move has a unique original index in removals. Skip those
    // indices when walking survivors and take moved values directly from
    // the validated source, without building another map of payloads.
    let mut source = source;
    if parts.removals.len() > parts.moves.len() {
        for (&old, edit) in &parts.removals {
            if delta::is_marker(&edit[2], 0) {
                source[old] = Value::Null;
            }
        }
    }
    let mut removals = parts.removals.keys().copied().peekable();
    let mut survivors = (0..source.len()).filter(|index| removals.next_if_eq(index).is_none());
    let mut moves = parts.moves.into_iter().peekable();
    let mut result = Vec::with_capacity(len);
    for index in 0..len {
        let base = if let Some(added) = parts.additions.get(&index) {
            (*added).clone()
        } else {
            let original = if let Some((_, old)) = moves.next_if(|(target, _)| *target == index) {
                old
            } else {
                survivors
                    .next()
                    .ok_or_else(|| Error::new(path, "array delta leaves an unfilled position"))?
            };
            source[original].take()
        };
        let value = if let Some(child) = parts.changes.get(&index) {
            apply_node_owned(Some(base), child, &pointer(path, index), strict, fuzzy)?.ok_or_else(
                || Error::new(&pointer(path, index), "target array deletion is invalid"),
            )?
        } else {
            base
        };
        result.push(value);
    }
    if survivors.next().is_some() {
        return Err(Error::new(path, "array delta leaves unconsumed values"));
    }
    Ok(result)
}

// Simple reversible leaf edits cannot emit a path-dependent error.
fn invert_simple_leaf(change: &Value) -> Option<Value> {
    match change.as_array()?.as_slice() {
        [new] => Some(json!([new, 0, 0])),
        [old, new] => Some(json!([new, old])),
        [old, _, marker] if marker == &json!(0) => Some(json!([old])),
        _ => None,
    }
}

fn invert_child(change: &Value, parent: &str, key: impl std::fmt::Display) -> Result<Value, Error> {
    match invert_simple_leaf(change) {
        Some(value) => Ok(value),
        None => invert(change, &pointer(parent, key)),
    }
}

pub(crate) fn invert(change: &Value, path: &str) -> Result<Value, Error> {
    if let Some(value) = invert_simple_leaf(change) {
        return Ok(value);
    }
    match change {
        Value::Array(a) => match a.as_slice() {
            [Value::String(patch), _, marker] if marker == &json!(2) => {
                Ok(json!([text::reverse(patch, path)?, 0, 2]))
            }
            _ => Err(Error::new(path, "invalid leaf delta")),
        },
        Value::Object(map) if delta::is_array(map) => {
            let parts = delta::parts(map, path)?;
            // Only edits to surviving, non-moved items need rank mapping.
            // Pure structural edits and moved-item edits already carry indices.
            let (removed, inserted) = if parts
                .changes
                .keys()
                .any(|new| !parts.moves.contains_key(new))
            {
                let removed: Vec<_> = parts.removals.keys().copied().collect();
                let mut inserted: Vec<_> = parts
                    .additions
                    .keys()
                    .chain(parts.moves.keys())
                    .copied()
                    .collect();
                inserted.sort_unstable();
                (removed, inserted)
            } else {
                (Vec::new(), Vec::new())
            };
            let mut result = Map::new();
            result.insert("_t".into(), json!("a"));
            for (&old, child) in &parts.removals {
                if delta::is_marker(&child[2], 3) {
                    let new = delta::target(&child[1], path)?;
                    let moved_value = if child[0] != json!("") {
                        if let Some(edit) = parts.changes.get(&new) {
                            apply_node(Some(&child[0]), edit, &pointer(path, new), true, None)?
                                .ok_or_else(|| Error::new(path, "moved value cannot be deleted"))?
                        } else {
                            child[0].clone()
                        }
                    } else {
                        json!("")
                    };
                    result.insert(
                        format!("_{new}"),
                        Value::Array(vec![moved_value, old.into(), 3.into()]),
                    );
                } else {
                    result.insert(old.to_string(), json!([child[0]]));
                }
            }
            for (&new, child) in &parts.additions {
                result.insert(format!("_{new}"), json!([child, 0, 0]));
            }
            for (&new, child) in &parts.changes {
                let old = match parts.moves.get(&new) {
                    Some(old) => *old,
                    None => delta::old_index(new, &removed, &inserted, path)?,
                };
                result.insert(old.to_string(), invert_child(child, path, new)?);
            }
            Ok(Value::Object(result))
        }
        Value::Object(map) => {
            let result = map
                .iter()
                .map(|(key, child)| invert_child(child, path, key).map(|v| (key.clone(), v)))
                .collect::<Result<_, _>>()?;
            Ok(Value::Object(result))
        }
        _ => Err(Error::new(path, "invalid delta")),
    }
}
