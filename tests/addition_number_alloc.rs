#![cfg(not(feature = "exact-numbers"))]
use palim::diff_json_patch;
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
    if size > 0 {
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
fn numeric_addition_does_not_allocate_for_short_number_lexemes() {
    let empty = json!({});
    let values = json!({"values": vec![u64::MAX; 512]});
    let control = json!({"values": vec![false; 512]});
    let run = |target| {
        LARGE.with(|count| count.set(Some(0)));
        let patch = diff_json_patch(&empty, target, &Default::default()).unwrap();
        let allocations = LARGE.with(|count| count.replace(None)).unwrap();
        let mut result = empty.clone();
        json_patch::patch(&mut result, &patch).unwrap();
        assert_eq!(&result, target);
        allocations
    };
    let numeric = run(&values);
    let boolean = run(&control);
    eprintln!("numbers: {numeric}; booleans: {boolean}");

    assert!(
        numeric <= boolean + 2,
        "numbers: {numeric}; booleans: {boolean}"
    );
}
