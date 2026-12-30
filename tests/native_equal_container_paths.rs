use palim::{DiffOptions, DiffPatcher, diff, patch, unpatch};
use serde_json::{Map, Value, json};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::{Arc, Mutex};

struct Tracker;
thread_local! {
    static COUNT: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}
#[global_allocator]
static ALLOC: Tracker = Tracker;
fn track(size: usize) {
    let _ = COUNT.try_with(|c| {
        if let Some((calls, bytes)) = c.get() {
            c.set(Some((calls + 1, bytes + size)));
        }
    });
}
unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        track(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        track(size);
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[test]
fn native_diff_skips_paths_for_unchanged_container_members() {
    let mut catalogue = Map::new();
    for i in 0..256 {
        catalogue.insert(
            format!("product-{i:03}"),
            json!({"name":"desk", "sizes":[32, 48]}),
        );
        catalogue.insert(format!("stock-{i:03}"), json!([12, 16, 20]));
    }
    catalogue.insert("revision".into(), json!(1));
    let left = Value::Object(catalogue);
    let mut right = left.clone();
    right["revision"] = json!(2);

    COUNT.set(Some((0, 0)));
    let delta = diff(&left, &right).unwrap().unwrap();
    let (calls, bytes) = COUNT.replace(None).unwrap();
    assert_eq!(delta.as_value(), &json!({"revision":[1,2]}));
    assert_eq!(patch(&left, &delta).unwrap(), right);
    assert_eq!(unpatch(&right, &delta).unwrap(), left);
    eprintln!("catalogue delta: allocation requests={calls}; requested bytes={bytes}");
    assert!(
        calls < 100,
        "unchanged container paths should not be allocated"
    );
}

#[test]
fn native_equal_container_callbacks_keep_observation_order() {
    let left = json!({"a/~":{"size":12}, "b":[1,2], "revision":1});
    let right = json!({"a/~":{"size":12}, "b":[1,2], "revision":2});
    let paths = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::clone(&paths);
    let names = Arc::new(Mutex::new(Vec::new()));
    let properties = Arc::clone(&names);
    let engine = DiffPatcher::new(DiffOptions {
        node_filter: Some(Arc::new(move |path, _, _| {
            calls.lock().unwrap().push(path.to_owned());
            true
        })),
        property_filter: Some(Arc::new(move |key, _, _, _| {
            properties.lock().unwrap().push(key.to_owned());
            true
        })),
        ..Default::default()
    });
    let delta = engine.diff(&left, &right).unwrap().unwrap();
    assert_eq!(delta.as_value(), &json!({"revision":[1,2]}));
    assert_eq!(*paths.lock().unwrap(), ["", "/a~1~0", "/b", "/revision"]);
    assert_eq!(*names.lock().unwrap(), ["a/~", "b", "revision"]);
}
