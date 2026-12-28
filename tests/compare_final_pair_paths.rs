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
fn matched_scalar_leaves_avoid_unused_final_pointers() {
    let key = "/~".repeat(512);
    let values = (0..1024)
        .map(|i| match i % 4 {
            0 => Value::Null,
            1 => json!(true),
            2 => json!("界🙂"),
            _ => json!(i),
        })
        .collect::<Vec<_>>();
    let v = json!({(key): values});
    let options = CompareOptions {
        unordered: Some(Arc::new(|_| true)),
        ..Default::default()
    };
    COST.set(Some((0, 0)));
    let actual = compare(&v, &v, &options).unwrap();
    let cost = COST.replace(None).unwrap();
    assert!(actual.differences.is_empty() && actual.moves.is_empty());
    assert_eq!(actual.similarity, 1.0);
    assert_eq!(actual.visited, 4568);
    eprintln!(
        "final scalar pairs visits={} allocations={} bytes={}",
        actual.visited, cost.0, cost.1
    );
    assert!(cost.1 < 250_000, "unused final path bytes: {}", cost.1);
}

#[test]
fn same_index_pair_lazy_paths_match_callbacks_and_budget_diagnostics() {
    let fixtures = [
        (
            json!({"a/~":[true,"界",123,null, false]}),
            json!({"a/~":[true,"界",123,null,false]}),
        ),
        (
            json!({"a/~":[true,123, false, "界", null]}),
            json!({"a/~":[true,123,"界",false, null]}),
        ),
        (
            json!({"a/~":[{"id":"a","old":true},{"id":"b","old":false}]}),
            json!({"a/~":[{"id":"a","new":true},{"id":"b","new":false}]}),
        ),
        (
            json!({"a/~":[{"id":"a","old":true},{"id":"b","old":false}]}),
            json!({"a/~":[{"id":"b","new":true},{"id":"a","new":false}]}),
        ),
    ];
    for (left, right) in fixtures {
        // Explicit matcher takes precedence and preserves matching-work accounting.
        for unordered in [false, true] {
            for budget in (0..40).map(Some).chain([None]) {
                for max_differences in [None, Some(0), Some(2)] {
                    let opts = CompareOptions {
                        array_item_matcher: Some(Arc::new(|_, l, r| {
                            match (l.get("id"), r.get("id")) {
                                (Some(a), Some(b)) => a == b,
                                _ => l == r,
                            }
                        })),
                        unordered: Some(Arc::new(move |_| unordered)),
                        max_comparisons: budget,
                        max_differences,
                        ..Default::default()
                    };
                    let expected_opts = CompareOptions {
                        node_filter: Some(Arc::new(|_, _, _| true)),
                        custom_equal: Some(Arc::new(|_, _, _| None)),
                        ..opts.clone()
                    };
                    let a = compare(&left, &right, &opts);
                    let b = compare(&left, &right, &expected_opts);
                    assert_eq!(
                        a, b,
                        "unordered={unordered}, budget={budget:?}, max_differences={max_differences:?}"
                    );
                }
            }
        }
    }
}
