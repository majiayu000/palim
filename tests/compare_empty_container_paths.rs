use palim::{CompareOptions, compare};
use serde_json::{Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::Arc,
};
thread_local! { static COST: Cell<Option<(usize,usize)>> = const { Cell::new(None) }; }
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
fn empty_children_do_not_allocate_unused_paths() {
    let mut entries = serde_json::Map::new();
    for i in 0..1024 {
        entries.insert(
            format!("{i:04}{}", "/~".repeat(64)),
            if i % 2 == 0 { json!([]) } else { json!({}) },
        );
    }
    entries.insert(
        "array/~".into(),
        Value::Array(
            (0..1024)
                .map(|i| if i % 2 == 0 { json!({}) } else { json!([]) })
                .collect(),
        ),
    );
    let value = Value::Object(entries);
    let opts = CompareOptions::default();
    COST.set(Some((0, 0)));
    let report = compare(&value, &value, &opts).unwrap();
    let cost = COST.replace(None).unwrap();
    assert_eq!(report.visited, 2050);
    assert_eq!(report.similarity, 1.0);
    assert!(report.differences.is_empty() && report.moves.is_empty());
    eprintln!(
        "empty-container visits={} allocations={} requested_bytes={}",
        report.visited, cost.0, cost.1
    );
    assert!(cost.0 < 32, "unused empty-container paths: {}", cost.0);
}

#[test]
fn empty_container_paths_preserve_callbacks_and_budgets() {
    let cases = [
        json!([]),
        json!({}),
        json!(null),
        json!([1]),
        json!({"x":1}),
    ];
    for a in &cases {
        for b in &cases {
            let left = json!({"a/~":[a, a], "z/~":a});
            let right = json!({"a/~":[b, a], "z/~":b});
            for budget in (0..12).map(Some).chain([None]) {
                for cap in [None, Some(0), Some(1)] {
                    let opts = CompareOptions {
                        max_comparisons: budget,
                        max_differences: cap,
                        ..Default::default()
                    };
                    let oracle = CompareOptions {
                        node_filter: Some(Arc::new(|_, _, _| true)),
                        custom_equal: Some(Arc::new(|_, _, _| None)),
                        ..opts.clone()
                    };
                    assert_eq!(
                        compare(&left, &right, &opts),
                        compare(&left, &right, &oracle)
                    );
                }
            }
        }
    }
    let value = json!({"empty/~":[]});
    let opts = CompareOptions {
        custom_equal: Some(Arc::new(|path, _, _| {
            (path == "/empty~1~0").then_some(false)
        })),
        ..Default::default()
    };
    assert_eq!(
        compare(&value, &value, &opts).unwrap().differences[0].path,
        "/empty~1~0"
    );
}
