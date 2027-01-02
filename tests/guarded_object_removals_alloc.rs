use palim::{JsonPatchOptions, apply_json_patch, diff_json_patch, invert_json_patch};
use serde_json::{Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct Tracker;
thread_local! {
    static LARGE: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
    static TOTAL: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}
#[global_allocator]
static ALLOCATOR: Tracker = Tracker;
const BIG: usize = 128 * 1024;

fn record(size: usize) {
    let _ = TOTAL.try_with(|c| {
        if let Some((n, bytes)) = c.get() {
            c.set(Some((n + 1, bytes + size)));
        }
    });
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
fn guarded_batch_object_removals_do_not_copy_unchanged_payloads() {
    let left = json!({
        "retained": "u".repeat(BIG*8),
        "profile": {"a/~": "a".repeat(BIG), "secret": {"nested":"b".repeat(BIG)}, "keep": 1},
        "metadata": {"remove": true, "keep": 2}
    });
    let right = json!({"retained":left["retained"], "profile":{"keep":1}, "metadata":{"keep":2}});
    LARGE.set(Some((0, 0)));
    let patch = diff_json_patch(&left, &right, &OPTIONS).unwrap();
    let receipt = LARGE.replace(None).unwrap();
    assert_eq!(
        serde_json::to_value(&patch).unwrap(),
        json!([
            {"op":"test","path":"/metadata/remove","value":true},
            {"op":"remove","path":"/metadata/remove"},
            {"op":"test","path":"/profile/a~1~0","value":left["profile"]["a/~"]},
            {"op":"remove","path":"/profile/a~1~0"},
            {"op":"test","path":"/profile/secret","value":left["profile"]["secret"]},
            {"op":"remove","path":"/profile/secret"}
        ])
    );
    assert_eq!(apply_json_patch(&left, &patch).unwrap(), right);
    assert_eq!(
        apply_json_patch(&right, &invert_json_patch(&left, &patch).unwrap()).unwrap(),
        left
    );
    let mut drift = left.clone();
    drift["profile"]["secret"] = Value::Null;
    assert!(apply_json_patch(&drift, &patch).is_err());
    eprintln!("guarded batch removals large allocations={receipt:?}");
    assert_eq!(receipt, (2, 2 * BIG));
}
#[test]
fn array_shifts_and_mixed_object_edits_keep_guard_scripts() {
    for (left, right) in [
        (
            json!({"arr":[1,2,3,4],"keep":0}),
            json!({"arr":[2,4],"keep":0}),
        ),
        (json!({"a":1,"b":2,"keep":3}), json!({"b":5,"keep":3})),
        (
            json!({"arr":[{"a":1,"b":2},{"a":3,"b":4}]}),
            json!({"arr":[{"b":2},{"b":4}]}),
        ),
        (
            json!({"": {"x":1,"keep":2},"a": {"x":3,"keep":4}}),
            json!({"":{"keep":2},"a":{"keep":4}}),
        ),
    ] {
        let patch = diff_json_patch(&left, &right, &OPTIONS).unwrap();
        assert_eq!(apply_json_patch(&left, &patch).unwrap(), right);
        assert_eq!(
            apply_json_patch(&right, &invert_json_patch(&left, &patch).unwrap()).unwrap(),
            left
        );
        eprintln!("control {}", serde_json::to_string(&patch).unwrap());
    }
}

#[test]
fn allocation_matrix_reports_total_requests_and_bytes() {
    use std::hash::{Hash, Hasher};
    let mut cases = Vec::new();
    for (count, retained) in [
        (1, 0),
        (2, 0),
        (3, 0),
        (32, 0),
        (2, 128),
        (3, 4096),
        (32, 65536),
    ] {
        let mut left = serde_json::Map::new();
        let mut right = serde_json::Map::new();
        for i in 0..count {
            left.insert(format!("removed-{i:03}"), json!(i));
        }
        if retained > 0 {
            let keep = json!("x".repeat(retained));
            left.insert("retained".into(), keep.clone());
            right.insert("retained".into(), keep);
        }
        cases.push((
            format!("removed-{count}-retained-{retained}"),
            Value::Object(left),
            Value::Object(right),
        ));
    }
    for (name, left, right) in [
        (
            "array-shift",
            json!({"arr":[1,2,3,4],"keep":0}),
            json!({"arr":[2,4],"keep":0}),
        ),
        (
            "mixed",
            json!({"a":1,"b":2,"keep":3}),
            json!({"b":5,"keep":3}),
        ),
        (
            "array-object",
            json!({"arr":[{"a":1,"b":2},{"a":3,"b":4}]}),
            json!({"arr":[{"b":2},{"b":4}]}),
        ),
        ("replace", json!({"a":1,"b":2}), json!({"a":2,"b":3})),
        ("unchanged", json!({"a":1}), json!({"a":1})),
    ] {
        cases.push((name.into(), left, right));
    }
    let mut left = json!({"a/~":1,"b":2,"keep":"x".repeat(4096)});
    let mut right = json!({"keep":left["keep"]});
    for _ in 0..64 {
        left = json!({"a":left});
        right = json!({"a":right});
    }
    cases.push(("deep".into(), left, right));
    let mut left = json!({"a/~":1,"b":2,"keep":"x".repeat(4096)});
    let mut right = json!({"keep":left["keep"]});
    for _ in 0..64 {
        left = json!({"a/~":left});
        right = json!({"a/~":right});
    }
    cases.push(("deep-escaped".into(), left, right));
    for (name, left, right) in cases {
        TOTAL.set(Some((0, 0)));
        let patch = diff_json_patch(&left, &right, &OPTIONS).unwrap();
        let (calls, bytes) = TOTAL.replace(None).unwrap();
        let wire = serde_json::to_vec(&patch).unwrap();
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        wire.hash(&mut hash);
        assert_eq!(apply_json_patch(&left, &patch).unwrap(), right);
        eprintln!(
            "matrix {name} {calls} {bytes} {:016x} {}",
            hash.finish(),
            wire.len()
        );
    }
}
