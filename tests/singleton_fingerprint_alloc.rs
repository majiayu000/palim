use palim::{CompareOptions, compare};
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counter;
thread_local! {
    static CALLS: Cell<Option<usize>> = const { Cell::new(None) };
}

#[global_allocator]
static ALLOCATOR: Counter = Counter;

unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = CALLS.try_with(|calls| {
            if let Some(count) = calls.get() {
                calls.set(Some(count + 1));
            }
        });
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[test]
fn singleton_fingerprint_avoids_child_workspace() {
    let items: Vec<_> = (0..512)
        .map(|i| json!([{"id": format!("row-{i}")}]))
        .collect();
    let mut reversed = items.clone();
    reversed.reverse();
    let left = json!(items);
    let right = json!(reversed);
    let options = CompareOptions {
        unordered: Some(std::sync::Arc::new(|path| path.is_empty())),
        ..Default::default()
    };
    CALLS.set(Some(0));
    let report = compare(&left, &right, &options).unwrap();
    let count = CALLS.replace(None).unwrap();
    assert!(report.differences.is_empty() && report.moves.is_empty());
    assert_eq!(report.similarity, 1.0);
    assert_eq!(report.visited, 6657);
    eprintln!(
        "singleton fingerprint allocations: {count}, visited: {}",
        report.visited
    );
    assert!(count <= 10440, "observed {count} allocations");
}
