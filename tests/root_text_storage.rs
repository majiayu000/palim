use palim::{
    Delta, ForwardDelta, TextPatchOptions, apply_text_patch, patch, patch_fuzzy, patch_owned,
};
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Tracker;
thread_local! {
    static COUNT: Cell<Option<usize>> = const { Cell::new(None) };
}
const SIZE: usize = 131_071;
#[global_allocator]
static ALLOCATOR: Tracker = Tracker;
fn count(n: usize) {
    if n == SIZE {
        let _ = COUNT.try_with(|c| {
            if let Some(old) = c.get() {
                c.set(Some(old + 1));
            }
        });
    }
}
unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, n: usize) -> *mut u8 {
        count(n);
        unsafe { System.realloc(ptr, layout, n) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}
fn measure<T>(f: impl FnOnce() -> T) -> (T, usize) {
    COUNT.with(|c| c.set(Some(0)));
    let result = f();
    (result, COUNT.with(|c| c.replace(None)).unwrap())
}
#[test]
fn borrowed_root_text_patch_does_not_clone_baseline() {
    let source = format!("abc{}", "x".repeat(SIZE - 3));
    let before = json!(&source);
    let expected = json!(format!("aBc{}", &source[3..]));
    let wire = "@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n";
    let delta = Delta::from_value(json!([wire, 0, 2])).unwrap();
    let forward = ForwardDelta::from_value(json!([wire, 0, 2])).unwrap();
    let owned = before.clone();
    let (owned_result, owned_count) = measure(|| patch_owned(owned, &delta));
    let (borrowed, borrowed_count) = measure(|| patch(&before, &delta));
    let (forward_result, forward_count) = measure(|| forward.patch(&before));
    let options = TextPatchOptions::default();
    let (direct, direct_count) = measure(|| apply_text_patch(&source, wire, &options));
    let (fuzzy, fuzzy_count) = measure(|| patch_fuzzy(&before, &delta, &options));
    assert_eq!(owned_result.unwrap(), expected);
    assert_eq!(borrowed.unwrap(), expected);
    assert_eq!(forward_result.unwrap(), expected);
    assert_eq!(fuzzy.unwrap(), expected);
    assert_eq!(direct.unwrap(), expected.as_str().unwrap());
    eprintln!(
        "strict borrowed={borrowed_count} owned={owned_count}; forward={forward_count}; fuzzy={fuzzy_count} direct={direct_count}"
    );
    assert_eq!(
        (borrowed_count, forward_count, fuzzy_count),
        (owned_count, owned_count, direct_count)
    );
}
#[test]
fn borrowed_root_text_preserves_errors_and_fuzzy_semantics() {
    let wire = "@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n";
    let delta = Delta::from_value(json!([wire, 0, 2])).unwrap();
    let options = TextPatchOptions::default();
    for value in [
        json!({}),
        json!([]),
        json!(null),
        json!(1),
        json!("xyz"),
        json!("prefix abc"),
    ] {
        assert_eq!(patch(&value, &delta), patch_owned(value.clone(), &delta));
    }
    assert_eq!(
        patch_fuzzy(&json!("prefix abc"), &delta, &options).unwrap(),
        json!("prefix aBc")
    );
    let mut deep = json!(null);
    for _ in 0..130 {
        deep = json!([deep]);
    }
    assert_eq!(patch(&deep, &delta), patch_owned(deep.clone(), &delta));
}
