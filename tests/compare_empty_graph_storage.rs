use palim::{CompareOptions, compare};
use serde_json::{Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::Arc,
};

thread_local! { static COST: Cell<Option<(usize, usize)>> = const { Cell::new(None) }; }
struct Tracker;
#[global_allocator]
static GLOBAL: Tracker = Tracker;
fn account(size: usize) {
    let _ = COST.try_with(|c| {
        if let Some((n, b)) = c.get() {
            c.set(Some((n + 1, b + size)));
        }
    });
}
unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        account(l.size());
        unsafe { System.alloc(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        account(n);
        unsafe { System.realloc(p, l, n) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}

#[test]
fn disjoint_matcher_skips_augmenting_workspace() {
    let left = Value::Array((0..4096).map(|i| json!(i)).collect());
    let right = json!(["new", true, null, "other"]);
    let opts = CompareOptions {
        array_item_matcher: Some(Arc::new(|_, l, r| l == r)),
        node_filter: Some(Arc::new(|_, l, r| l.is_some() && r.is_some())),
        ..Default::default()
    };
    COST.set(Some((0, 0)));
    let report = compare(&left, &right, &opts).unwrap();
    let cost = COST.replace(None).unwrap();
    assert!(report.differences.is_empty() && report.moves.is_empty());
    assert_eq!(report.similarity, 1.0);
    assert_eq!(report.visited, 16385 + 4100);
    println!("allocations={}, bytes={}", cost.0, cost.1);
    assert!(cost.1 < 185_000, "empty graph workspace bytes: {}", cost.1);
}

#[test]
fn disjoint_matcher_keeps_additions_removals_and_budget_paths() {
    let left = json!({"a/~": [1, 2, 3]});
    let right = json!({"a/~": [4, 5]});
    let mut options = CompareOptions {
        array_item_matcher: Some(Arc::new(|_, l, r| l == r)),
        ..Default::default()
    };
    let result = compare(&left, &right, &options).unwrap();
    assert_eq!(result.visited, 13);
    assert_eq!(result.similarity, 0.0);
    assert!(result.moves.is_empty());
    assert_eq!(
        serde_json::to_value(result.differences).unwrap(),
        json!([
            {"path":"/a~1~0/0", "right":4},
            {"path":"/a~1~0/1", "right":5},
            {"path":"/a~1~0/0", "left":1},
            {"path":"/a~1~0/1", "left":2},
            {"path":"/a~1~0/2", "left":3}
        ])
    );
    options.max_comparisons = Some(7);
    let error = compare(&left, &right, &options).unwrap_err();
    assert_eq!(error.path, "/a~1~0/1");
    assert_eq!(error.message, "comparison exceeds max_comparisons");
}
