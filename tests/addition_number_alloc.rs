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

fn measured<T>(f: impl FnOnce() -> T) -> (T, usize) {
    LARGE.with(|count| count.set(Some(0)));
    let value = f();
    let allocations = LARGE.with(|count| count.replace(None)).unwrap();
    (value, allocations)
}

#[test]
fn numeric_addition_does_not_allocate_for_short_number_lexemes() {
    let empty = json!({});
    let values = json!({"values": vec![u64::MAX; 512]});
    let control = json!({"values": vec![false; 512]});
    let options = palim::JsonPatchOptions {
        factorize: false,
        rationalize: false,
        tests: false,
    };
    let run = |target: &serde_json::Value| {
        // The add operation owns its payload. With arbitrary precision a
        // serde_json Number clone may already allocate a String.
        let (payload, clone_allocs) = measured(|| target["values"].clone());
        let (patch, patch_allocs) = measured(|| diff_json_patch(&empty, target, &options).unwrap());
        let [palim::PatchOperation::Add(add)] = patch.0.as_slice() else {
            panic!("expected one add operation");
        };
        assert_eq!(add.path.as_str(), "/values");
        assert_eq!(add.value, payload);
        let mut result = empty.clone();
        json_patch::patch(&mut result, &patch).unwrap();
        assert_eq!(&result, target);
        (patch_allocs, clone_allocs)
    };
    let (numeric, numeric_clone) = run(&values);
    let (boolean, boolean_clone) = run(&control);
    assert!(
        numeric + boolean_clone <= boolean + numeric_clone + 2,
        "numbers: {numeric} ({numeric_clone} clone); booleans: {boolean} ({boolean_clone} clone)"
    );
}
