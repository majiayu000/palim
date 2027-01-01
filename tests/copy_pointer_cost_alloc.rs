use palim::{JsonPatchOptions, apply_json_patch, diff_json_patch};
use serde_json::{Map, Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct Tracker;
thread_local! { static LARGE: Cell<Option<usize>> = const { Cell::new(None) }; }
#[global_allocator]
static GLOBAL: Tracker = Tracker;
fn record(size: usize) {
    if size >= 4096 {
        let _ = LARGE.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + 1));
            }
        });
    }
}
unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record(size);
        unsafe { System.realloc(p, layout, size) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) }
    }
}
#[test]
fn multi_edit_copy_costs_do_not_materialize_long_pointer_bounds() {
    let mut original = Map::new();
    let value = json!("candidate".repeat(32));
    for index in 0..32 {
        original.insert(
            format!("{}-{index:03}", "x".repeat(4096)),
            json!("unrelated"),
        );
    }
    original.insert("s~/\"\n🦀".into(), value.clone());
    let left = Value::Object(original.clone());
    original.insert("a".into(), value.clone());
    original.insert("b".into(), value.clone());
    let right = Value::Object(original);
    let options = JsonPatchOptions {
        factorize: true,
        rationalize: false,
        tests: false,
    };
    LARGE.set(Some(0));
    let patch = diff_json_patch(&left, &right, &options).unwrap();
    let count = LARGE.replace(None).unwrap();
    assert_eq!(apply_json_patch(&left, &patch).unwrap(), right);
    let rendered = serde_json::to_value(&patch).unwrap();
    assert_eq!(rendered[0]["op"], "copy");
    assert_eq!(rendered[1]["op"], "copy");
    eprintln!("copy optimization large pointer allocations={count}");
    assert!(count <= 40, "observed {count} large allocations");
}

#[test]
fn indexing_removed_subtrees_reuses_replay_storage() {
    let left = json!({"a/b~": {"records": ["x".repeat(128 * 1024), "y".repeat(128 * 1024)]}});
    let options = JsonPatchOptions {
        factorize: true,
        rationalize: false,
        tests: false,
    };

    // No move matches. Only the replay document needs the two large strings.
    let right = json!({"dest": 1});
    LARGE.set(Some(0));
    let patch = diff_json_patch(&left, &right, &options).unwrap();
    let count = LARGE.replace(None).unwrap();
    assert_eq!(apply_json_patch(&left, &patch).unwrap(), right);
    assert_eq!(
        serde_json::to_value(&patch).unwrap(),
        json!([
            {"op":"remove","path":"/a~1b~0"},
            {"op":"add","path":"/dest","value":1}
        ])
    );
    eprintln!("move index large allocations={count}");
    assert!(count <= 2, "observed {count} large allocations");
}

#[test]
fn removed_subtree_still_matches_a_move() {
    let left = json!({"a/b~": {"records": [1, null, "example"]}});
    let right = json!({"dest": left["a/b~"]});
    let patch = diff_json_patch(&left, &right, &JsonPatchOptions::default()).unwrap();
    assert_eq!(
        serde_json::to_value(&patch).unwrap(),
        json!([
            {"op":"move","from":"/a~1b~0","path":"/dest"}
        ])
    );
    assert_eq!(apply_json_patch(&left, &patch).unwrap(), right);
}
