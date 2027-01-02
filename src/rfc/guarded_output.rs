use super::{invalidate_guards, unique_guard_values};
use crate::{Error, Patch, PatchOperation};
use foldhash::{HashSet, HashSetExt};
use serde_json::Value;
use std::collections::BTreeSet;

pub(super) fn guard_generated(left: &Value, patch: Patch) -> Result<Patch, Error> {
    if let Some(originals) =
        replacement_sources(left, &patch).or_else(|| removal_sources(left, &patch))
    {
        let mut output = Vec::with_capacity(patch.0.len() * 2);
        for (op, original) in patch.0.into_iter().zip(originals) {
            output.push(PatchOperation::Test(json_patch::TestOperation {
                path: op.path().to_owned(),
                value: crate::export::copy_addition(original),
            }));
            output.push(op);
        }
        return Ok(Patch(output));
    }
    guard(left.clone(), patch)
}

// Distinct scalar leaves cannot be ancestors of each other. Replacing
// them with scalars neither shifts indices nor increases the checked input
// depth, so each guard reads the original value. All other cases retain
// sequential replay, including repeated writes and overlapping containers.
// A single replacement is also independent of replay, even when its source
// or payload is a container: resolve the original slot and bound the inserted
// subtree by the same depth limit. Leave failures to the normal replay so its
// error reporting and ordering remain unchanged.
fn replacement_sources<'a>(left: &'a Value, patch: &Patch) -> Option<Vec<&'a Value>> {
    if let [PatchOperation::Replace(edit)] = patch.0.as_slice() {
        let old = edit.path.resolve(left).ok()?;
        let path_depth = edit
            .path
            .as_str()
            .bytes()
            .filter(|byte| *byte == b'/')
            .count();
        let remaining = 128usize.checked_sub(path_depth)?;
        crate::delta::measure_depth(&edit.value, remaining).ok()?;
        return Some(vec![old]);
    }
    if !patch.0.iter().all(|op| {
        matches!(op, PatchOperation::Replace(edit)
        if !edit.value.is_object() && !edit.value.is_array())
    }) {
        return None;
    }
    let mut seen = HashSet::new();
    patch
        .0
        .iter()
        .map(|op| {
            let old = op.path().resolve(left).ok()?;
            if old.is_object() || old.is_array() || !seen.insert(std::ptr::from_ref(old)) {
                return None;
            }
            Some(old)
        })
        .collect()
}

// Removing disjoint object members neither shifts array positions nor
// changes any other removed member. Resolve every original guard source
// before emitting anything. Pointer identity also rules out aliasing,
// repeated removals and ancestor/descendant pairs.
fn removal_sources<'a>(left: &'a Value, patch: &Patch) -> Option<Vec<&'a Value>> {
    if !patch
        .0
        .iter()
        .all(|op| matches!(op, PatchOperation::Remove(_)))
    {
        return None;
    }
    let mut removed = HashSet::new();
    let originals: Vec<_> = patch
        .0
        .iter()
        .map(|op| {
            let path = op.path();
            if !path.parent()?.resolve(left).ok()?.is_object() {
                return None;
            }
            let old = path.resolve(left).ok()?;
            removed.insert(std::ptr::from_ref(old)).then_some(old)
        })
        .collect::<Option<_>>()?;
    for op in &patch.0 {
        // Walk once from root to leaf, using jsonptr's own token decode
        // and array index rules. Checking the current node before consuming
        // each token checks all ancestors, not the removal target itself.
        let mut value = left;
        for token in op.path().tokens() {
            if removed.contains(&std::ptr::from_ref(value)) {
                return None;
            }
            value = match value {
                Value::Object(object) => object.get(token.decoded().as_ref())?,
                Value::Array(array) => {
                    array.get(token.to_index().ok()?.for_len(array.len()).ok()?)?
                }
                _ => return None,
            };
        }
    }
    Some(originals)
}

pub(super) fn guard(mut shadow: Value, patch: Patch) -> Result<Patch, Error> {
    let mut output = Vec::new();
    let mut tested = BTreeSet::new();
    for (index, op) in patch.0.into_iter().enumerate() {
        for (path, value) in unique_guard_values(&shadow, &op, &mut tested)?
            .into_iter()
            .flatten()
        {
            // Keep the existing payload serialization, including Number's
            // normalization, without building and dismantling an outer map.
            let value = crate::export::copy_addition(value);
            let path = json_patch::jsonptr::PointerBuf::parse(path)
                .map_err(|error| Error::new("", error.to_string()))?;
            output.push(PatchOperation::Test(json_patch::TestOperation {
                path,
                value,
            }));
        }
        invalidate_guards(&shadow, &op, &mut tested);
        crate::apply_json_patch_step(&mut shadow, &op, index)?;
        output.push(op);
    }
    Ok(Patch(output))
}

#[cfg(test)]
mod tests {
    use super::super::{JsonPatchOptions, optimize};
    use super::*;
    use serde_json::json;

    #[test]
    fn leaf_guards_match_replay_including_repeated_writes() {
        let left = json!({"a/~":[1,1]});
        let options = JsonPatchOptions {
            tests: true,
            factorize: false,
            rationalize: false,
        };
        for second in ["/a~1~0/0", "/a~1~0/1", "/a~1~0/2", "/a~1~0"] {
            let edits = serde_json::from_value::<Patch>(json!([
                {"op":"replace", "path":"/a~1~0/0", "value":2},
                {"op":"replace", "path":second, "value":3}
            ]))
            .unwrap();
            let expected = guard(left.clone(), edits.clone());
            let actual = optimize(&left, &Value::Null, edits, &options);
            assert_eq!(actual, expected, "{second}");
        }
    }

    #[test]
    fn removal_guard_paths_match_sequential_replay() {
        let left = json!({"a/~":{"x":1,"y":2},"arr":[{"x":3},{"x":4}], "": {"x":5}});
        for paths in [
            vec!["/a~1~0/x", "/a~1~0/y"],
            vec!["/a~1~0", "/a~1~0/x"],
            vec!["/a~1~0/x", "/a~1~0"],
            vec!["/a~1~0/x", "/a~1~0/x"],
            vec!["/arr/0", "/arr/0/x"],
            vec!["/arr/0/x", "/arr/1/x"],
            vec!["/arr/0", "/arr/1"],
            vec!["/arr/01/x", "/arr/1/x"],
            vec!["/arr/-/x", "/arr/1/x"],
            vec!["//x", "/a~1~0/y"],
            vec!["/missing", "/a~1~0/x"],
            vec![""],
        ] {
            let edits = serde_json::from_value::<Patch>(Value::Array(
                paths
                    .iter()
                    .map(|path| json!({"op":"remove","path":path}))
                    .collect(),
            ))
            .unwrap();
            assert_eq!(
                guard_generated(&left, edits.clone()),
                guard(left.clone(), edits),
                "{paths:?}"
            );
        }
    }
}
