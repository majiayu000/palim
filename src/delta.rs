use crate::{Error, pointer, text};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

// serde_json's default reader rejects its 128th nested container. Keep produced
// and imported deltas within the default wire reader's round-trip boundary.
pub(crate) const MAX_DELTA_DEPTH: usize = 127;

pub(crate) fn check_depth(value: &Value, limit: usize) -> Result<(), Error> {
    measure_depth(value, limit).map(|_| ())
}

// Callers cap limit at 128. Reject before descending past it, so this traversal
// needs bounded stack space rather than queueing every child of a wide object.
pub(crate) fn measure_depth(value: &Value, limit: usize) -> Result<usize, Error> {
    if !value.is_array() && !value.is_object() {
        return Ok(0);
    }
    if limit == 0 {
        return Err(Error::new("", "JSON nesting exceeds max_depth"));
    }
    let mut maximum = 0;
    match value {
        Value::Array(values) => {
            for child in values.iter().filter(|v| v.is_array() || v.is_object()) {
                maximum = maximum.max(measure_depth(child, limit - 1)?);
            }
        }
        Value::Object(values) => {
            for child in values.values().filter(|v| v.is_array() || v.is_object()) {
                maximum = maximum.max(measure_depth(child, limit - 1)?);
            }
        }
        _ => unreachable!(),
    }
    Ok(maximum + 1)
}

pub(crate) fn index(key: &str, path: &str) -> Result<usize, Error> {
    let value = key
        .parse::<usize>()
        .map_err(|_| Error::new(path, "invalid array index"))?;
    // Parsing already validates decimal digits and range; only a leading
    // plus or redundant zero can produce a noncanonical spelling.
    if key.starts_with('+') || (key.len() > 1 && key.starts_with('0')) {
        return Err(Error::new(path, "array index must be canonical decimal"));
    }
    Ok(value)
}
pub(crate) fn target(value: &Value, path: &str) -> Result<usize, Error> {
    value
        .as_u64()
        .and_then(|i| usize::try_from(i).ok())
        .ok_or_else(|| Error::new(path, "move destination must be a nonnegative integer"))
}
pub(crate) fn is_array(map: &Map<String, Value>) -> bool {
    map.get("_t").and_then(Value::as_str) == Some("a")
}

// With arbitrary_precision, constructing a numeric Value allocates a string.
// Borrow the fixed wire markers instead, retaining Value's exact equality
// semantics (including its distinction between numeric spellings).
#[cfg(feature = "exact-numbers")]
pub(super) fn is_marker(value: &Value, marker: usize) -> bool {
    use std::sync::LazyLock;
    static MARKERS: LazyLock<[Value; 4]> =
        LazyLock::new(|| [json!(0), json!(1), json!(2), json!(3)]);
    value == &MARKERS[marker]
}

#[cfg(not(feature = "exact-numbers"))]
pub(super) fn is_marker(value: &Value, marker: usize) -> bool {
    value == &json!(marker)
}

// These leaf tuples are valid without any path-dependent validation.
fn simple_leaf(fields: &[Value]) -> bool {
    match fields {
        [_] | [_, _] => true,
        [_, zero, marker] => is_marker(zero, 0) && is_marker(marker, 0),
        _ => false,
    }
}

fn validate_complex_leaf(fields: &[Value], path: &str) -> Result<(), Error> {
    match fields {
        [Value::String(patch), zero, marker] if is_marker(zero, 0) && is_marker(marker, 2) => {
            text::parse(patch, path).map(|_| ())
        }
        _ => Err(Error::new(path, "invalid leaf delta")),
    }
}

pub(crate) fn validate(value: &Value, path: &str, depth: usize) -> Result<(), Error> {
    if depth >= 128 {
        return Err(Error::new(path, "delta nesting exceeds 128"));
    }
    match value {
        Value::Array(fields) if simple_leaf(fields) => Ok(()),
        Value::Array(fields) => validate_complex_leaf(fields, path),
        Value::Object(map) if is_array(map) => {
            let mut destinations = BTreeSet::new();
            for (key, child) in map {
                if key == "_t" {
                    continue;
                }
                // Simple array edits only need a full diagnostic pointer
                // when their index, destination, or leaf validation fails.
                let at_index = |mut error: Error| {
                    error.path = pointer(path, key);
                    error
                };
                if let Some(old) = key.strip_prefix('_') {
                    index(old, "").map_err(at_index)?;
                    match child.as_array().map(Vec::as_slice) {
                        Some([_, zero, marker]) if is_marker(zero, 0) && is_marker(marker, 0) => {}
                        Some([_, to, marker]) if is_marker(marker, 3) => {
                            let to = target(to, "").map_err(at_index)?;
                            if !destinations.insert(to) {
                                return Err(Error::new(
                                    &pointer(path, key),
                                    "duplicate insertion destination",
                                ));
                            }
                        }
                        _ => {
                            return Err(Error::new(
                                &pointer(path, key),
                                "original indices permit only deletion or move",
                            ));
                        }
                    }
                } else {
                    let i = index(key, "").map_err(at_index)?;
                    if depth + 1 >= 128 || !child.as_array().is_some_and(|a| simple_leaf(a)) {
                        validate(child, &pointer(path, key), depth + 1)?;
                    }
                    if let Some(fields) = child.as_array() {
                        if fields.len() == 1 {
                            if !destinations.insert(i) {
                                return Err(Error::new(
                                    &pointer(path, key),
                                    "duplicate insertion destination",
                                ));
                            }
                        } else if fields.len() == 3 && is_marker(&fields[2], 0) {
                            return Err(Error::new(
                                &pointer(path, key),
                                "array deletion requires an original index",
                            ));
                        }
                    }
                }
            }
            // A moved value may also have a modification, but a new value cannot.
            Ok(())
        }
        Value::Object(map) => {
            for (key, child) in map {
                // Simple member edits have no diagnostic path to report unless
                // the validation depth limit itself is exceeded.
                match child {
                    Value::Array(fields) if depth + 1 < 128 => {
                        if !simple_leaf(fields) {
                            validate_complex_leaf(fields, &pointer(path, key))?;
                        }
                    }
                    _ => validate(child, &pointer(path, key), depth + 1)?,
                }
            }
            Ok(())
        }
        _ => Err(Error::new(path, "delta must be an object or a leaf tuple")),
    }
}

pub(crate) struct ArrayParts<'a> {
    pub removals: BTreeMap<usize, &'a Value>,
    pub additions: BTreeMap<usize, &'a Value>,
    pub moves: BTreeMap<usize, usize>, // target -> original
    pub changes: BTreeMap<usize, &'a Value>,
}
pub(crate) fn parts<'a>(map: &'a Map<String, Value>, path: &str) -> Result<ArrayParts<'a>, Error> {
    let mut result = ArrayParts {
        removals: BTreeMap::new(),
        additions: BTreeMap::new(),
        moves: BTreeMap::new(),
        changes: BTreeMap::new(),
    };
    for (key, value) in map {
        if key == "_t" {
            continue;
        }
        // Valid indices need no diagnostic pointer. Preserve the full escaped
        // path if parsing fails, including the original index prefix.
        let at_index = |mut error: Error| {
            error.path = pointer(path, key);
            error
        };
        if let Some(old) = key.strip_prefix('_') {
            let old = index(old, "").map_err(at_index)?;
            result.removals.insert(old, value);
            if value.get(2).is_some_and(|marker| is_marker(marker, 3)) {
                result
                    .moves
                    .insert(target(&value[1], "").map_err(at_index)?, old);
            }
        } else {
            let new = index(key, "").map_err(at_index)?;
            if value.as_array().is_some_and(|a| a.len() == 1) {
                result.additions.insert(new, &value[0]);
            } else {
                result.changes.insert(new, value);
            }
        }
    }
    Ok(result)
}

/// Recover the old index of a surviving item using ranks, without knowing array size.
pub(crate) fn old_index(
    new: usize,
    removed: &[usize],
    inserted: &[usize],
    path: &str,
) -> Result<usize, Error> {
    let rank = new
        .checked_sub(inserted.partition_point(|i| *i < new))
        .ok_or_else(|| Error::new(path, "inconsistent array index mapping"))?;
    let mut lo = rank;
    let mut hi = rank
        .checked_add(removed.len())
        .ok_or_else(|| Error::new(path, "array index overflow"))?;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let count = mid + 1 - removed.partition_point(|i| *i <= mid);
        if count <= rank {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    Ok(lo)
}

pub(crate) fn strip_old(value: &Value) -> Value {
    match value {
        // Preserve serde_json numeric normalization without reserializing the payload.
        Value::Array(a) if a.len() == 2 => {
            Value::Array(vec![json!(0), crate::export::copy_addition(&a[1])])
        }
        Value::Array(a) if a.len() == 3 && a[2] == json!(0) => json!([0, 0, 0]),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        if k == "_t" && v == "a" {
                            v.clone()
                        } else {
                            strip_old(v)
                        },
                    )
                })
                .collect(),
        ),
        _ => value.clone(),
    }
}

#[cfg(test)]
mod depth_tests {
    use super::*;

    #[test]
    fn bounded_traversal_keeps_exact_depth_limits_and_wide_containers() {
        std::thread::Builder::new()
            // Windows debug frames need more stack than the macOS build.
            // The assertions bound JSON depth, not platform-specific frame size.
            .stack_size(1024 * 1024)
            .spawn(|| {
                let mut value = Value::Null;
                assert_eq!(measure_depth(&value, 0).unwrap(), 0);
                for depth in 1..=140 {
                    value = if depth % 2 == 0 {
                        Value::Object([("a".into(), value)].into_iter().collect())
                    } else {
                        Value::Array(vec![value])
                    };
                    for limit in [0, 1, 127, 128] {
                        if depth <= limit {
                            assert_eq!(measure_depth(&value, limit).unwrap(), depth);
                        } else {
                            assert_eq!(
                                measure_depth(&value, limit).unwrap_err(),
                                Error::new("", "JSON nesting exceeds max_depth")
                            );
                        }
                    }
                }
                let wide = Value::Array(vec![json!({"n":1}); 10_000]);
                assert_eq!(measure_depth(&wide, 2).unwrap(), 2);
                assert!(measure_depth(&wide, 1).is_err());
            })
            .unwrap()
            .join()
            .unwrap();
    }
}

#[cfg(test)]
mod array_parts_tests {
    use super::*;

    #[test]
    fn parts_preserve_index_and_destination_error_paths() {
        for (key, entry, message) in [
            (
                "_01",
                json!([false, 0, 0]),
                "array index must be canonical decimal",
            ),
            ("_x~/", json!([false, 0, 0]), "invalid array index"),
            ("0~/", json!([false]), "invalid array index"),
            (
                "_0",
                json!([false, -1, 3]),
                "move destination must be a nonnegative integer",
            ),
        ] {
            let map = Map::from_iter([(key.to_owned(), entry)]);
            let Err(error) = parts(&map, "/parent~1") else {
                panic!("malformed parts were accepted")
            };
            assert_eq!(error.path, pointer("/parent~1", key));
            assert_eq!(error.message, message);
        }
    }
}
