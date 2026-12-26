use palim::{Delta, diff, patch, reverse};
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
fn borrowed_root_replacement_does_not_clone_the_discarded_input() {
    let left = json!("a".repeat(128 * 1024));
    let right = json!(42);
    let delta = diff(&left, &right).unwrap().unwrap();
    LARGE.with(|count| count.set(Some(0)));
    let result = patch(&left, &delta);
    let large = LARGE.with(|count| count.replace(None)).unwrap();
    assert_eq!(result.unwrap(), right);
    assert!(patch(&json!("different"), &delta).is_err());
    assert_eq!(large, 0, "large allocations while replacing the root");
}

#[test]
fn reverse_moved_replacement_does_not_clone_discarded_payload() {
    let old = "x".repeat(128 * 1024);
    let forward = Delta::from_value(json!({"_t":"a","_0":[old,1,3],"1":[old,42]})).unwrap();
    LARGE.with(|count| count.set(Some(0)));
    let result = reverse(&forward);
    let large = LARGE.with(|count| count.replace(None)).unwrap();
    let reversed = result.unwrap();
    assert_eq!(
        reversed.as_value(),
        &json!({"_t":"a","_1":[42,0,3],"0":[42,old]})
    );
    assert_eq!(patch(&json!([0, 42]), &reversed).unwrap(), json!([old, 0]));
    eprintln!("large allocations while reversing moved replacement: {large}");
    assert_eq!(large, 1);
}

#[test]
fn reverse_moved_replacement_checks_old_payload() {
    let forward = Delta::from_value(json!({"_t":"a","_0":["old",1,3],"1":["wrong",42]})).unwrap();
    let error = reverse(&forward).unwrap_err();
    assert_eq!(error.path, "/1");
    assert_eq!(error.message, "replacement old value does not match");
}
