use palim::{JsonPatchOptions, apply_json_patch, diff_json_patch, invert_json_patch};
use serde_json::{Map, Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct Tracker;
thread_local! { static PARENTS: Cell<Option<usize>> = const { Cell::new(None) }; }
#[global_allocator]
static GLOBAL: Tracker = Tracker;
const KEY_SIZE: usize = 4096;
fn record(size: usize) {
    if size == KEY_SIZE + 1 {
        let _ = PARENTS.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + 1));
            }
        });
    }
}
unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record(size);
        unsafe { System.realloc(pointer, layout, size) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[test]
fn rationalize_does_not_copy_the_same_shared_parent_per_edit() {
    let parent = "a".repeat(KEY_SIZE);
    let mut old = Map::new();
    let mut new = Map::new();
    old.insert("unchanged".to_owned(), json!("x".repeat(1024 * 1024)));
    new.insert("unchanged".to_owned(), old["unchanged"].clone());
    for i in 0..64 {
        old.insert(format!("field{i:02}"), json!(i));
        new.insert(format!("field{i:02}"), json!(i + 100));
    }
    let left = json!({(&parent): Value::Object(old)});
    let right = json!({(&parent): Value::Object(new)});
    let options = JsonPatchOptions {
        factorize: false,
        rationalize: true,
        tests: false,
    };
    PARENTS.set(Some(0));
    let patch = diff_json_patch(&left, &right, &options).unwrap();
    let count = PARENTS.replace(None).unwrap();
    let reference = diff_json_patch(
        &left,
        &right,
        &JsonPatchOptions {
            rationalize: false,
            ..options
        },
    )
    .unwrap();
    assert_eq!(reference.0.len(), 64);
    assert_eq!(
        serde_json::to_vec(&patch).unwrap(),
        serde_json::to_vec(&reference).unwrap()
    );
    let after = apply_json_patch(&left, &patch).unwrap();
    assert_eq!(after, right);
    assert_eq!(
        apply_json_patch(&after, &invert_json_patch(&left, &patch).unwrap()).unwrap(),
        left
    );
    eprintln!("shared parent-sized allocations={count}");
    assert!(
        count <= 3,
        "observed {count} shared parent-sized allocations"
    );
}
