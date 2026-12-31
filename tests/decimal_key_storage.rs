#![cfg(feature = "exact-numbers")]

use palim::{CompareOptions, compare};
use serde_json::Value;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counter;
thread_local! {
    static DIGIT_BUFFERS: Cell<Option<usize>> = const { Cell::new(None) };
}
#[global_allocator]
static ALLOCATOR: Counter = Counter;
fn count(size: usize) {
    if matches!(size, 193 | 384) {
        let _ = DIGIT_BUFFERS.try_with(|calls| {
            if let Some(n) = calls.get() {
                calls.set(Some(n + 1));
            }
        });
    }
}
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size);
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn value(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn decimal_coefficients_with_one_zero_side_borrow_digits() {
    let digits = "123456789".repeat(21) + "123";
    let zeros = "0".repeat(192);
    let inputs = [
        (format!("0.{digits}"), format!("{digits}e-192")),
        (format!("{digits}.{zeros}"), format!("{digits}e0")),
    ];
    let mut counts = Vec::new();
    for (left, right) in inputs {
        let left = value(&left);
        let right = value(&right);
        let opts = CompareOptions::default();
        DIGIT_BUFFERS.set(Some(0));
        let result = compare(&left, &right, &opts).unwrap();
        let count = DIGIT_BUFFERS.replace(None).unwrap();
        assert!(result.differences.is_empty());
        eprintln!("coefficient-sized allocations: {count}");
        counts.push(count);
    }
    assert_eq!(counts, [0, 0]);
}

#[test]
fn decimal_coefficient_spelling_controls() {
    for (left, right, equal) in [
        ("0.00120e3", "1.2", true),
        ("-0.00120e3", "-1.20", true),
        ("0.0e9999", "-0", true),
        ("-1200.000e-2", "-12", true),
        ("123.4560", "123456e-3", true),
        ("1.000", "1.001", false),
        ("0.0001", "0.001", false),
        ("-0.01", "0.01", false),
        ("0.001", "1e-3", true),
        ("10.000", "1e1", true),
    ] {
        let report = compare(&value(left), &value(right), &CompareOptions::default()).unwrap();
        assert_eq!(report.differences.is_empty(), equal, "{left} vs {right}");
    }
}
