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
