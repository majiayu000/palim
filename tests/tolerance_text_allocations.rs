#![cfg(not(feature = "exact-numbers"))]

use palim::{CompareOptions, compare};
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

struct Counter;
static ACTIVE: AtomicBool = AtomicBool::new(false);
static CALLS: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOCATOR: Counter = Counter;

unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if ACTIVE.load(Relaxed) {
            CALLS.fetch_add(1, Relaxed);
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[test]
fn tolerant_scalar_comparison_avoids_reformatting_operands() {
    let left = json!(0.1);
    let right = json!(0.3);
    let options = CompareOptions {
        absolute_tolerance: 0.2,
        ..CompareOptions::default()
    };
    ACTIVE.store(true, Relaxed);
    let report = compare(&left, &right, &options);
    ACTIVE.store(false, Relaxed);
    assert!(report.unwrap().differences.is_empty());
    let count = CALLS.load(Relaxed);
    eprintln!("{count} allocations");
    assert!(count <= 6, "{count} allocations");
}
