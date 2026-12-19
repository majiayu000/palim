use palim::{diff_merge_patch, merge_patch};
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
fn changed_merge_leaves_do_not_encode_diagnostic_paths() {
    let key = "/~".repeat(64 * 1024);
    let left = json!({"parent": {(&key): 1, "unchanged": null}});
    let right = json!({"parent": {(&key): [null, 2], "unchanged": null}});
    LARGE.with(|count| count.set(Some(0)));
    let patch = diff_merge_patch(&left, &right);
    let large = LARGE.with(|count| count.replace(None)).unwrap();
    let patch = patch.unwrap();
    assert_eq!(patch, json!({"parent": {(&key): [null, 2]}}));
    assert_eq!(merge_patch(&left, &patch).unwrap(), right);
    let err = diff_merge_patch(&json!({"a/b":1}), &json!({"a/b":{"x~y":null}})).unwrap_err();
    assert_eq!(err.path, "/a~1b/x~0y");
    assert_eq!(
        large, 1,
        "only the emitted patch key needs a large allocation"
    );
}

#[test]
fn changed_merge_objects_do_not_encode_diagnostic_paths() {
    let key = "/~".repeat(64 * 1024);
    let left = json!({(&key): {"group": {"leaf": 1}}});
    let right = json!({(&key): {"group": {"leaf": 2}}});
    LARGE.with(|count| count.set(Some(0)));
    let patch = diff_merge_patch(&left, &right);
    let large = LARGE.with(|count| count.replace(None)).unwrap();
    let patch = patch.unwrap();
    assert_eq!(patch, right);
    assert_eq!(merge_patch(&left, &patch).unwrap(), right);
    let err = diff_merge_patch(
        &json!({"a/b":{"group":1}}),
        &json!({"a/b":{"group":{"x~y":null}}}),
    )
    .unwrap_err();
    assert_eq!(err.path, "/a~1b/group/x~0y");
    assert_eq!(
        large, 1,
        "only the emitted patch key needs a large allocation"
    );
}
