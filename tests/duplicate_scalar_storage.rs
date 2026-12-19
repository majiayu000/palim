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
fn repeated_copy_candidate_strings_share_cache_storage() {
    let text = "v".repeat(128 * 1024);
    let other = "w".repeat(128 * 1024);
    let left = json!({"s": text, "longer_source": text, "rows": vec![&text; 16]});
    let mut right = left.clone();
    right["new_a"] = json!(text);
    right["new_b"] = json!(other);
    let options = JsonPatchOptions {
        factorize: true,
        rationalize: true,
        tests: false,
    };
    LARGE.with(|count| count.set(Some(0)));
    let patch = diff_json_patch(&left, &right, &options);
    let large = LARGE.with(|count| count.replace(None)).unwrap();
    let patch = patch.unwrap();
    assert!(apply_json_patch(&left, &patch).unwrap() == right);
    let rendered = serde_json::to_value(&patch).unwrap();
    assert_eq!(rendered[0]["op"], "copy");
    assert_eq!(rendered[0]["from"], "/s");
    assert_eq!(rendered[1]["op"], "add");
    println!("large allocations: {large}");
    assert!(large <= 6, "observed {large} large allocations");
}
