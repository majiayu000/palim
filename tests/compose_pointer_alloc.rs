use palim::{compose_merge_patches, merge_patch};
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
fn compose_encodes_pointer_only_for_errors() {
    let key = "/~".repeat(64 * 1024);
    let first = json!({(&key): {"nested": {"x": 1}}});
    let second = json!({(&key): {"nested": {"y": 2}}});
    LARGE.with(|count| count.set(Some(0)));
    let composed = compose_merge_patches(&first, &second).unwrap();
    let large = LARGE.with(|count| count.replace(None)).unwrap();
    assert_eq!(composed, json!({(&key): {"nested": {"x": 1, "y": 2}}}));
    let source = json!({(&key): {"nested": {"existing": 3}}});
    let sequential = merge_patch(&merge_patch(&source, &first).unwrap(), &second).unwrap();
    assert_eq!(merge_patch(&source, &composed).unwrap(), sequential);

    let invalid = compose_merge_patches(
        &json!({"a/b": {"": {"x~y": 1}}}),
        &json!({"a/b": {"": {"x~y": {"nested": 2}}}}),
    )
    .unwrap_err();
    assert_eq!(invalid.path, "/a~1b//x~0y");
    assert_eq!(large, 1, "large allocations while composing a valid patch");
}
