use palim::{Delta, patch};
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
        if layout.size() >= 65_536 {
            let _ = LARGE.try_with(|count| {
                if let Some(n) = count.get() {
                    count.set(Some(n + 1));
                }
            });
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[test]
fn native_root_addition_does_not_clone_the_discarded_input() {
    let before = json!({"large": "x".repeat(65_536)});
    let delta = Delta::from_value(json!([42])).unwrap();
    LARGE.with(|count| count.set(Some(0)));
    let result = patch(&before, &delta);
    let large = LARGE.with(|count| count.replace(None).unwrap());
    assert_eq!(result.unwrap(), json!(42));
    assert_eq!(large, 0, "discarded root input allocations");

    let mut deep = json!(null);
    for _ in 0..130 {
        deep = json!([deep]);
    }
    assert!(
        patch(&deep, &delta).is_err(),
        "depth validation stays active"
    );
}
