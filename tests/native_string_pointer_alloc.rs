use palim::{DiffOptions, DiffPatcher, diff, patch, unpatch};
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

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
fn native_diff_skips_pointer_allocation_for_equal_strings() {
    let key = "/~".repeat(64 * 1024);
    let left = json!({(&key): "same", "small": "old"});
    let right = json!({(&key): "same", "small": "new"});

    LARGE.with(|count| count.set(Some(0)));
    let delta = diff(&left, &right);
    let large = LARGE.with(|count| count.replace(None)).unwrap();
    let delta = delta.unwrap().unwrap();
    assert_eq!(patch(&left, &delta).unwrap(), right);
    assert_eq!(unpatch(&right, &delta).unwrap(), left);
    assert_eq!(large, 0, "allocations for the unchanged string's pointer");
}

#[test]
fn native_diff_node_filter_still_sees_the_equal_string() {
    let seen = Arc::new(AtomicBool::new(false));
    let captured = Arc::clone(&seen);
    let engine = DiffPatcher::new(DiffOptions {
        node_filter: Some(Arc::new(move |path, old, new| {
            if path == "/a~1~0" {
                assert_eq!(old, new);
                captured.store(true, Ordering::Relaxed);
            }
            true
        })),
        ..Default::default()
    });
    let left = json!({"a/~": "same", "small": "old"});
    let right = json!({"a/~": "same", "small": "new"});
    assert_eq!(
        patch(&left, &engine.diff(&left, &right).unwrap().unwrap()).unwrap(),
        right
    );
    assert!(seen.load(Ordering::Relaxed));
}
