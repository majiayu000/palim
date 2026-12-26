use palim::{CompareOptions, compare};
use serde_json::{Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::Arc,
};

struct Tracker;
thread_local! { static BYTES: Cell<Option<usize>> = const { Cell::new(None) }; }
#[global_allocator]
static GLOBAL: Tracker = Tracker;

fn record(size: usize) {
    let _ = BYTES.try_with(|c| {
        if let Some(n) = c.get() {
            c.set(Some(n + size));
        }
    });
}
unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record(size);
        unsafe { System.realloc(p, layout, size) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) }
    }
}

#[test]
fn one_sided_unkeyed_rows_do_not_build_a_matching_graph() {
    let mut left: Vec<Value> = (0..4096).map(|i| json!(i)).collect();
    left.push(json!({"id":"kept"}));
    let right = json!([{"id":"kept"}]);
    let options = CompareOptions {
        unordered: Some(Arc::new(|_| true)),
        object_hash: Some(Arc::new(|v, _| v.get("id")?.as_str().map(str::to_owned))),
        node_filter: Some(Arc::new(|_, l, r| l.is_some() && r.is_some())),
        ..Default::default()
    };
    BYTES.set(Some(0));
    let result = compare(&Value::Array(left), &right, &options).unwrap();
    let bytes = BYTES.replace(None).unwrap();
    assert!(result.differences.is_empty());
    assert!(result.moves.is_empty());
    assert_eq!(result.similarity, 1.0);
    eprintln!(
        "one-sided unkeyed workspace bytes={bytes}, visited={}",
        result.visited
    );
    assert!(bytes < 220_000, "observed {bytes} allocated bytes");
}
