use palim::{Patch, apply_json_patch, invert_json_patch, invert_json_patch_guarded};
use serde_json::{Value, json};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Tracker;

thread_local! {
    static LARGE: Cell<Option<usize>> = const { Cell::new(None) };
}

#[global_allocator]
static ALLOCATOR: Tracker = Tracker;

fn count_large(size: usize) {
    if size >= 64 * 1024 {
        let _ = LARGE.try_with(|count| {
            if let Some(n) = count.get() {
                count.set(Some(n + 1));
            }
        });
    }
}

unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_large(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count_large(size);
        unsafe { System.realloc(pointer, layout, size) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[test]
fn test_only_inverses_validate_without_cloning_the_document() {
    let left = json!({"payload": "a".repeat(128 * 1024), "a/b": [1, null]});
    let checks = json!([
        {"op":"test", "path":"/a~1b/0", "value":1.0},
        {"op":"test", "path":"/a~1b/1", "value":null}
    ]);
    let patch: Patch = serde_json::from_value(checks.clone()).unwrap();
    let mut mismatched = checks.clone();
    mismatched[1]["value"] = json!("unexpected");
    let mut missing = checks.clone();
    missing[1]["path"] = json!("/a~1b/2");
    let mut both_fail = missing.clone();
    both_fail[0]["value"] = json!(2);
    let deep = (0..129).fold(Value::Null, |inner, _| json!([inner]));
    let mut deep_test = checks.clone();
    deep_test[1]["value"] = deep.clone();
    let mut mixed = checks;
    mixed
        .as_array_mut()
        .unwrap()
        .push(json!({"op":"replace", "path":"/a~1b/1", "value":"changed"}));
    let mixed: Patch = serde_json::from_value(mixed).unwrap();
    let edited = apply_json_patch(&left, &mixed).unwrap();

    let allocations = [invert_json_patch, invert_json_patch_guarded].map(|invert| {
        let undo = invert(&left, &mixed).unwrap();
        assert_eq!(apply_json_patch(&edited, &undo).unwrap(), left);
        for invalid in [&mismatched, &missing, &both_fail, &deep_test] {
            let invalid: Patch = serde_json::from_value(invalid.clone()).unwrap();
            let expected = apply_json_patch(&left, &invalid).unwrap_err();
            assert_eq!(invert(&left, &invalid).unwrap_err(), expected);
        }
        let expected = apply_json_patch(&deep, &patch).unwrap_err();
        assert_eq!(invert(&deep, &patch).unwrap_err(), expected);

        LARGE.with(|count| count.set(Some(0)));
        let result = invert(&left, &patch);
        let large = LARGE.with(|count| count.replace(None)).unwrap();
        assert!(result.unwrap().0.is_empty());
        large
    });
    assert_eq!(
        allocations,
        [0, 0],
        "large allocations for test-only inverses"
    );
}

#[test]
fn mixed_inverse_rejects_stale_leading_tests_without_cloning_the_document() {
    let left = json!({"payload": "a".repeat(128 * 1024), "revision": 3});
    for successful_prefix in 0..=2 {
        let valid = json!({"op":"test", "path":"/revision", "value":3.0});
        let mut operations = vec![valid; successful_prefix];
        operations.push(json!({"op":"test", "path":"/revision", "value":4}));
        operations.push(json!({"op":"replace", "path":"/revision", "value":5}));
        let patch: Patch = serde_json::from_value(Value::Array(operations)).unwrap();
        let expected = apply_json_patch(&left, &patch).unwrap_err();
        for invert in [invert_json_patch, invert_json_patch_guarded] {
            LARGE.with(|count| count.set(Some(0)));
            let error = invert(&left, &patch).unwrap_err();
            let large = LARGE.with(|count| count.replace(None)).unwrap();
            assert_eq!(error, expected);
            assert_eq!(large, 0, "a failed leading test copied the baseline");
        }
    }

    // A test after a write must see the new value.
    let patch: Patch = serde_json::from_value(json!([
        {"op":"test", "path":"/revision", "value":3},
        {"op":"replace", "path":"/revision", "value":5},
        {"op":"test", "path":"/revision", "value":5}
    ]))
    .unwrap();
    let right = apply_json_patch(&left, &patch).unwrap();
    for invert in [invert_json_patch, invert_json_patch_guarded] {
        let undo = invert(&left, &patch).unwrap();
        assert_eq!(apply_json_patch(&right, &undo).unwrap(), left);
    }
}
