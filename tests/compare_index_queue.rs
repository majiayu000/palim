use palim::{CompareOptions, compare};
use serde_json::{Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::Arc,
};

struct Tracker;
thread_local! { static COST: Cell<Option<(usize, usize)>> = const { Cell::new(None) }; }
#[global_allocator]
static ALLOCATOR: Tracker = Tracker;
fn record(bytes: usize) {
    let _ = COST.try_with(|cost| {
        if let Some((calls, total)) = cost.get() {
            cost.set(Some((calls + 1, total + bytes)));
        }
    });
}
unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, bytes: usize) -> *mut u8 {
        record(bytes);
        unsafe { System.realloc(ptr, layout, bytes) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[test]
fn unique_unordered_scalar_labels_do_not_allocate_a_queue_per_label() {
    let left = Value::Array((0..4096).map(|i| json!(format!("label-{i}"))).collect());
    let mut right = left.clone();
    right.as_array_mut().unwrap().reverse();
    let options = CompareOptions {
        unordered: Some(Arc::new(|_| true)),
        ..Default::default()
    };
    COST.set(Some((0, 0)));
    let report = compare(&left, &right, &options).unwrap();
    let (calls, bytes) = COST.replace(None).unwrap();
    assert!(report.differences.is_empty() && report.moves.is_empty());
    assert_eq!(report.similarity, 1.0);
    assert_eq!(report.visited, 1 + 4096 * 3);
    println!("scalar allocation requests={calls}, requested bytes={bytes}");
    assert!(calls < 100, "singleton scalar queues allocated: {calls}");
}

#[test]
fn unique_ordered_object_identities_skip_singleton_queue_allocations() {
    let left = Value::Array((0..2048).map(|i| json!({"id":format!("id-{i}")})).collect());
    // Same positions, so no path remapping is needed. Each key callback still
    // owns its returned String; only the otherwise redundant queue is removed.
    let right = left.clone();
    let options = CompareOptions {
        object_hash: Some(Arc::new(|v, _| v.get("id")?.as_str().map(str::to_owned))),
        ..Default::default()
    };
    COST.set(Some((0, 0)));
    let report = compare(&left, &right, &options).unwrap();
    let (calls, bytes) = COST.replace(None).unwrap();
    assert!(report.differences.is_empty() && report.moves.is_empty());
    assert_eq!(report.similarity, 1.0);
    println!(
        "keyed allocation requests={calls}, requested bytes={bytes}, visited={}",
        report.visited
    );
    assert!(calls < 7000, "singleton keyed queues allocated: {calls}");
}

#[test]
fn duplicate_identities_keep_fifo_and_source_coordinates() {
    let left =
        json!([{"id":"a","v":"first"},{"id":"b"},{"id":"a","v":"second"},{"id":"a","v":"third"}]);
    let right = json!([{"id":"a","v":"first"},{"id":"a","v":"second"},{"id":"a","v":"changed"},{"id":"a","v":"new"}]);
    let options = CompareOptions {
        object_hash: Some(Arc::new(|v, _| v.get("id")?.as_str().map(str::to_owned))),
        ..Default::default()
    };
    let report = compare(&left, &right, &options).unwrap();
    assert_eq!(
        serde_json::to_value(&report.moves).unwrap(),
        json!([{"from":"/2","path":"/1"},{"from":"/3","path":"/2"}])
    );
    assert_eq!(
        serde_json::to_value(&report.differences).unwrap(),
        json!([
            {"path":"/2/v","left":"third","right":"changed"},
            {"path":"/3","right":{"id":"a","v":"new"}},
            {"path":"/1","left":{"id":"b"}}
        ])
    );
}
