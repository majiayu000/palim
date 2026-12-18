use palim::{Patch, invert_json_patch, invert_json_patch_guarded};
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
fn empty_inverse_does_not_clone_large_baseline_values() {
    let baseline = json!({"large": "x".repeat(256 * 1024), "small": 1});
    let empty: Patch = serde_json::from_str("[]").unwrap();
    for invert in [invert_json_patch, invert_json_patch_guarded] {
        LARGE.with(|count| count.set(Some(0)));
        let result = invert(&baseline, &empty);
        let large = LARGE.with(|count| count.replace(None)).unwrap();
        assert!(result.unwrap().0.is_empty());
        assert_eq!(large, 0, "large allocations");

        let too_deep = (0..130).fold(json!(0), |value, _| json!([value]));
        assert!(invert(&too_deep, &empty).is_err());
    }
}
