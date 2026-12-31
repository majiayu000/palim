use palim::merge_patch_in_place;
use serde_json::{Value, json};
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
fn equal_size_array_merge_reuses_full_outer_buffer() {
    let original = Value::Array((0..8192).map(|i| json!(i)).collect());
    let replacement = Value::Array((0..8192).map(|i| json!(i + 10)).collect());
    let mut document = json!({"records": original, "keep": true});
    let patch = json!({"records": replacement});
    // Construct the exact-size backing vector explicitly; excess capacity
    // is intentionally not retained by the optimization.
    document["records"].as_array_mut().unwrap().shrink_to_fit();
    let values = document["records"].as_array().unwrap();
    assert_eq!(values.len(), values.capacity());
    let original = values.as_ptr();
    LARGE.with(|count| count.set(Some(0)));
    merge_patch_in_place(&mut document, &patch).unwrap();
    let count = LARGE.with(|count| count.replace(None)).unwrap();
    assert_eq!(document["records"], patch["records"]);
    assert_eq!(document["keep"], true);
    println!("large allocations: {count}");
    assert_eq!(count, 0, "large allocations");
    assert_eq!(document["records"].as_array().unwrap().as_ptr(), original);
}

#[test]
fn array_replacement_keeps_exact_patch_semantics() {
    for (mut current, patch) in [
        (
            json!([1, {"old": true}, "hi"]),
            json!([2, {"new": null}, "bye"]),
        ),
        (json!([1, 2, 3]), json!([4])),
        (json!([1]), json!([2, 3, 4])),
        (json!([{"keep": true}]), json!({"replace": true})),
        (json!({"a": 1}), json!([{"b": null}])),
        (json!([1, 2]), json!(null)),
        (json!([]), json!([])),
    ] {
        merge_patch_in_place(&mut current, &patch).unwrap();
        assert_eq!(current, patch);
        assert_eq!(
            serde_json::to_string(&current).unwrap(),
            serde_json::to_string(&patch).unwrap()
        );
    }
    let mut spare = Vec::with_capacity(8192);
    spare.push(json!(1));
    let mut original = Value::Array(spare);
    merge_patch_in_place(&mut original, &json!([2])).unwrap();
    assert_eq!(original, json!([2]));
    assert_eq!(original.as_array().unwrap().capacity(), 1);
}
