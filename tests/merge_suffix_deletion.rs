use palim::{merge_patch, merge_patch_in_place};
use serde_json::{Map, Value, json};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Measure;
thread_local! { static CALLS: Cell<Option<usize>> = const { Cell::new(None) }; }
#[global_allocator]
static GLOBAL: Measure = Measure;
// SAFETY: All requests are forwarded unchanged to System.
unsafe impl GlobalAlloc for Measure {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = CALLS.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + 1));
            }
        });
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let _ = CALLS.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + 1));
            }
        });
        unsafe { System.realloc(ptr, layout, size) }
    }
}
#[test]
fn deleting_object_suffix_does_not_allocate_discarded_keys() {
    let source = Value::Object(
        (0..4096)
            .map(|i| (format!("key_{i:04}"), json!(i)))
            .collect::<Map<_, _>>(),
    );
    let patch = Value::Object(
        (512..4096)
            .map(|i| (format!("key_{i:04}"), Value::Null))
            .collect(),
    );
    let mut expected = source.clone();
    merge_patch_in_place(&mut expected, &patch).unwrap();
    CALLS.with(|c| c.set(Some(0)));
    let output = merge_patch(&source, &patch).unwrap();
    let calls = CALLS.with(|c| c.replace(None).unwrap());
    assert_eq!(
        serde_json::to_vec(&output).unwrap(),
        serde_json::to_vec(&expected).unwrap()
    );
    assert_eq!(output.as_object().unwrap().len(), 512);
    eprintln!("suffix merge patch allocator calls={calls}");
    assert!(calls < 1500, "{calls}");
}
#[test]
fn deletion_and_replacement_controls_preserve_serialized_order() {
    let source = json!({"b":1,"d":2,"a":3,"c":4});
    for patch in [
        json!({"a":null,"new":null}),
        json!({"b":null,"c":null}),
        json!({"b":null,"a":7}),
        json!({"c":null,"missing":null}),
        json!({"b":null,"d":null,"a":null,"c":null}),
        json!({"missing":null}),
        json!({}),
    ] {
        let mut expected = source.clone();
        merge_patch_in_place(&mut expected, &patch).unwrap();
        let output = merge_patch(&source, &patch).unwrap();
        assert_eq!(
            serde_json::to_vec(&expected).unwrap(),
            serde_json::to_vec(&output).unwrap()
        );
    }
}
