use palim::{JsonPatchOptions, apply_json_patch, diff_json_patch};
use serde_json::json;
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
fn standard_diff_does_not_encode_unchanged_keys() {
    let unchanged_key = format!("same{}", "/~".repeat(64 * 1024));
    let left = json!({"a/b": {(&unchanged_key): [1,2], "x~y": 1}, "remove": 42});
    let right = json!({"a/b": {(&unchanged_key): [1,2], "x~y": 2}, "add": true});

    let options = JsonPatchOptions {
        factorize: false,
        rationalize: false,
        tests: false,
    };
    LARGE.with(|count| count.set(Some(0)));
    let patch = diff_json_patch(&left, &right, &options);
    let large = LARGE.with(|count| count.replace(None)).unwrap();
    let patch = patch.unwrap();
    assert_eq!(
        serde_json::to_value(&patch).unwrap(),
        json!([
            {"op":"replace","path":"/a~1b/x~0y","value":2},
            {"op":"add","path":"/add","value":true},
            {"op":"remove","path":"/remove"},
        ])
    );
    assert_eq!(apply_json_patch(&left, &patch).unwrap(), right);
    assert_eq!(large, 0, "large allocations while computing the patch");
}
