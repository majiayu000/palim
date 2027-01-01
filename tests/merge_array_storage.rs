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

#[test]
fn full_array_reuses_equal_byte_string_payloads() {
    let mut records: Vec<Value> = (0..64).map(|_| Value::String("é".repeat(32768))).collect();
    let next: Vec<Value> = (0..64)
        .map(|i| {
            Value::String(if i % 2 == 0 {
                "é".repeat(32768)
            } else {
                "A".repeat(65536)
            })
        })
        .collect();
    records.shrink_to_fit();
    assert_eq!(records.capacity(), records.len());
    let mut document = json!({"keep":true});
    document["records"] = Value::Array(records);
    let mut patch = json!({});
    patch["records"] = Value::Array(next);
    LARGE.with(|count| count.set(Some(0)));
    merge_patch_in_place(&mut document, &patch).unwrap();
    let count = LARGE.with(|count| count.replace(None)).unwrap();
    assert_eq!(document["records"], patch["records"]);
    assert_eq!(document["keep"], true);
    println!("large string allocations: {count}");
    assert_eq!(count, 0);
}

#[test]
fn mixed_array_replaces_objects_and_releases_spare_string_capacity() {
    let mut spare = String::with_capacity(65536);
    spare.push_str("old");
    let mut document = Value::Array(vec![
        Value::String(spare),
        json!("é"),
        json!("long"),
        json!("x"),
        json!({"discard":true}),
        json!(["old"]),
        json!(true),
        json!("before"),
    ]);
    let patch = json!(["new","ab","x","long",{"literal":null},[null],"after",null]);
    merge_patch_in_place(&mut document, &patch).unwrap();
    assert_eq!(
        serde_json::to_vec(&document).unwrap(),
        serde_json::to_vec(&patch).unwrap()
    );
    let Value::String(first) = &document[0] else {
        unreachable!()
    };
    assert!(first.capacity() < 65536);
}

#[test]
fn matrix_replacement_reuses_full_row_buffers() {
    let mut matrix = Value::Array(vec![Value::Array(vec![Value::Bool(false); 4096]); 32]);
    let patch = Value::Array(vec![Value::Array(vec![Value::Bool(true); 4096]); 32]);
    let rows = matrix.as_array().unwrap();
    assert_eq!(rows.capacity(), rows.len());
    for row in rows {
        let values = row.as_array().unwrap();
        assert_eq!(values.capacity(), values.len());
    }
    LARGE.with(|count| count.set(Some(0)));
    merge_patch_in_place(&mut matrix, &patch).unwrap();
    let count = LARGE.with(|count| count.replace(None)).unwrap();
    assert_eq!(matrix, patch);
    println!("large row allocations: {count}");
    assert_eq!(count, 0);
}

#[test]
fn ragged_rows_replace_objects_literally_and_release_spare_capacity() {
    let mut spare = Vec::with_capacity(4096);
    spare.push(json!("old"));
    let mut matrix = Value::Array(vec![
        Value::Array(spare),
        json!([{"discard":true}, ["é", "x"]]),
        json!([1, 2]),
        json!([]),
        json!(false),
    ]);
    let patch = json!([["new"], [{"literal":null}, ["ab", null]], [3], [null, 4], [5]]);
    merge_patch_in_place(&mut matrix, &patch).unwrap();
    assert_eq!(
        serde_json::to_vec(&matrix).unwrap(),
        serde_json::to_vec(&patch).unwrap()
    );
    assert_eq!(matrix[0].as_array().unwrap().capacity(), 1);
}
