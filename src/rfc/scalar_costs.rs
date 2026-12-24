use serde_json::Value;
use std::collections::HashMap;

#[derive(Hash, PartialEq, Eq)]
enum ScalarKey<'a> {
    Null,
    Bool(bool),
    Number(crate::numbers::NumberKey<'a>),
}

fn scalar_key(value: &Value) -> Option<ScalarKey<'_>> {
    Some(match value {
        Value::Null => ScalarKey::Null,
        Value::Bool(value) => ScalarKey::Bool(*value),
        Value::String(_) => return None,
        Value::Number(value) => ScalarKey::Number(crate::numbers::number_key(value)),
        Value::Array(_) | Value::Object(_) => return None,
    })
}

#[derive(Default)]
pub(super) struct ScalarCosts {
    strings: HashMap<String, usize>,
    other: HashMap<ScalarKey<'static>, usize>,
}

impl ScalarCosts {
    pub(super) fn get(&self, value: &Value) -> Option<usize> {
        match value {
            Value::String(text) => self.strings.get(text.as_str()).copied(),
            other => self.other.get(&scalar_key(other)?).copied(),
        }
    }

    pub(super) fn record(&mut self, value: &Value, prefix: usize) {
        if let Value::String(text) = value {
            // Only the first occurrence needs a copy. The minimum must still
            // be updated when a shorter path contains the same value.
            if let Some(cost) = self.strings.get_mut(text.as_str()) {
                *cost = (*cost).min(prefix);
            } else {
                self.strings.insert(text.clone(), prefix);
            }
        } else if let Some(key) = scalar_key(value) {
            // Exact decimal keys can borrow their digits for lookup. Only
            // construct an owned key when inserting or lowering its cost.
            if self.other.get(&key).is_some_and(|cost| *cost <= prefix) {
                return;
            }
            let owned = match key {
                ScalarKey::Null => ScalarKey::Null,
                ScalarKey::Bool(value) => ScalarKey::Bool(value),
                ScalarKey::Number(number) => ScalarKey::Number(number.into_owned()),
            };
            self.other.insert(owned, prefix);
        }
    }
}
