use palim::{Delta, patch, reverse};
use serde_json::{Map, Value, json};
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
                c.set(Some(n + usize::from(layout.size() == 1)));
            }
        });
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let _ = BYTES.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + usize::from(size == 1)));
            }
        });
        unsafe { System.realloc(p, layout, size) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) }
    }
}
fn measured(f: impl FnOnce() -> Delta) -> (Delta, usize) {
    BYTES.set(Some(0));
    let v = f();
    (v, BYTES.replace(None).unwrap())
}

#[test]
fn reverse_object_deltas_borrow_array_marker() {
    let mut objects = Map::new();
    let mut source = Map::new();
    let mut target = Map::new();
    for i in 0..1024 {
        let key = format!("entry-{i}");
        objects.insert(key.clone(), json!({"changed":[true, false]}));
        source.insert(key.clone(), json!({"changed":true}));
        target.insert(key, json!({"changed":false}));
    }
    let forward = Delta::from_value(Value::Object(objects)).unwrap();
    let (inverse, count) = measured(|| reverse(&forward).unwrap());
    assert_eq!(
        patch(&Value::Object(target), &inverse).unwrap(),
        Value::Object(source)
    );
    assert_eq!(reverse(&inverse).unwrap().as_value(), forward.as_value());
    eprintln!("one-byte allocations={count}");
    assert_eq!(count, 0);
}

#[test]
fn array_marker_and_literal_t_member_remain_distinct() {
    let objects = Delta::from_value(json!({"_t":[false,true], "keep":[true,false]})).unwrap();
    assert_eq!(
        patch(&json!({"_t":false,"keep":true}), &objects).unwrap(),
        json!({"_t":true,"keep":false})
    );
    let arrays = Delta::from_value(json!({"_t":"a","0":[true,false]})).unwrap();
    assert_eq!(patch(&json!([true]), &arrays).unwrap(), json!([false]));
    assert_eq!(
        reverse(&arrays).unwrap().as_value(),
        &json!({"_t":"a","0":[false,true]})
    );
    for v in [json!("A"), json!(null), json!(1), json!(true)] {
        assert!(Delta::from_value(json!({"_t":v})).is_err());
    }
}
