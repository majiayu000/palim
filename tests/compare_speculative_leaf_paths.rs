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
fn unordered_speculative_leaf_checks_do_not_allocate_paths() {
    let key = "/~".repeat(128);
    let left = json!({(&key): (0..64).map(|i| format!("left-{i}")).collect::<Vec<_>>()});
    let right = json!({(&key): (0..64).map(|i| format!("right-{i}")).collect::<Vec<_>>()});
    let opts = CompareOptions {
        unordered: Some(Arc::new(|_| true)),
        absolute_tolerance: 0.1,
        ..Default::default()
    };
    let oracle = CompareOptions {
        node_filter: Some(Arc::new(|_, _, _| true)),
        ..opts.clone()
    };
    let expected = compare(&left, &right, &oracle).unwrap();
    COST.set(Some((0, 0)));
    let actual = compare(&left, &right, &opts).unwrap();
    let cost = COST.replace(None).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(actual.differences.len(), 128);
    eprintln!(
        "speculative visits={} allocations={} bytes={}",
        actual.visited, cost.0, cost.1
    );
    assert!(
        cost.0 < 800,
        "unused speculative pointer allocations: {}",
        cost.0
    );
}

#[test]
fn speculative_leaf_checks_preserve_exact_reports_and_budget_errors() {
    let fixtures = [
        (
            json!({"a/~":[true,"é", null, 1, {"x/~":false}]}),
            json!({"a/~":["x",false, null,1.01,{"x/~":true}]}),
        ),
        (
            json!({"a/~":[{"x/~":true}, {"z":1}, null]}),
            json!({"a/~":[{"x/~":false},{"y":1},false]}),
        ),
    ];
    for (left, right) in fixtures {
        for keyed in [false, true] {
            for budget in (0..100).map(Some).chain([None]) {
                for differences in [None, Some(0), Some(2)] {
                    let opts = CompareOptions {
                        unordered: Some(Arc::new(|_| true)),
                        object_hash: keyed
                            .then(|| Arc::new(|_: &Value, _: usize| None) as palim::ObjectHash),
                        absolute_tolerance: 0.1,
                        max_comparisons: budget,
                        max_differences: differences,
                        ..Default::default()
                    };
                    let oracle = CompareOptions {
                        node_filter: Some(Arc::new(|_, _, _| true)),
                        ..opts.clone()
                    };
                    assert_eq!(
                        compare(&left, &right, &opts),
                        compare(&left, &right, &oracle),
                        "keyed={keyed} budget={budget:?} differences={differences:?}"
                    );
                }
            }
        }
    }
}
