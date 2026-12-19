use palim::{merge_patch, merge_patch_in_place};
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
fn immutable_merge_does_not_copy_discarded_values() {
    let source = json!({"a":{"deleted":"x".repeat(70_000),"keep":2},"b":"y".repeat(70_000),"c": 3});
    let patch = json!({"a":{"deleted":null,"new":[null, 1]},"b":false,"c":{"null":null}});
    let mut control = source.clone();
    merge_patch_in_place(&mut control, &patch).unwrap();
    LARGE.with(|count| count.set(Some(0)));
    let result = merge_patch(&source, &patch).unwrap();
    let large = LARGE.with(|count| count.replace(None)).unwrap();
    assert_eq!(result, control);
    assert_eq!(
        result,
        json!({"a":{"keep":2,"new":[null,1]},"b":false,"c":{}})
    );
    assert_eq!(source["b"].as_str().unwrap().len(), 70_000);
    assert_eq!(large, 0, "discarded values need not be cloned");
}

#[test]
fn immutable_merge_preserves_in_place_member_order() {
    let source: serde_json::Value =
        serde_json::from_str(r#"{"a":1,"b":{"a":1,"b":2,"c":3},"c":3}"#).unwrap();
    let patch: serde_json::Value =
        serde_json::from_str(r#"{"a":null,"b":{"a":null},"d":4}"#).unwrap();
    let mut control = source.clone();
    merge_patch_in_place(&mut control, &patch).unwrap();
    assert_eq!(
        merge_patch(&source, &patch).unwrap().to_string(),
        control.to_string()
    );
}

#[test]
fn complete_object_removal_does_not_copy_member_names() {
    let first = "first".repeat(14_000);
    let second = "second".repeat(12_000);
    let source = json!({&first: 1, &second: {"retained_in_input": true}});
    let patch = json!({&first: null, &second: null, "not_in_source": null});
    let mut control = source.clone();
    merge_patch_in_place(&mut control, &patch).unwrap();

    LARGE.with(|count| count.set(Some(0)));
    let result = merge_patch(&source, &patch).unwrap();
    let large = LARGE.with(|count| count.replace(None)).unwrap();
    assert_eq!(result, json!({}));
    assert_eq!(result, control);
    assert_eq!(source[&first], 1);
    assert_eq!(large, 0, "removed member names need not be copied");

    let partial = json!({&first: null});
    assert_eq!(
        merge_patch(&source, &partial).unwrap(),
        json!({&second: {"retained_in_input": true}}),
    );
    let replacement = json!({&first: null, &second: false});
    assert_eq!(
        merge_patch(&source, &replacement).unwrap(),
        json!({&second: false})
    );
}
