use palim::{DiffOptions, DiffPatcher, apply_json_patch, patch, unpatch};
use serde_json::{Value, json};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::{Arc, Mutex};

struct Tracker;
thread_local! { static LARGE: Cell<Option<usize>> = const { Cell::new(None) }; }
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
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count_large(size);
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[test]
fn projected_replacements_move_payloads_without_a_second_copy() {
    let payload = "x".repeat(64 * 1024);
    let object = json!({"kept":payload,"skip":true});
    let projected = json!({"kept":payload});
    let array = json!([object, false]);
    let projected_array = json!([projected]);
    let mut counts = Vec::new();
    for (left, right, expected, wire, paths) in [
        (
            json!(false),
            object.clone(),
            projected.clone(),
            json!([false, projected]),
            vec!["", "/kept", "/skip"],
        ),
        (
            json!(false),
            array.clone(),
            projected_array.clone(),
            json!([false, projected_array]),
            vec!["", "/0", "/0/kept", "/0/skip", "/1"],
        ),
        (
            json!({"a/~":false}),
            json!({"a/~":object}),
            json!({"a/~":projected}),
            json!({"a/~":[false,projected]}),
            vec!["", "/a~1~0", "/a~1~0/kept", "/a~1~0/skip"],
        ),
        (
            json!({"a/~":{"old":true}}),
            json!({"a/~":array}),
            json!({"a/~":projected_array}),
            json!({"a/~":[{"old":true},projected_array]}),
            vec![
                "",
                "/a~1~0",
                "/a~1~0/0",
                "/a~1~0/0/kept",
                "/a~1~0/0/skip",
                "/a~1~0/1",
            ],
        ),
    ] {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let observed = calls.clone();
        let engine = DiffPatcher::new(DiffOptions {
            node_filter: Some(Arc::new(move |path, _, _| {
                observed.lock().unwrap().push(path.to_owned());
                !path.ends_with("/skip") && !path.ends_with("/1")
            })),
            ..Default::default()
        });
        LARGE.set(Some(0));
        let delta = engine.diff(&left, &right).unwrap().unwrap();
        let allocations = LARGE.replace(None).unwrap();
        assert_eq!(delta.as_value(), &wire);
        assert_eq!(patch(&left, &delta).unwrap(), expected);
        assert_eq!(unpatch(&expected, &delta).unwrap(), left);
        assert_eq!(*calls.lock().unwrap(), paths);
        let rfc = delta.to_json_patch(&left).unwrap();
        assert_eq!(apply_json_patch(&left, &rfc).unwrap(), expected);
        eprintln!("replacement payload-sized allocations {allocations}");
        counts.push(allocations);
    }
    assert_eq!(counts, [1; 4], "one copy for each owned projected payload");
}

#[test]
fn projected_replacement_preserves_json_value_serialization() {
    let engine = DiffPatcher::new(DiffOptions {
        node_filter: Some(Arc::new(|path, _, _| !path.ends_with("/skip"))),
        ..Default::default()
    });
    let mut numbers: Vec<Value> = [
        "1E7",
        "2e4",
        "-0",
        "-0.0",
        "1.2300E-5",
        "1.0000",
        "18446744073709551615",
        "123456789012345678901234567890",
    ]
    .iter()
    .map(|raw| serde_json::from_str(raw).unwrap())
    .collect();
    // Keep the normal Value serializer contract for the projected payload,
    // even when arbitrary-precision spellings need normalization.
    numbers.push(json!({"$serde_json::private::Number":"literal object key"}));
    let expected = Value::Array(numbers);
    for left in [json!(false), json!({"old":1}), json!({"old":[false]})] {
        let right = Value::Array(vec![expected.clone(), json!({"skip":true})]);
        let projected = Value::Array(vec![expected.clone(), json!({})]);
        let delta = engine.diff(&left, &right).unwrap().unwrap();
        let wire = json!([left, projected]);
        assert_eq!(
            serde_json::to_string(delta.as_value()).unwrap(),
            serde_json::to_string(&wire).unwrap()
        );
        assert_eq!(patch(&left, &delta).unwrap(), wire[1]);
        assert_eq!(unpatch(&wire[1], &delta).unwrap(), left);
    }
}
