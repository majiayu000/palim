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
fn forward_replacement_reuses_payload_map_structure() {
    let old = json!("previous");
    let payload = serde_json::Value::Object(
        (0..4096)
            .map(|i| (format!("key-{i:04}"), json!({"n": i, "value": "sample"})))
            .collect(),
    );
    let delta = palim::Delta::from_value(json!([old, payload])).unwrap();
    let expected = json!([0, payload]);
    let (_, clone_allocs) = measured(|| expected.clone());
    let (forward, allocs) = measured(|| delta.to_forward_only());
    eprintln!("forward={allocs}, clone={clone_allocs}");
    assert_eq!(forward.as_value(), &expected);
    assert_eq!(forward.patch(&old).unwrap(), payload);
    assert!(
        allocs <= clone_allocs + 2,
        "forward={allocs}, clone={clone_allocs}"
    );
}

#[test]
fn forward_replacement_matches_json_value_conversion() {
    let mut cases = vec![
        json!(null),
        json!("a/β"),
        json!(true),
        json!(-4),
        json!(0.3),
        json!([1, false, {"~": "β", "empty": []}]),
        json!({"$serde_json::private::Number": "not a number marker"}),
    ];
    #[cfg(feature = "exact-numbers")]
    for number in [
        "1E7",
        "2e4",
        "-0",
        "1.2300E-5",
        "123456789012345678901234567890",
    ] {
        let raw = serde_json::from_str::<serde_json::Value>(number).unwrap();
        cases.push(serde_json::Value::Array(vec![raw]));
    }
    #[cfg(not(feature = "exact-numbers"))]
    cases.push(json!(u64::MAX));
    for payload in cases {
        let expected = json!([0, &payload]);
        let delta =
            palim::Delta::from_value(serde_json::Value::Array(vec![json!("before"), payload]))
                .unwrap();
        assert_eq!(delta.to_forward_only().as_value(), &expected);
        assert_eq!(
            delta.to_forward_only().patch(&json!("before")).unwrap(),
            expected[1]
        );
    }
}
