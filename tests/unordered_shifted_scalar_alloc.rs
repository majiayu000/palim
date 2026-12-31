use palim::{CompareOptions, compare};
use serde_json::{Value, json};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

struct Counter;
thread_local! { static CALLS: Cell<Option<usize>> = const { Cell::new(None) }; }
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = CALLS.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + 1));
            }
        });
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static COUNTER: Counter = Counter;
fn measure(left: &Value, right: &Value, options: &CompareOptions) -> (palim::CompareReport, usize) {
    CALLS.set(Some(0));
    let report = compare(left, right, options).unwrap();
    (report, CALLS.replace(None).unwrap())
}
#[test]
fn unordered_shifted_identical_strings_avoid_paths() {
    let left = json!((0..2048).map(|i| format!("row-{i}")).collect::<Vec<_>>());
    let mut right = left.clone();
    right.as_array_mut().unwrap().reverse();
    let options = CompareOptions {
        unordered: Some(Arc::new(|path| path.is_empty())),
        ..Default::default()
    };
    let (same, baseline) = measure(&left, &left, &options);
    let (reversed, actual) = measure(&left, &right, &options);
    assert!(reversed.differences.is_empty() && reversed.moves.is_empty());
    assert_eq!(reversed.similarity, same.similarity);
    assert_eq!(reversed.visited, same.visited);
    eprintln!(
        "same index {baseline}; reversed {actual}, visited {}",
        reversed.visited
    );
    assert_eq!(actual, baseline);
}

#[test]
fn shifted_scalar_matcher_keeps_target_callback_and_difference_paths() {
    let left = json!(["alpha old", "beta old"]);
    let right = json!(["beta new", "alpha new"]);
    let options = CompareOptions {
        unordered: Some(Arc::new(|_| true)),
        array_item_matcher: Some(Arc::new(|_, a, b| {
            a.as_str().unwrap().split_whitespace().next()
                == b.as_str().unwrap().split_whitespace().next()
        })),
        custom_equal: Some(Arc::new(
            |path, _, _| {
                if path == "/1" { Some(true) } else { None }
            },
        )),
        ..Default::default()
    };
    let report = compare(&left, &right, &options).unwrap();
    assert!(report.moves.is_empty());
    assert_eq!(report.differences.len(), 1);
    assert_eq!(report.differences[0].path, "/0");
    assert_eq!(report.differences[0].left, Some(json!("beta old")));
    assert_eq!(report.differences[0].right, Some(json!("beta new")));
    assert_eq!(report.similarity, 0.5);
}
