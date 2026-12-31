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
fn borrowed_child_text_patches_reuse_the_original_input() {
    let source = format!("abc{}", "x".repeat(SIZE - 3));
    let expected = format!("aBc{}", &source[3..]);
    let wire = "@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n";
    let options = TextPatchOptions::default();
    let (_, direct_count) = measure(|| apply_text_patch(&source, wire, &options));
    let mut observed = Vec::new();
    let mut expected_counts = Vec::new();
    for (before, change, result) in [
        (
            json!([source, 9]),
            json!({"_t":"a", "0":[wire,0,2]}),
            json!([expected, 9]),
        ),
        (
            json!({"text":source,"n":0}),
            json!({"text":[wire,0,2],"n":[0,1]}),
            json!({"text":expected,"n":1}),
        ),
    ] {
        let delta = Delta::from_value(change.clone()).unwrap();
        let forward = ForwardDelta::from_value(change).unwrap();
        let owned = before.clone();
        let (owned_result, owned_count) = measure(|| patch_owned(owned, &delta));
        let (borrowed, borrowed_count) = measure(|| patch(&before, &delta));
        let (forward_result, forward_count) = measure(|| forward.patch(&before));
        let (fuzzy, fuzzy_count) = measure(|| patch_fuzzy(&before, &delta, &options));
        assert_eq!(owned_result.unwrap(), result);
        assert_eq!(borrowed.unwrap(), result);
        assert_eq!(forward_result.unwrap(), result);
        assert_eq!(fuzzy.unwrap(), result);
        eprintln!(
            "strict borrowed={borrowed_count} owned={owned_count}; forward={forward_count}; fuzzy={fuzzy_count} direct={direct_count}"
        );
        observed.push((borrowed_count, forward_count, fuzzy_count));
        expected_counts.push((owned_count, owned_count, direct_count));
    }
    assert_eq!(observed, expected_counts);
}

#[test]
fn borrowed_child_text_preserves_errors_and_fuzzy_semantics() {
    let wire = "@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n";
    let delta = Delta::from_value(json!({"_t":"a","0":[wire,0,2]})).unwrap();
    let options = TextPatchOptions::default();
    for value in [
        json!([]),
        json!([null]),
        json!([1]),
        json!(["xyz"]),
        json!(["prefix abc"]),
    ] {
        assert_eq!(patch(&value, &delta), patch_owned(value.clone(), &delta));
    }
    assert_eq!(
        patch_fuzzy(&json!(["prefix abc"]), &delta, &options).unwrap(),
        json!(["prefix aBc"])
    );
    let delta = Delta::from_value(json!({"text/~":[wire,0,2],"n":[0,1]})).unwrap();
    for value in [
        json!({"n":0}),
        json!({"text/~":null,"n":0}),
        json!({"text/~":"xyz","n":0}),
        json!({"text/~":"prefix abc","n":0}),
    ] {
        assert_eq!(patch(&value, &delta), patch_owned(value.clone(), &delta));
    }
    assert_eq!(
        patch_fuzzy(&json!({"text/~":"prefix abc","n":0}), &delta, &options).unwrap(),
        json!({"text/~":"prefix aBc","n":1})
    );
}
