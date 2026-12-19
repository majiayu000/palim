use palim::merge_patch_in_place;
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Tracker;

thread_local! {
    static LARGE: Cell<Option<usize>> = const { Cell::new(None) };
}

#[global_allocator]
static ALLOCATOR: Tracker = Tracker;

unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() >= 64 * 1024 {
            let _ = LARGE.try_with(|count| {
                if let Some(n) = count.get() {
                    count.set(Some(n + 1));
                }
            });
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[test]
fn in_place_merge_keeps_existing_identical_string_storage() {
    let mut baseline =
        json!({"nested": {"large": "x".repeat(256 * 1024), "keep": true}, "small": 1});
    let change = json!({"nested": {"large": "x".repeat(256 * 1024)}, "small": 2});
    let original = baseline["nested"]["large"].as_str().unwrap().as_ptr();
    LARGE.with(|count| count.set(Some(0)));
    merge_patch_in_place(&mut baseline, &change).unwrap();
    let count = LARGE.with(|count| count.replace(None)).unwrap();
    assert_eq!(baseline["nested"]["large"], change["nested"]["large"]);
    assert_eq!(baseline["nested"]["keep"], true);
    assert_eq!(baseline["small"], 2);
    assert_eq!(count, 0, "large allocations");
    assert_eq!(
        baseline["nested"]["large"].as_str().unwrap().as_ptr(),
        original
    );

    merge_patch_in_place(&mut baseline, &json!({"nested": {"large": "replacement"}})).unwrap();
    assert_eq!(baseline["nested"]["large"], "replacement");
}
