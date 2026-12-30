use palim::{Delta, TextPatchOptions, diff, patch, patch_fuzzy, patch_owned, unpatch};
use serde_json::{Map, Value, json};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Tracker;
thread_local! { static COUNT: Cell<Option<usize>> = const { Cell::new(None) }; }
const SIZE: usize = 131_071;
#[global_allocator]
static ALLOC: Tracker = Tracker;
fn count(size: usize) {
    if size == SIZE {
        let _ = COUNT.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + 1));
            }
        });
    }
}
unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size);
        unsafe { System.realloc(p, layout, size) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) }
    }
}
fn track(f: impl FnOnce() -> Result<Value, palim::Error>) -> (Value, usize) {
    COUNT.with(|c| c.set(Some(0)));
    let result = f();
    let count = COUNT.with(|c| c.replace(None).unwrap());
    (result.unwrap(), count)
}

#[test]
fn borrowed_nested_object_replaces_and_removes_without_copying_payloads() {
    let source = json!({"status":1,"config":{"remove":"x".repeat(SIZE),"replace":"y".repeat(SIZE),"kept":true}});
    let expected = json!({"status":2,"config":{"replace":7,"kept":true,"new":false}});
    let delta = diff(&source, &expected).unwrap().unwrap();
    let forward = delta.to_forward_only();
    let owned = patch_owned(source.clone(), &delta).unwrap();
    let options = TextPatchOptions::default();
    let measured = [
        track(|| patch(&source, &delta)),
        track(|| patch_fuzzy(&source, &delta, &options)),
        track(|| forward.patch(&source)),
    ];
    let counts = measured.each_ref().map(|(_, copies)| *copies);
    eprintln!("discarded nested payload copies per mode: {counts:?}");
    for (result, _) in measured {
        assert_eq!(result.to_string(), owned.to_string());
        assert_eq!(result, expected);
    }
    assert_eq!(unpatch(&owned, &delta).unwrap(), source);
    assert_eq!(counts, [0; 3]);
}

#[test]
fn borrowed_array_child_object_preserves_exact_owned_order() {
    let mut source = Map::new();
    for (key, value) in [
        ("z", json!(1)),
        ("a/~", json!("old")),
        ("q", json!(2)),
        ("nested", json!({"x":1})),
    ] {
        source.insert(key.into(), value);
    }
    let source = json!([Value::Object(source)]);
    let delta = Delta::from_value(
        json!({"_t":"a","0":{"a/~":["old",0,0],"z":[1,3],"new":[true],"nested":{"x":[1,4]}}}),
    )
    .unwrap();
    let expected = patch_owned(source.clone(), &delta).unwrap();
    let a = patch(&source, &delta).unwrap();
    assert_eq!(a.to_string(), expected.to_string());
    assert_eq!(
        patch_fuzzy(&source, &delta, &TextPatchOptions::default())
            .unwrap()
            .to_string(),
        expected.to_string()
    );
    assert_eq!(
        delta.to_forward_only().patch(&source).unwrap().to_string(),
        expected.to_string()
    );
    assert_eq!(unpatch(&a, &delta).unwrap(), source);
}
