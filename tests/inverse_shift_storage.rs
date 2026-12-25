use palim::{Patch, apply_json_patch, invert_json_patch};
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
fn shifted_inverse_lookup_reserves_full_encoded_path() {
    let key = "/~".repeat(32 * 1024);
    let path = format!("/{}", "~1~0".repeat(32 * 1024));
    let before = json!({(&key): [42, null, {(&key): {"": 7}}]});
    let source = format!("{path}/0");
    let destination = format!("{path}/1/{path_tail}/", path_tail = &path[1..]);
    let patch: Patch = serde_json::from_value(json!([
        {"op":"move","from":source,"path":destination}
    ]))
    .unwrap();
    LARGE.with(|count| count.set(Some(0)));
    let inverse = invert_json_patch(&before, &patch).unwrap();
    let count = LARGE.with(|count| count.replace(None)).unwrap();
    assert_eq!(
        serde_json::to_value(&inverse).unwrap(),
        json!([
            {"op":"replace","path":destination,"value":7},
            {"op":"add","path":source,"value":42}
        ])
    );
    let after = apply_json_patch(&before, &patch).unwrap();
    assert_eq!(apply_json_patch(&after, &inverse).unwrap(), before);
    eprintln!("shifted pointer large allocations: {count}");
    assert_eq!(count, 23);
}
