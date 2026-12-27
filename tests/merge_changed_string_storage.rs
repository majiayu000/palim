use palim::merge_patch_in_place;
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Tracker;
thread_local! {
    static LARGE: Cell<Option<usize>> = const { Cell::new(None) };
}
#[global_allocator]
static ALLOCATOR: Tracker = Tracker;

unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() >= 64 * 1024 {
            let _ = LARGE.try_with(|count| {
                if let Some(n) = count.get() {
                    count.set(Some(n + 1));
                }
            });
        }
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[test]
fn equal_length_string_replacements_reuse_storage() {
    let mut document = json!({"nested":{"payload":"é".repeat(65536)}, "keep": true});
    let patch = json!({"nested":{"payload":"λ".repeat(65536)}});
    let original = document["nested"]["payload"].as_str().unwrap().as_ptr();
    LARGE.with(|count| count.set(Some(0)));
    merge_patch_in_place(&mut document, &patch).unwrap();
    let count = LARGE.with(|count| count.replace(None)).unwrap();
    assert_eq!(document["nested"]["payload"], patch["nested"]["payload"]);
    assert_eq!(document["keep"], true);
    assert_eq!(count, 0, "large allocations: {count}");
    assert_eq!(
        document["nested"]["payload"].as_str().unwrap().as_ptr(),
        original
    );
    for next in [
        json!("short"),
        json!("x".repeat(262144)),
        json!(42),
        json!([1, 2]),
        json!({"nested":true}),
        json!(null),
    ] {
        let mut target = json!("x".repeat(131072));
        merge_patch_in_place(&mut target, &next).unwrap();
        assert_eq!(target, next);
    }
}
