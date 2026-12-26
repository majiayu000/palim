use palim::{Delta, ForwardDelta};
use serde_json::{Map, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct Tracker;
thread_local! {
    static REQUESTS: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}
#[global_allocator]
static GLOBAL: Tracker = Tracker;
fn count(size: usize) {
    let _ = REQUESTS.try_with(|c| {
        if let Some((n, bytes)) = c.get() {
            c.set(Some((n + 1, bytes + size)));
        }
    });
}
unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size);
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}
fn measure<T>(f: impl FnOnce() -> T) -> (T, (usize, usize)) {
    REQUESTS.set(Some((0, 0)));
    let result = f();
    (result, REQUESTS.replace(None).unwrap())
}

#[test]
fn importing_simple_object_leaves_avoids_unused_diagnostic_paths() {
    let mut leaves = Map::new();
    for i in 0..1024 {
        let key = format!("member~/{i:04}");
        let leaf = match i % 3 {
            0 => json!([i]),
            1 => json!([i, true]),
            _ => json!([i, 0, 0]),
        };
        leaves.insert(key, leaf);
    }
    let wire = json!({ "parent~/": leaves });
    let strict_input = wire.clone();
    let forward_input = wire.clone();
    let (strict, strict_alloc) = measure(|| Delta::from_value(strict_input));
    let (forward, forward_alloc) = measure(|| ForwardDelta::from_value(forward_input));
    assert_eq!(strict.unwrap().into_value(), wire);
    assert_eq!(forward.unwrap().as_value(), &wire);
    eprintln!("strict import {strict_alloc:?}; forward import {forward_alloc:?}");
    // The parent object still needs a diagnostic path and discriminator check.
    // No simple leaf needs a path unless its depth is invalid. The
    // arbitrary-precision backend may also allocate numeric markers.
    assert!(
        strict_alloc.0 < 1500,
        "unexpected strict import allocations"
    );
    assert!(
        forward_alloc.0 < 1500,
        "unexpected forward import allocations"
    );
}

#[test]
fn malformed_leaves_and_depth_limits_keep_exact_diagnostic_paths() {
    for leaf in [
        json!([]),
        json!([true, 1, 0]),
        json!([true, 0, 3]),
        json!([true, 0, 0, 0]),
        json!(null),
    ] {
        let invalid = json!({"parent~/":{"child/~":leaf}});
        let strict = Delta::from_value(invalid.clone()).unwrap_err();
        let forward = ForwardDelta::from_value(invalid).unwrap_err();
        assert_eq!(strict, forward);
        assert_eq!(strict.path, "/parent~0~1/child~1~0");
        assert_eq!(
            strict.message,
            if leaf.is_array() {
                "invalid leaf delta"
            } else {
                "delta must be an object or a leaf tuple"
            }
        );
    }
    let mut deep = json!([true]);
    for _ in 0..128 {
        deep = json!({"~": deep});
    }
    let strict = Delta::from_value(deep.clone()).unwrap_err();
    let forward = ForwardDelta::from_value(deep).unwrap_err();
    assert_eq!(strict, forward);
    assert_eq!(strict.path, "/~0".repeat(128));
    assert_eq!(strict.message, "delta nesting exceeds 128");
}
