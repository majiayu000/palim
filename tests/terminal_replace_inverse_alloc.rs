use palim::{Patch, apply_json_patch, invert_json_patch, invert_json_patch_guarded};
use serde_json::{Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct Tracker;
thread_local! { static LARGE: Cell<Option<(usize,usize)>> = const { Cell::new(None) }; }
#[global_allocator]
static ALLOC: Tracker = Tracker;
const BIG: usize = 128 * 1024;
fn record(size: usize) {
    if size >= BIG {
        let _ = LARGE.try_with(|c| {
            if let Some((n, bytes)) = c.get() {
                c.set(Some((n + 1, bytes + size)))
            }
        });
    }
}
unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        record(l.size());
        unsafe { System.alloc(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        record(n);
        unsafe { System.realloc(p, l, n) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}
fn measured<T>(f: impl FnOnce() -> T) -> (T, (usize, usize)) {
    LARGE.set(Some((0, 0)));
    let result = f();
    let counts = LARGE.replace(None).unwrap();
    (result, counts)
}

#[test]
fn terminal_replace_inverse_owns_only_necessary_payloads() {
    let cases = [
        (json!("old"), json!("new"), 0, 0),
        (json!({"nested":["a".repeat(BIG)]}), json!(false), 1, 0),
        (json!(false), json!(["b".repeat(BIG)]), 0, 1),
        (
            json!(["a".repeat(BIG)]),
            json!({"nested":["b".repeat(BIG)]}),
            1,
            1,
        ),
    ];
    let mut receipts = Vec::new();
    for (old, new, old_count, new_count) in cases {
        let left = json!({"huge":"u".repeat(BIG*2),"rows":[{"a/~":old}],"rev":1});
        let path = "/rows/0/a~1~0";
        for leading in [false, true] {
            let mut ops = Vec::new();
            if leading {
                ops.push(json!({"op":"test","path":"/rev","value":1.0}));
                ops.push(json!({"op":"test","path":path,"value":old}));
            }
            ops.push(json!({"op":"replace","path":path,"value":new}));
            let patch: Patch = serde_json::from_value(json!(ops)).unwrap();
            let right = apply_json_patch(&left, &patch).unwrap();
            for guarded in [false, true] {
                let invert = if guarded {
                    invert_json_patch_guarded
                } else {
                    invert_json_patch
                };
                let (inverse, receipt) = measured(|| invert(&left, &patch));
                let inverse = inverse.unwrap();
                let mut expected = Vec::new();
                if guarded {
                    expected.push(json!({"op":"test","path":path,"value":new}));
                }
                expected.push(json!({"op":"replace","path":path,"value":old}));
                assert_eq!(serde_json::to_value(&inverse).unwrap(), json!(expected));
                assert_eq!(apply_json_patch(&right, &inverse).unwrap(), left);
                receipts.push((receipt, old_count + if guarded { new_count } else { 0 }));
            }
        }
    }
    let left = json!({"payload":"a".repeat(BIG)});
    let right = json!(["b".repeat(BIG)]);
    let patch: Patch =
        serde_json::from_value(json!([{"op":"replace","path":"","value":right}])).unwrap();
    for (guarded, invert) in [
        (
            false,
            invert_json_patch as fn(&Value, &Patch) -> Result<Patch, palim::Error>,
        ),
        (
            true,
            invert_json_patch_guarded as fn(&Value, &Patch) -> Result<Patch, palim::Error>,
        ),
    ] {
        let (inverse, receipt) = measured(|| invert(&left, &patch));
        let inverse = inverse.unwrap();
        assert_eq!(apply_json_patch(&right, &inverse).unwrap(), left);
        receipts.push((receipt, 1 + usize::from(guarded)));
    }
    eprintln!("(large calls, bytes), necessary payload allocations: {receipts:?}");
    for ((calls, bytes), necessary) in receipts {
        assert_eq!((calls, bytes), (necessary, necessary * BIG));
    }
}

#[test]
fn final_replace_errors_and_fallback_sequences_remain_exact() {
    let left = json!({"rows":[{"":1,"a/b":2},{"~1":3}],"01":4,"-":5});
    let deep = (0..128).fold(json!(0), |v, _| json!([v]));
    let too_deep = json!([deep]);
    for (path, new) in [
        ("/rows/00/", json!(3)),
        ("/rows/-", json!(3)),
        ("/rows/3", json!(3)),
        ("/rows/0/missing", json!(3)),
        ("/rows/0/a~1b/x", json!(3)),
        ("/rows/0/", deep.clone()),
        ("/does-not-exist", too_deep.clone()),
        ("", too_deep.clone()),
    ] {
        let forward: Patch = serde_json::from_value(json!([
            {"op":"test","path":"/01","value":4},{"op":"replace","path":path,"value":new}
        ]))
        .unwrap();
        let expected = apply_json_patch(&left, &forward).unwrap_err();
        for invert in [invert_json_patch, invert_json_patch_guarded] {
            assert_eq!(invert(&left, &forward).unwrap_err(), expected, "{path}");
        }
    }
    let forward: Patch = serde_json::from_value(json!([
        {"op":"test","path":"/01","value":99},{"op":"replace","path":"/missing","value":too_deep}
    ]))
    .unwrap();
    let expected = apply_json_patch(&left, &forward).unwrap_err();
    assert_eq!(invert_json_patch(&left, &forward).unwrap_err(), expected);
    assert_eq!(
        invert_json_patch_guarded(&left, &forward).unwrap_err(),
        expected
    );

    // A test following a write, repeated writes, overlap and shifted
    // arrays all still need their original sequential replay semantics.
    for raw in [
        json!([{"op":"replace","path":"/01","value":9},{"op":"test","path":"/01","value":9}]),
        json!([{"op":"replace","path":"/01","value":9},{"op":"replace","path":"/01","value":10}]),
        json!([{"op":"replace","path":"/rows/0","value":{"":7}},{"op":"replace","path":"/rows/0/","value":8}]),
        json!([{"op":"remove","path":"/rows/0"},{"op":"replace","path":"/rows/0/~01","value":7}]),
    ] {
        let patch: Patch = serde_json::from_value(raw).unwrap();
        let right = apply_json_patch(&left, &patch).unwrap();
        for invert in [invert_json_patch, invert_json_patch_guarded] {
            assert_eq!(
                apply_json_patch(&right, &invert(&left, &patch).unwrap()).unwrap(),
                left
            );
        }
    }
}
