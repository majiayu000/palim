use palim::{Delta, PatchOperation};
use serde_json::{Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct Measure;
#[global_allocator]
static GLOBAL: Measure = Measure;
const LEN: usize = 1025;
thread_local! { static COUNTS: Cell<Option<(usize, usize)>> = const {Cell::new(None)}; }
fn count(size: usize) {
    let _ = COUNTS.try_with(|c| {
        if let Some((width, total)) = c.get() {
            c.set(Some((width + usize::from(size == LEN), total + size)));
        }
    });
}
unsafe impl GlobalAlloc for Measure {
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
fn move_free_native_export_does_not_allocate_move_workspace() {
    let source = Value::Array((0..LEN).map(|i| json!(i)).collect());
    let delta =
        Delta::from_value(json!({"_t":"a","_0":[0,0,0],"512":[true],"1000":[1000,false]})).unwrap();
    let expected = json!([
        {"op":"remove","path":"/0"},
        {"op":"add","path":"/512","value":true},
        {"op":"replace","path":"/1000","value":false}
    ]);
    COUNTS.set(Some((0, 0)));
    let patch = delta.to_json_patch(&source).unwrap();
    let (width, bytes) = COUNTS.replace(None).unwrap();
    assert_eq!(serde_json::to_value(&patch).unwrap(), expected);
    let mut actual = source.clone();
    json_patch::patch(&mut actual, &patch).unwrap();
    assert_eq!(actual, palim::patch(&source, &delta).unwrap());
    eprintln!("array-width allocations={width}; requested bytes={bytes}");
    assert_eq!(width, 1);
}

#[test]
fn move_workspace_preserves_move_and_non_move_exports() {
    let source = json!({"items":[1,2,3,4]});
    for change in [
        json!({"items":{"_t":"a","_0":[1,0,0],"2":[9], "1":[3,8]}}),
        json!({"items":{"_t":"a","_0":[1,2,3],"1":[3,9]}}),
        json!({"items":{"_t":"a","0":[1,10]}}),
    ] {
        let delta = Delta::from_value(change).unwrap();
        let patch = delta.to_json_patch(&source).unwrap();
        let mut actual = source.clone();
        json_patch::patch(&mut actual, &patch).unwrap();
        assert_eq!(actual, palim::patch(&source, &delta).unwrap());
        assert_eq!(
            patch
                .0
                .iter()
                .filter(|op| matches!(op, PatchOperation::Move(_)))
                .count(),
            usize::from(delta.as_value()["items"]["_0"][2] == 3)
        );
    }
}

#[test]
fn insert_delete_only_export_skips_survivor_mapping() {
    let source = Value::Array(vec![Value::Null; LEN]);
    let mut counts = Vec::new();
    for (change, expected) in [
        (
            json!({"_t":"a","1025":[true]}),
            json!([{"op":"add","path":"/1025","value":true}]),
        ),
        (
            json!({"_t":"a","_1":[null,0,0]}),
            json!([{"op":"remove","path":"/1"}]),
        ),
        (
            json!({"_t":"a","_1":[null,0,0],"_1024":[null,0,0],"0":[true],"500":[false]}),
            json!([{"op":"remove","path":"/1024"},{"op":"remove","path":"/1"},
                {"op":"add","path":"/0","value":true},{"op":"add","path":"/500","value":false}]),
        ),
    ] {
        let delta = Delta::from_value(change).unwrap();
        COUNTS.set(Some((0, 0)));
        let patch = delta.to_json_patch(&source).unwrap();
        let (width, bytes) = COUNTS.replace(None).unwrap();
        assert_eq!(serde_json::to_value(&patch).unwrap(), expected);
        let mut actual = source.clone();
        json_patch::patch(&mut actual, &patch).unwrap();
        assert_eq!(actual, palim::patch(&source, &delta).unwrap());
        eprintln!("insert/delete array-width allocations={width}; requested bytes={bytes}");
        counts.push(width);
    }
    assert_eq!(counts, [0, 0, 0]);
}
