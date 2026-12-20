#![cfg(feature = "exact-numbers")]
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
    if size == 192 {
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
fn copy_candidate_numbers_do_not_allocate_digits_for_lookup() {
    let a = serde_json::from_str::<serde_json::Value>(&"1".repeat(192)).unwrap();
    let b = serde_json::from_str::<serde_json::Value>(&"2".repeat(192)).unwrap();
    let left = json!({"a": a, "b": b});
    let right = json!({"a": a, "b": b, "target_a": a, "target_b": b});
    let options = JsonPatchOptions {
        factorize: true,
        rationalize: true,
        tests: false,
    };
    LARGE.with(|count| count.set(Some(0)));
    let patch = diff_json_patch(&left, &right, &options);
    let count = LARGE.with(|count| count.replace(None)).unwrap();
    let patch = patch.unwrap();
    assert_eq!(apply_json_patch(&left, &patch).unwrap(), right);
    let rendered = serde_json::to_value(&patch).unwrap();
    assert_eq!(rendered[0]["from"], "/a");
    assert_eq!(rendered[1]["from"], "/b");
    println!("digit-sized allocations: {count}");
    assert!(count <= 7, "observed {count} digit-sized allocations");
}
