use palim::{Delta, reverse};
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
                c.set(Some(n + 1));
            }
        });
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let _ = BYTES.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + 1));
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
fn reverse_array_indices_do_not_allocate_decimal_roundtrips() {
    let mut changes = Map::new();
    changes.insert("_t".into(), json!("a"));
    for i in 0..512 {
        changes.insert(i.to_string(), json!([true, false]));
    }
    let forward = Delta::from_value(Value::Object(changes)).unwrap();
    let (inverse, count) = measured(|| reverse(&forward).unwrap());
    assert_eq!(reverse(&inverse).unwrap().as_value(), forward.as_value());
    eprintln!("reverse allocation requests={count}");
    assert!(count <= 1900, "decimal index roundtrips: {count}");
}
#[test]
fn canonical_index_errors_keep_their_diagnostics() {
    for (token, expected) in [
        ("01", "array index must be canonical decimal"),
        ("+1", "array index must be canonical decimal"),
        ("-1", "invalid array index"),
        ("", "invalid array index"),
        ("1x", "invalid array index"),
        ("１２", "invalid array index"),
        (" 1", "invalid array index"),
        ("184467440737095516160", "invalid array index"),
    ] {
        let error = Delta::from_value(json!({"_t":"a",(token):[1,2]})).unwrap_err();
        assert_eq!(error.path, format!("/{token}"));
        assert_eq!(error.message, expected);
    }
    for token in ["0".to_owned(), "9".to_owned(), usize::MAX.to_string()] {
        assert!(Delta::from_value(json!({"_t":"a",(token):[1,2]})).is_ok());
    }
}
