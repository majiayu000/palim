use palim::{DiffOptions, DiffPatcher};
use serde_json::{Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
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
fn disjoint_native_diff_skips_augmenting_workspace() {
    let left = Value::Array((0..4096).map(|i| json!(i)).collect());
    let right = json!(["new", true, null, "other"]);
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    let dp = DiffPatcher::new(DiffOptions {
        array_item_matcher: Some(Arc::new(move |_, a, b| {
            observed.fetch_add(1, Ordering::Relaxed);
            a == b
        })),
        ..Default::default()
    });
    COST.set(Some((0, 0)));
    let delta = dp.diff(&left, &right).unwrap().unwrap();
    let cost = COST.replace(None).unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 4096 * 4);
    assert_eq!(dp.patch(&left, &delta).unwrap(), right);
    assert_eq!(dp.unpatch(&right, &delta).unwrap(), left);
    let expected = DiffPatcher::default().diff(&left, &right).unwrap().unwrap();
    assert_eq!(delta, expected);
    println!("allocations={}, bytes={}", cost.0, cost.1);
    #[cfg(target_pointer_width = "64")]
    {
        let threshold = if cfg!(feature = "exact-numbers") {
            1_050_000
        } else {
            950_000
        };
        assert!(cost.1 < threshold, "workspace bytes: {}", cost.1);
    }
}

#[test]
fn nonempty_candidate_graph_keeps_matching_and_roundtrip() {
    let left = json!([{"id":1,"v":"a"},{"id":2,"v":"b"},{"id":3,"v":"c"}]);
    let right = json!([{"id":3,"v":"c"},{"id":1,"v":"a2"},{"id":4,"v":"d"}]);
    let dp = DiffPatcher::new(DiffOptions {
        array_item_matcher: Some(Arc::new(|_, a, b| a["id"] == b["id"])),
        ..Default::default()
    });
    let delta = dp.diff(&left, &right).unwrap().unwrap();
    assert_eq!(dp.patch(&left, &delta).unwrap(), right);
    assert_eq!(dp.unpatch(&right, &delta).unwrap(), left);
    assert_eq!(delta.as_value()["_2"], json!(["", 0, 3]));
}
