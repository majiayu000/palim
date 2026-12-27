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
fn matching_visits_skip_unused_diagnostic_paths() {
    let key = "/~".repeat(512);
    let values = (0..1024)
        .map(|i| match i % 4 {
            0 => Value::Null,
            1 => json!(true),
            2 => json!("界🙂"),
            _ => json!(1),
        })
        .collect::<Vec<_>>();
    let v = json!({(key): values});
    let options = CompareOptions {
        unordered: Some(Arc::new(|_| true)),
        ..Default::default()
    };
    COST.set(Some((0, 0)));
    let report = compare(&v, &v, &options).unwrap();
    let cost = COST.replace(None).unwrap();
    assert!(report.differences.is_empty() && report.moves.is_empty());
    assert_eq!(report.similarity, 1.0);
    assert_eq!(report.visited, 3586);
    eprintln!(
        "scalar comparison visits={} allocations={} requested_bytes={}",
        report.visited, cost.0, cost.1
    );
    assert!(
        cost.1 < 8_500_000,
        "unused diagnostic path bytes: {}",
        cost.1
    );
}

#[test]
fn keyed_matching_visits_skip_unused_diagnostic_paths() {
    let key = "/~".repeat(256);
    let values = (0..1024).map(|i| json!({"id": i})).collect::<Vec<_>>();
    let v = json!({(key): values});
    let options = CompareOptions {
        object_hash: Some(Arc::new(|v, _| v.get("id").map(Value::to_string))),
        ..Default::default()
    };
    COST.set(Some((0, 0)));
    let report = compare(&v, &v, &options).unwrap();
    let cost = COST.replace(None).unwrap();
    assert!(report.differences.is_empty() && report.moves.is_empty());
    assert_eq!(report.similarity, 1.0);
    assert_eq!(report.visited, 4098);
    eprintln!(
        "keyed comparison visits={} allocations={} requested_bytes={}",
        report.visited, cost.0, cost.1
    );
    assert!(
        cost.1 < 4_800_000,
        "unused diagnostic path bytes: {}",
        cost.1
    );
}

#[test]
fn matching_work_limit_errors_retain_index_and_numeric_charge() {
    let values = json!({"a/~": [123, false]});
    for (budget, index) in [
        (2, 0),
        (3, 0),
        (5, 0),
        (6, 1),
        (7, 0),
        (8, 0),
        (10, 0),
        (11, 1),
    ] {
        let options = CompareOptions {
            unordered: Some(Arc::new(|_| true)),
            max_comparisons: Some(budget),
            ..Default::default()
        };
        let err = compare(&values, &values, &options).unwrap_err();
        assert_eq!(err.path, format!("/a~1~0/{index}"), "budget {budget}");
        assert_eq!(err.message, "comparison exceeds max_comparisons");
    }
    let keyed = json!({"a/~": [{"id": "x"}, {"id": "y"}]});
    for (budget, index) in [(2, 0), (3, 1), (4, 0), (5, 1)] {
        let options = CompareOptions {
            object_hash: Some(Arc::new(|v, _| v.get("id").map(Value::to_string))),
            max_comparisons: Some(budget),
            ..Default::default()
        };
        let err = compare(&keyed, &keyed, &options).unwrap_err();
        assert_eq!(err.path, format!("/a~1~0/{index}"), "budget {budget}");
        assert_eq!(err.message, "comparison exceeds max_comparisons");
    }
}
