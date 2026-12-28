use palim::{Delta, ForwardDelta, patch};
use serde_json::{Map, Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct Tracker;
thread_local! {
    static LARGE: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}
#[global_allocator]
static GLOBAL: Tracker = Tracker;
fn count(size: usize) {
    if size >= 4096 {
        let _ = LARGE.try_with(|c| {
            if let Some((n, bytes)) = c.get() {
                c.set(Some((n + 1, bytes + size)));
            }
        });
    }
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
    LARGE.set(Some((0, 0)));
    let result = f();
    (result, LARGE.replace(None).unwrap())
}

#[test]
fn importing_array_edits_avoids_unused_long_diagnostic_paths() {
    let mut leaves = Map::new();
    leaves.insert("_t".into(), json!("a"));
    for i in 0..1024 {
        // Distinct original / target indices and unique insertion destinations.
        let (key, edit) = match i % 4 {
            0 => (i.to_string(), json!([i])),
            1 => (i.to_string(), json!([i, true])),
            2 => (format!("_{i}"), json!([i, 0, 0])),
            _ => (format!("_{i}"), json!([i, i, 3])),
        };
        leaves.insert(key, edit);
    }
    let key = "member~/".repeat(512);
    let wire = json!({(key): leaves});
    let strict_input = wire.clone();
    let forward_input = wire.clone();
    let (strict, strict_alloc) = measure(|| Delta::from_value(strict_input));
    let (forward, forward_alloc) = measure(|| ForwardDelta::from_value(forward_input));
    assert_eq!(strict.unwrap().into_value(), wire);
    assert_eq!(forward.unwrap().as_value(), &wire);
    eprintln!("strict import {strict_alloc:?}; forward import {forward_alloc:?}");
    // One long parent path is needed for nested validation. Individual
    // simple edits, move destinations and original indices do not need it.
    assert!(strict_alloc.0 < 16, "unused strict diagnostic paths");
    assert!(forward_alloc.0 < 16, "unused forward diagnostic paths");
}

#[test]
fn complex_leaves_and_array_errors_keep_escaped_diagnostics() {
    let array = json!({"_t":"a","_0":["a",2,3],"_1":["b",0,0],"0":["d"],"1":["c","C"]});
    let wire = json!({"a/~":array});
    let source = json!({"a/~":["a","b","c"]});
    let expected = json!({"a/~":["d","C","a"]});
    assert_eq!(
        patch(&source, &Delta::from_value(wire.clone()).unwrap()).unwrap(),
        expected
    );
    assert_eq!(
        ForwardDelta::from_value(wire)
            .unwrap()
            .patch(&source)
            .unwrap(),
        expected
    );

    let complex =
        json!({"a/~":{"_t":"a","0":{"nested":[1,2]},"1":["@@ -1,3 +1,3 @@\n-old\n+NEW\n",0,2]}});
    let source = json!({"a/~":[{"nested":1},"old"]});
    let expected = json!({"a/~":[{"nested":2},"NEW"]});
    assert_eq!(
        patch(&source, &Delta::from_value(complex.clone()).unwrap()).unwrap(),
        expected
    );
    assert_eq!(
        ForwardDelta::from_value(complex)
            .unwrap()
            .patch(&source)
            .unwrap(),
        expected
    );

    for (edit, suffix, reason) in [
        (
            json!({"_t":"a","_01":[true,0,0]}),
            "_01",
            "array index must be canonical decimal",
        ),
        (
            json!({"_t":"a","bad~/":[1]}),
            "bad~0~1",
            "invalid array index",
        ),
        (
            json!({"_t":"a","_0":[true,-1,3]}),
            "_0",
            "move destination must be a nonnegative integer",
        ),
        (
            json!({"_t":"a","_0":[true]}),
            "_0",
            "original indices permit only deletion or move",
        ),
        (
            json!({"_t":"a","0":[true,0,0]}),
            "0",
            "array deletion requires an original index",
        ),
        (json!({"_t":"a","0":[true,1,0]}), "0", "invalid leaf delta"),
        (
            json!({"_t":"a","0":["bad header",0,2]}),
            "0",
            "invalid text patch header",
        ),
        (
            json!({"_t":"a","0":[true],"_1":[true,0,3]}),
            "_1",
            "duplicate insertion destination",
        ),
        (
            json!({"_t":"a","_0":[true,1,3],"_1":[true,1,3]}),
            "_1",
            "duplicate insertion destination",
        ),
        (
            json!({"_t":"a","0":{"nested~/":[]}}),
            "0/nested~0~1",
            "invalid leaf delta",
        ),
    ] {
        let input = json!({"a/~":edit});
        let strict = Delta::from_value(input.clone()).unwrap_err();
        let forward = ForwardDelta::from_value(input).unwrap_err();
        assert_eq!(strict, forward);
        assert_eq!(strict.path, format!("/a~1~0/{suffix}"));
        assert_eq!(strict.message, reason);
    }

    let mut deep: Value = json!({"_t":"a","0":[true]});
    for _ in 0..127 {
        deep = json!({"~":deep});
    }
    let strict = Delta::from_value(deep.clone()).unwrap_err();
    let forward = ForwardDelta::from_value(deep).unwrap_err();
    assert_eq!(strict, forward);
    assert_eq!(strict.path, format!("{}/0", "/~0".repeat(127)));
    assert_eq!(strict.message, "delta nesting exceeds 128");
}
