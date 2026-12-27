use palim::{Delta, ForwardDelta, TextPatchOptions, diff, patch, patch_fuzzy, patch_owned};
use serde_json::{Map, Value, json};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Tracker;
thread_local! {
    static LARGE: Cell<Option<usize>> = const { Cell::new(None) };
}
#[global_allocator]
static ALLOCATOR: Tracker = Tracker;
const SIZE: usize = 131_071;

fn count(size: usize) {
    if size >= SIZE {
        let _ = LARGE.try_with(|c| {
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
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size);
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[test]
fn borrowed_object_avoids_cloning_discarded_members() {
    let source = json!({
        "untouched": {"v": 9},
        "remove": "x".repeat(SIZE),
        "replace": "y".repeat(SIZE),
        "nested": {"kept":true,"n":1}
    });
    let expected = json!({
        "untouched": {"v": 9},
        "replace": 7,
        "nested": {"kept":true,"n":2},
        "new": [1,2]
    });
    let delta = diff(&source, &expected).unwrap().unwrap();
    LARGE.with(|c| c.set(Some(0)));
    let result = patch(&source, &delta);
    let requests = LARGE.with(|c| c.replace(None)).unwrap();
    assert_eq!(result.unwrap(), expected);
    assert_eq!(source["remove"].as_str().unwrap().len(), SIZE);
    eprintln!("large discarded input copies: {requests}");
    assert_eq!(requests, 0);
}

#[test]
fn borrowed_object_preserves_owned_order_and_errors() {
    let mut fields = Map::new();
    for (k, v) in [
        ("z", json!("remove")),
        ("a/b~", json!(1)),
        ("q", json!([1, 2, 3])),
        ("b", json!("keep")),
        ("n", json!({"inside":"old"})),
    ] {
        fields.insert(k.into(), v);
    }
    let left = Value::Object(fields);
    let mut changes = Map::new();
    for (k, v) in [
        ("z", json!(["remove", 0, 0])),
        ("a/b~", json!([1, 9])),
        ("n", json!({"inside":["old","new"]})),
        ("q", json!({"_t":"a","_1":[2,0,0],"1":[5]})),
        ("zz", json!([4])),
    ] {
        changes.insert(k.into(), v);
    }
    let delta = Delta::from_value(Value::Object(changes)).unwrap();
    let owned = patch_owned(left.clone(), &delta).unwrap();
    let result = patch(&left, &delta).unwrap();
    assert_eq!(result.to_string(), owned.to_string());
    assert_eq!(
        patch_fuzzy(&left, &delta, &TextPatchOptions::default())
            .unwrap()
            .to_string(),
        owned.to_string()
    );
    for raw in [
        json!({"a/b~":[0,9],"z":["remove",0,0]}),
        json!({"a/b~":[0,0,0],"z":["remove",0,0]}),
        json!({"absent":[1,9],"z":["remove",0,0]}),
        json!({"absent":[1,0,0],"z":["remove",0,0]}),
        json!({"a/b~":[4],"z":["remove",0,0]}),
        json!({"n":{"inside":["wrong","new"]},"z":["remove",0,0]}),
        json!({"q":{"_t":"a","_4":[9,0,0]},"z":["remove",0,0]}),
    ] {
        let delta = Delta::from_value(raw).unwrap();
        let a = patch(&left, &delta).unwrap_err();
        let b = patch_owned(left.clone(), &delta).unwrap_err();
        assert_eq!((a.path, a.message), (b.path, b.message));
    }
    let forward = ForwardDelta::from_value(json!({"a/b~":[0,9],"z":["different",0,0]})).unwrap();
    assert_eq!(forward.patch(&left).unwrap()["a/b~"], json!(9));
}
