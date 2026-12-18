//! An object hash on a document does not apply to scalar lists inside it.
use palim::{CompareOptions, compare};
use serde_json::{Value, json};
use std::sync::Arc;

fn keyed() -> CompareOptions {
    CompareOptions {
        object_hash: Some(Arc::new(|value, _| {
            assert!(value.is_object() || value.is_array());
            value.get("id").map(Value::to_string)
        })),
        ..Default::default()
    }
}

#[test]
fn nested_scalar_lists_fit_a_linear_comparison_budget() {
    let tags: Vec<_> = (0..256).map(|i| format!("tag-{}", i % 16)).collect();
    let mut changed = tags.clone();
    changed.rotate_left(1);
    let left = json!([{"id": "item", "tags": tags}]);
    let right = json!([{"id": "item", "tags": changed}]);
    let options = CompareOptions {
        max_comparisons: Some(4 * tags.len()),
        ..keyed()
    };
    let report = compare(&left, &right, &options).unwrap();
    assert_eq!(report.moves.len(), tags.len());
    assert!(report.differences.is_empty());
    let unordered = CompareOptions {
        unordered: Some(Arc::new(|path| path == "/0/tags")),
        ..options
    };
    let report = compare(&left, &right, &unordered).unwrap();
    assert!(report.moves.is_empty());
    assert_eq!(report.similarity, 1.0);
}

#[test]
fn scalar_pairing_keeps_fifo_and_multiplicity() {
    let before = json!(["a", true, null, "a", "1", "b", false, "x"]);
    let after = json!([true, "a", null, "a", "b", false, true]);
    for unordered in [false, true] {
        let options = CompareOptions {
            unordered: Some(Arc::new(move |_| unordered)),
            ..keyed()
        };
        let fast = compare(&before, &after, &options).unwrap();
        // A callback forces the general matching path, retaining normal equality.
        let reference = compare(
            &before,
            &after,
            &CompareOptions {
                custom_equal: Some(Arc::new(|_, _, _| None)),
                ..options
            },
        )
        .unwrap();
        assert_eq!(fast.moves, reference.moves);
        assert_eq!(fast.differences, reference.differences);
        assert_eq!(fast.similarity, reference.similarity);
    }
}

#[test]
fn scalar_matching_still_respects_non_exact_rules() {
    let tolerant = CompareOptions {
        absolute_tolerance: 0.1,
        ..keyed()
    };
    assert_eq!(
        compare(&json!([1]), &json!([1.05]), &tolerant)
            .unwrap()
            .similarity,
        1.0,
    );
    let folded = CompareOptions {
        custom_equal: Some(Arc::new(|_, a, b| {
            Some(a.as_str()?.eq_ignore_ascii_case(b.as_str()?))
        })),
        ..keyed()
    };
    assert_eq!(
        compare(&json!(["A"]), &json!(["a"]), &folded)
            .unwrap()
            .similarity,
        1.0,
    );
    let assigned = CompareOptions {
        array_item_matcher: Some(Arc::new(|_, _, _| true)),
        ..keyed()
    };
    let report = compare(&json!(["a"]), &json!(["b"]), &assigned).unwrap();
    assert_eq!(report.differences.len(), 1);
    assert_eq!(report.differences[0].left, Some(json!("a")));
    assert_eq!(report.differences[0].right, Some(json!("b")));
}

#[test]
fn keyed_equal_numbers_do_not_gain_a_digit_charge() {
    // Keyed comparisons previously matched already identical numbers without
    // computing a canonical decimal key. Retain that path and its budget.
    let values = json!([1900123501]);
    let options = CompareOptions {
        max_comparisons: Some(10),
        ..keyed()
    };
    let report = compare(&values, &values, &options).unwrap();
    assert_eq!(report.similarity, 1.0);
    assert_eq!(report.visited, 6);
}
