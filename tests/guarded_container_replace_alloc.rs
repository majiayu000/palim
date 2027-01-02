use palim::{JsonPatchOptions, apply_json_patch, diff_json_patch, invert_json_patch};
use serde_json::{Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct Tracker;
thread_local! { static LARGE: Cell<Option<(usize, usize)>> = const { Cell::new(None) }; }
#[global_allocator]
static ALLOCATOR: Tracker = Tracker;
const BIG: usize = 128 * 1024;

fn record(size: usize) {
    if size >= BIG {
        let _ = LARGE.try_with(|c| {
            if let Some((n, bytes)) = c.get() {
                c.set(Some((n + 1, bytes + size)));
            }
        });
    }
}
unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record(size);
        unsafe { System.realloc(pointer, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

const OPTIONS: JsonPatchOptions = JsonPatchOptions {
    factorize: false,
    rationalize: false,
    tests: true,
};

#[test]
fn single_container_replacement_avoids_replay_allocations() {
    let cases = [
        (json!({"nested":["x".repeat(BIG)]}), json!(42), 1),
        (json!(42), json!({"nested":["y".repeat(BIG)]}), 1),
        (
            json!({"nested":["x".repeat(BIG)]}),
            json!(["y".repeat(BIG)]),
            2,
        ),
    ];
    let mut observed = Vec::new();
    for (old, new, needed) in cases {
        let left = json!({"unchanged":"u".repeat(BIG*2), "a/~":old});
        let right = json!({"unchanged":left["unchanged"], "a/~":new});
        LARGE.set(Some((0, 0)));
        let patch = diff_json_patch(&left, &right, &OPTIONS);
        let receipt = LARGE.replace(None).unwrap();
        let patch = patch.unwrap();
        assert_eq!(
            serde_json::to_value(&patch).unwrap(),
            json!([
                {"op":"test", "path":"/a~1~0", "value":old},
                {"op":"replace", "path":"/a~1~0", "value":new}
            ])
        );
        assert_eq!(apply_json_patch(&left, &patch).unwrap(), right);
        assert_eq!(
            apply_json_patch(&right, &invert_json_patch(&left, &patch).unwrap()).unwrap(),
            left
        );
        let mut drift = left.clone();
        drift["a/~"] = Value::Null;
        assert!(apply_json_patch(&drift, &patch).is_err());
        observed.push((receipt, needed));
    }
    eprintln!("(large calls, bytes), output payloads: {observed:?}");
    for ((calls, bytes), needed) in observed {
        assert_eq!((calls, bytes), (needed, needed * BIG));
    }
}

#[test]
fn root_replacement_and_array_shift_keep_existing_guard_scripts() {
    let left = json!({"a":1});
    let right = json!([2]);
    let patch = diff_json_patch(&left, &right, &OPTIONS).unwrap();
    assert_eq!(
        serde_json::to_value(&patch).unwrap(),
        json!([
            {"op":"test", "path":"", "value":left}, {"op":"replace","path":"","value":right}
        ])
    );
    assert_eq!(apply_json_patch(&left, &patch).unwrap(), right);
    assert_eq!(
        apply_json_patch(&right, &invert_json_patch(&left, &patch).unwrap()).unwrap(),
        left
    );

    // A shifting array cannot use the new single replacement path.
    let left = json!([0, {"a":1}, 3]);
    let right = json!([0, 42, 3]);
    let patch = diff_json_patch(&left, &right, &OPTIONS).unwrap();
    assert_eq!(
        serde_json::to_value(&patch).unwrap(),
        json!([
            {"op":"test","path":"/1","value":{"a":1}}, {"op":"remove","path":"/1"},
            {"op":"test","path":"","value":[0,3]}, {"op":"add","path":"/1","value":42}
        ])
    );
    assert_eq!(apply_json_patch(&left, &patch).unwrap(), right);
    assert_eq!(
        apply_json_patch(&right, &invert_json_patch(&left, &patch).unwrap()).unwrap(),
        left
    );
}

#[test]
fn deep_replacements_still_fail_input_validation() {
    let deep = (0..130).fold(json!(0), |value, _| json!([value]));
    assert!(diff_json_patch(&json!(0), &deep, &OPTIONS).is_err());
    assert!(diff_json_patch(&deep, &json!(0), &OPTIONS).is_err());
}
