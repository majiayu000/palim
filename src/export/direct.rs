use super::{copy_addition, walk};
use crate::{Error, delta};
use json_patch::{
    AddOperation, Patch, PatchOperation, RemoveOperation, ReplaceOperation, jsonptr::PointerBuf,
};
use serde_json::Value;

// Generate objects directly; only arrays and unsorted Map backends construct
// a local native delta. Projection filters use the whole native path instead.
pub(crate) fn direct_patch(
    left: &Value,
    right: &Value,
    matching: &crate::DiffOptions,
    options: &crate::JsonPatchOptions,
    input_depth: usize,
) -> Result<Patch, Error> {
    if left == right {
        return Ok(Patch::default());
    }
    let mut direct = Direct {
        matching,
        replace_disjoint: !options.factorize && !options.tests,
        positional_reorders: !options.factorize
            && !options.rationalize
            && !options.tests
            && matching.detect_moves
            && matching.array_item_matcher.is_none()
            && matching.node_filter.is_none()
            && matching.property_filter.is_none(),
        // A native leaf tuple adds at most one container to the input depth.
        bounded_delta: input_depth < delta::MAX_DELTA_DEPTH,
        operations: Vec::new(),
    };
    let depth_error = direct.walk_changed(left, right, &mut PointerBuf::new(), 0)?;
    if let Some(error) = depth_error {
        return Err(error);
    }
    Ok(Patch(direct.operations))
}

struct Direct<'a> {
    matching: &'a crate::DiffOptions,
    replace_disjoint: bool,
    positional_reorders: bool,
    bounded_delta: bool,
    operations: Vec<PatchOperation>,
}

fn check_leaf_depth(depth: usize, values: &[&Value]) -> Result<(), Error> {
    if depth >= delta::MAX_DELTA_DEPTH {
        return Err(Error::new("", "JSON nesting exceeds max_depth"));
    }
    for value in values {
        if value.is_array() || value.is_object() {
            delta::check_depth(value, delta::MAX_DELTA_DEPTH - depth - 1)?;
        }
    }
    Ok(())
}

impl Direct<'_> {
    fn native(
        &mut self,
        left: &Value,
        right: &Value,
        path: &PointerBuf,
        depth: usize,
    ) -> Result<Option<Error>, Error> {
        let change = match (left, right) {
            (Value::Array(source), Value::Array(target))
                if self.positional_reorders && self.bounded_delta =>
            {
                crate::diff::array_for_patch(
                    source,
                    target,
                    self.matching,
                    path,
                    &mut self.operations,
                )?
            }
            _ => crate::diff::node(left, right, self.matching, path.as_str())?,
        };
        let Some(change) = change else {
            return Ok(None);
        };
        let depth_error = if self.bounded_delta {
            None
        } else {
            delta::check_depth(&change, delta::MAX_DELTA_DEPTH.saturating_sub(depth)).err()
        };
        walk(
            left,
            right,
            &change,
            path,
            &mut self.operations,
            self.replace_disjoint,
        )?;
        Ok(depth_error)
    }

    fn walk_changed(
        &mut self,
        left: &Value,
        right: &Value,
        path: &mut PointerBuf,
        depth: usize,
    ) -> Result<Option<Error>, Error> {
        match (left, right) {
            (Value::Array(_), Value::Array(_)) => self.native(left, right, path, depth),
            (Value::Object(source), Value::Object(target)) => {
                // serde_json's downstream preserve_order feature can substitute
                // an insertion-ordered Map. Retain native ordering for that case.
                if !source.keys().is_sorted() || !target.keys().is_sorted() {
                    return self.native(left, right, path, depth);
                }
                let mut source = source.iter().peekable();
                let mut target = target.iter().peekable();
                let mut depth_error = None;
                loop {
                    let order = match (source.peek(), target.peek()) {
                        (Some((old, _)), Some((new, _))) => old.cmp(new),
                        (Some(_), None) => std::cmp::Ordering::Less,
                        (None, Some(_)) => std::cmp::Ordering::Greater,
                        (None, None) => break,
                    };
                    let (key, old, new) = match order {
                        std::cmp::Ordering::Less => {
                            let (key, old) = source.next().unwrap();
                            (key, Some(old), None)
                        }
                        std::cmp::Ordering::Greater => {
                            let (key, new) = target.next().unwrap();
                            (key, None, Some(new))
                        }
                        std::cmp::Ordering::Equal => {
                            let (key, old) = source.next().unwrap();
                            let (_, new) = target.next().unwrap();
                            (key, Some(old), Some(new))
                        }
                    };
                    // An equal pair cannot emit an operation or a depth error.
                    // Skip encoding its key in the JSON Pointer.
                    if matches!((old, new), (Some(old), Some(new)) if old == new) {
                        continue;
                    }
                    path.push_back(key.as_str());
                    // Delay wire-depth failures until all matching callbacks have
                    // run, as in the full native diff followed by depth checking.
                    let child_error = match (old, new) {
                        (Some(old), Some(new)) => self.walk_changed(old, new, path, depth + 1)?,
                        (Some(old), None) => {
                            let error = if self.bounded_delta {
                                None
                            } else {
                                check_leaf_depth(depth + 1, &[old]).err()
                            };
                            self.operations
                                .push(PatchOperation::Remove(RemoveOperation {
                                    path: path.clone(),
                                }));
                            error
                        }
                        (None, Some(new)) => {
                            let error = if self.bounded_delta {
                                None
                            } else {
                                check_leaf_depth(depth + 1, &[new]).err()
                            };
                            self.operations.push(PatchOperation::Add(AddOperation {
                                path: path.clone(),
                                value: copy_addition(new),
                            }));
                            error
                        }
                        (None, None) => unreachable!("key came from one of the objects"),
                    };
                    depth_error = depth_error.or(child_error);
                    path.pop_back();
                }
                Ok(depth_error)
            }
            _ => {
                let error = if self.bounded_delta {
                    None
                } else {
                    check_leaf_depth(depth, &[left, right]).err()
                };
                self.operations
                    .push(PatchOperation::Replace(ReplaceOperation {
                        path: path.clone(),
                        value: right.clone(),
                    }));
                Ok(error)
            }
        }
    }
}
