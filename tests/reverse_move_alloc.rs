use palim::{Delta, reverse};
use serde_json::json;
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
                c.set(Some(n + usize::from(layout.size() == 514)));
            }
        });
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let _ = BYTES.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + usize::from(size == 514)));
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
fn reverse_moves_payload_without_a_second_string_clone() {
    let value = "x".repeat(514);
    let forward = Delta::from_value(json!({"_t":"a","_0":[value,1,3]})).unwrap();
    let (actual, allocs) = measured(|| reverse(&forward).unwrap());
    assert_eq!(actual.into_value(), json!({"_t":"a","_1":[value,0,3]}));
    eprintln!("payload allocations={allocs}");
    assert_eq!(allocs, 1);
}
