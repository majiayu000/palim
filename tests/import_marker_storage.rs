#![cfg(feature = "exact-numbers")]
use palim::{Delta, ForwardDelta};
use serde_json::{Map, Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};
thread_local! {static COUNT:Cell<Option<usize>>=const{Cell::new(None)};}
struct Probe;
#[global_allocator]
static GLOBAL: Probe = Probe;
fn count(size: usize) {
    if size == 1 {
        let _ = COUNT.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + 1));
            }
        });
    }
}
unsafe impl GlobalAlloc for Probe {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count(l.size());
        unsafe { System.alloc(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, s: usize) -> *mut u8 {
        count(s);
        unsafe { System.realloc(p, l, s) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}
fn measured<T>(f: impl FnOnce() -> T) -> (T, usize) {
    COUNT.set(Some(0));
    let result = f();
    (result, COUNT.replace(None).unwrap())
}
#[test]
fn importing_removals_does_not_reallocate_numeric_markers() {
    let mut edits = Map::new();
    edits.insert("_t".into(), json!("a"));
    for i in 0..4096 {
        edits.insert(format!("_{i}"), json!([true, 0, 0]));
    }
    let wire = Value::Object(edits);
    let a = wire.clone();
    let b = wire.clone();
    let (strict, count) = measured(|| Delta::from_value(a));
    let (forward, other) = measured(|| ForwardDelta::from_value(b));
    assert_eq!(strict.unwrap().into_value(), wire);
    assert_eq!(forward.unwrap().as_value(), &wire);
    eprintln!("strict one-byte allocations={count}, forward={other}");
    assert!(count <= 4 && other <= 4);
}
#[test]
fn marker_comparisons_keep_existing_numeric_equality() {
    for token in ["0", "0.0", "-0", "0e0", "1", "true", "null", "\"0\""] {
        let value: Value = serde_json::from_str(token).unwrap();
        let expect = value == json!(0);
        for wire in [
            json!([true, value, 0]),
            json!([true, 0, value]),
            json!({"_t":"a","_0":[true,value,0]}),
            json!({"_t":"a","_0":[true,0,value]}),
        ] {
            assert_eq!(
                Delta::from_value(wire.clone()).is_ok(),
                expect,
                "{token}: {wire}"
            );
            assert_eq!(
                ForwardDelta::from_value(wire.clone()).is_ok(),
                expect,
                "{token}: {wire}"
            );
        }
    }
}

#[test]
fn text_and_move_markers_keep_existing_numeric_equality() {
    for token in [
        "2", "2.0", "2e0", "3", "3.0", "3e0", "true", "null", "\"2\"",
    ] {
        let v: Value = serde_json::from_str(token).unwrap();
        let text = json!(["@@ -1,3 +1,3 @@\n-old\n+NEW\n", 0, v]);
        let move_ = json!({"_t":"a","_0":[true,1,v]});
        for (wire, expected) in [(text, v == json!(2)), (move_, v == json!(3))] {
            assert_eq!(
                Delta::from_value(wire.clone()).is_ok(),
                expected,
                "{token}: {wire}"
            );
            assert_eq!(
                ForwardDelta::from_value(wire.clone()).is_ok(),
                expected,
                "{token}: {wire}"
            );
        }
    }
}

#[test]
fn applying_and_reversing_array_removals_borrow_numeric_markers() {
    use palim::{patch, patch_owned, reverse};

    let mut edits = Map::new();
    edits.insert("_t".into(), json!("a"));
    // Keep inverse keys at least two bytes long. Boolean payloads need
    // no numeric storage, so one-byte allocations expose temporary markers.
    for i in 10..4106 {
        edits.insert(format!("_{i}"), json!([true, 0, 0]));
    }
    let delta = Delta::from_value(Value::Object(edits)).unwrap();
    let forward = delta.to_forward_only();
    let source = Value::Array(vec![Value::Bool(true); 4106]);
    let owned = source.clone();
    let expected = Value::Array(vec![Value::Bool(true); 10]);
    let (a, borrowed) = measured(|| patch(&source, &delta).unwrap());
    let (b, consumed) = measured(|| patch_owned(owned, &delta).unwrap());
    let (c, stripped) = measured(|| forward.patch(&source).unwrap());
    let (inverse, reversed) = measured(|| reverse(&delta).unwrap());
    assert_eq!(a, expected);
    assert_eq!(b, expected);
    assert_eq!(c, expected);
    assert_eq!(patch(&expected, &inverse).unwrap(), source);
    let counts = [borrowed, consumed, stripped, reversed];
    eprintln!("one-byte allocations [patch, patch_owned, forward, reverse]={counts:?}");
    // The inverse owns its one-byte "a" array discriminator.
    assert_eq!(counts, [0, 0, 0, 1]);
}

#[test]
fn array_moves_still_validate_old_values_and_allow_omitted_payloads() {
    use palim::{patch, patch_owned, reverse};

    let left = json!(["x", "y", "z"]);
    let right = json!(["z", "x", "y"]);
    for payload in ["z", ""] {
        let delta = Delta::from_value(json!({"_t":"a","_2":[payload,0,3]})).unwrap();
        assert_eq!(patch(&left, &delta).unwrap(), right);
        assert_eq!(patch_owned(left.clone(), &delta).unwrap(), right);
        assert_eq!(patch(&right, &reverse(&delta).unwrap()).unwrap(), left);
    }
    for edit in [json!(["x", 0, 3]), json!(["", 0, 0])] {
        let delta = Delta::from_value(json!({"_t":"a","_2":edit})).unwrap();
        let err = patch(&left, &delta).unwrap_err();
        assert_eq!(err.path, "/2");
        assert_eq!(err.message, "array operation old value does not match");
        assert_eq!(patch_owned(left.clone(), &delta).unwrap_err(), err);
    }
}
