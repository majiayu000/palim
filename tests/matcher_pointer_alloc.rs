use palim::{CompareOptions, CompareReport, compare};
use serde_json::json;
use std::sync::Arc;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};
thread_local! {static BYTES:Cell<Option<usize>> = const { Cell::new(None) };}
struct Measure;
#[global_allocator]
static GLOBAL: Measure = Measure;
unsafe impl GlobalAlloc for Measure {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = BYTES.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + usize::from(layout.size() >= 1000)));
            }
        });
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let _ = BYTES.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + usize::from(size >= 1000)));
            }
        });
        unsafe { System.realloc(p, layout, size) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) }
    }
}
fn measured(f: impl FnOnce() -> CompareReport) -> (CompareReport, usize) {
    BYTES.set(Some(0));
    let v = f();
    (v, BYTES.replace(None).unwrap())
}

#[test]
fn custom_array_matching_builds_index_paths_only_when_needed() {
    let key = "k".repeat(513);
    let value = json!({(key.clone()): [0, 1, 2, 3, 4, 5, 6, 7]});
    let options = CompareOptions {
        unordered: Some(Arc::new(|_| true)),
        array_item_matcher: Some(Arc::new(|_, a, b| a == b)),
        ..CompareOptions::default()
    };
    let (actual, allocations) = measured(|| compare(&value, &value, &options).unwrap());
    assert_eq!(actual.similarity, 1.0);
    assert!(actual.differences.is_empty());
    assert!(actual.moves.is_empty());
    let constrained = CompareOptions {
        max_comparisons: Some(2),
        ..options
    };
    let error = compare(&value, &value, &constrained).unwrap_err();
    assert_eq!(error.path, format!("/{key}/0"));
    eprintln!(
        "long index path allocations={allocations}, visits={}",
        actual.visited
    );
    assert!(
        allocations < 50,
        "long index path allocations={allocations}"
    );
}

#[test]
fn scalar_moves_do_not_build_an_origin_mapping() {
    let key = "k".repeat(1025);
    let left = json!({(key.clone()): ["first", "second"]});
    let right = json!({(key.clone()): ["second", "first"]});
    let options = CompareOptions {
        array_item_matcher: Some(Arc::new(|_, a, b| a == b)),
        ..CompareOptions::default()
    };
    let (actual, allocations) = measured(|| compare(&left, &right, &options).unwrap());
    assert!(actual.differences.is_empty());
    assert_eq!(actual.similarity, 0.5);
    assert_eq!(actual.visited, 10);
    assert_eq!(actual.moves.len(), 2);
    for (i, movement) in actual.moves.iter().enumerate() {
        assert_eq!(movement.path, format!("/{key}/{i}"));
        assert_eq!(movement.from, format!("/{key}/{}", 1 - i));
    }
    eprintln!("long index path allocations={allocations}");
    assert!(
        allocations <= 18,
        "long index path allocations={allocations}"
    );
}

#[test]
fn augmenting_path_visits_do_not_allocate_diagnostic_paths() {
    let key = "k".repeat(1025);
    let value = json!({(key.clone()): vec!["same"; 32]});
    let options = CompareOptions {
        unordered: Some(Arc::new(|_| true)),
        array_item_matcher: Some(Arc::new(|_, a, b| a == b)),
        ..CompareOptions::default()
    };
    let (report, allocations) = measured(|| compare(&value, &value, &options).unwrap());
    assert_eq!(report.similarity, 1.0);
    assert!(report.differences.is_empty());
    assert!(report.moves.is_empty());
    assert_eq!(report.visited, 1586);
    let constrained = CompareOptions {
        max_comparisons: Some(1028),
        ..options
    };
    let error = compare(&value, &value, &constrained).unwrap_err();
    assert_eq!(error.path, format!("/{key}/1"));
    eprintln!("long index path allocations={allocations}");
    assert!(
        allocations < 150,
        "long index path allocations={allocations}"
    );
}
