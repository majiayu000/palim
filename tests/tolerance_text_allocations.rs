#![cfg(not(feature = "exact-numbers"))]

use palim::{CompareOptions, compare};
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

struct Counter;
thread_local! {
    static CALLS: Cell<Option<usize>> = const { Cell::new(None) };
}

#[global_allocator]
static ALLOCATOR: Counter = Counter;

unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = CALLS.try_with(|calls| {
            if let Some(count) = calls.get() {
                calls.set(Some(count + 1));
            }
        });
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
    CALLS.set(Some(0));
    let report = compare(&left, &right, &options);
    let count = CALLS.replace(None).unwrap();
    assert!(report.unwrap().differences.is_empty());
    eprintln!("{count} allocations");
    assert!(count <= 6, "{count} allocations");
}

#[test]
fn allocations_on_other_threads_do_not_affect_the_counter() {
    let started = AtomicBool::new(false);
    let finished = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !started.load(Ordering::Acquire) {
                std::hint::spin_loop();
            }
            std::hint::black_box(vec![1_u8; 1024]);
            finished.store(true, Ordering::Release);
        });
        CALLS.set(Some(0));
        started.store(true, Ordering::Release);
        while !finished.load(Ordering::Acquire) {
            std::hint::spin_loop();
        }
        assert_eq!(CALLS.replace(None), Some(0));
    });
}

#[test]
fn exact_scalar_comparison_reuses_budgeted_decimal_text() {
    let left = json!(1);
    let right = json!(1.0);
    let options = CompareOptions::default();
    CALLS.set(Some(0));
    let report = compare(&left, &right, &options).unwrap();
    let count = CALLS.replace(None).unwrap();
    assert!(report.differences.is_empty());
    assert_eq!(report.visited, 5);
    eprintln!("{count} allocations");
    assert!(count <= 4, "{count} allocations");
    let exhausted = CompareOptions {
        max_comparisons: Some(4),
        ..options
    };
    assert!(compare(&left, &right, &exhausted).is_err());
}
