use palim::{CompareOptions, compare};
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

struct Tracker;
thread_local! { static COUNTS: Cell<Option<(usize,usize)>> = const {Cell::new(None)}; }
#[global_allocator]
static GLOBAL: Tracker = Tracker;
fn track(size: usize) {
    let _ = COUNTS.try_with(|c| {
        if let Some((n, b)) = c.get() {
            c.set(Some((n + 1, b + size)));
        }
    });
}
unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        track(l.size());
        unsafe { System.alloc(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        track(n);
        unsafe { System.realloc(p, l, n) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}

#[test]
fn unordered_catalogue_fingerprints_skip_unused_scalar_paths() {
    let items: Vec<_> = (0..256)
        .map(|i| {
            json!({
               "row/~identifier": format!("item-{i}"),
               "price": i,
               "variants":[true,null,"standard"]
            })
        })
        .collect();
    let mut reversed = items.clone();
    reversed.reverse();
    let left = json!(items);
    let right = json!(reversed);
    let options = CompareOptions {
        unordered: Some(Arc::new(|p| p.is_empty())),
        ..Default::default()
    };
    COUNTS.set(Some((0, 0)));
    let report = compare(&left, &right, &options).unwrap();
    let (calls, bytes) = COUNTS.replace(None).unwrap();
    assert!(report.differences.is_empty());
    assert!(report.moves.is_empty());
    assert_eq!(report.similarity, 1.0);
    assert_eq!(report.visited, 8741);
    eprintln!(
        "catalogue fingerprint allocations={calls} requested bytes={bytes} visited={}",
        report.visited
    );
    assert!(calls < 10000, "observed {calls} allocations");
}

#[test]
fn fingerprint_budget_and_mixed_scalar_controls() {
    let left = json!([{"x/~": 12}, {"a": true}, {"x": [1,"é"]}, "note"]);
    let right = json!(["note", {"x":[1,"é"]}, {"a": true}, {"x/~":12}]);
    let options = CompareOptions {
        unordered: Some(Arc::new(|p| p.is_empty())),
        ..Default::default()
    };
    let report = compare(&left, &right, &options).unwrap();
    assert!(report.differences.is_empty() && report.moves.is_empty());
    assert_eq!(report.similarity, 1.0);
    // Exact visited accounting and the escaped pointer for each failed charge.
    let expected_paths = [
        "", "/0", "/1", "/1/x", "/1/x/0", "/1/x/0", "/1/x/1", "/2", "/2/a", "/3", "/3/x~1~0",
        "/3/x~1~0", "/3/x~1~0", "/0", "/0/x~1~0", "/0/x~1~0", "/0/x~1~0", "/3", "/3/x~1~0", "/1",
        "/1/a", "/2", "/2/a", "/2", "/2/x", "/2/x/0", "/2/x/0", "/2/x/1", "/1", "/1/x", "/1/x/0",
        "/1/x/1", "/3", "/0", "/3", "/2", "/1", "/0", "/0", "/1", "/1/x", "/1/x/0", "/1/x/1", "/2",
        "/2/a", "/3", "/3/x~1~0",
    ];
    assert_eq!(report.visited, expected_paths.len());
    for (budget, path) in expected_paths.iter().enumerate() {
        let options = CompareOptions {
            max_comparisons: Some(budget),
            ..options.clone()
        };
        let error = compare(&left, &right, &options).unwrap_err();
        assert_eq!(error.path, *path, "budget={budget}");
        assert_eq!(error.message, "comparison exceeds max_comparisons");
    }
    let options = CompareOptions {
        max_comparisons: Some(report.visited),
        ..options
    };
    assert_eq!(compare(&left, &right, &options).unwrap(), report);
}
