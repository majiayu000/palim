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
