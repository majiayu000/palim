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
fn cheaper_copy_sources_reuse_the_owned_number_cache_key() {
    let number = serde_json::from_str::<serde_json::Value>(&"1".repeat(192)).unwrap();
    let other = serde_json::from_str::<serde_json::Value>(&"2".repeat(192)).unwrap();
    // Sorted keys visit progressively shorter equal-value source paths.
    let left = serde_json::Value::Object(
        (0..26)
            .map(|i| {
                let key = format!("{}{}", (b'a' + i as u8) as char, "x".repeat(25 - i));
                (key, number.clone())
            })
            .collect(),
    );
    let mut right = left.clone();
    right["target_a"] = number;
    right["target_b"] = other;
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
    assert_eq!(
        rendered[0],
        json!({"op":"copy","from":"/z","path":"/target_a"})
    );
    assert_eq!(rendered[1]["op"], "add");
    assert_eq!(rendered[1]["path"], "/target_b");
    println!("digit-sized allocations: {count}");
    assert!(count <= 8, "observed {count} digit-sized allocations");
}
