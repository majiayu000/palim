use palim::{compose_merge_patches, merge_patch};
use serde_json::{Value, json};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Allocator;
thread_local! { static COUNT: Cell<Option<usize>> = const { Cell::new(None) }; }
#[global_allocator]
static ALLOCATOR: Allocator = Allocator;
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = COUNT.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + layout.size()));
            }
        });
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn measure(f: impl FnOnce() -> Value) -> (Value, usize) {
    COUNT.set(Some(0));
    let result = f();
    (result, COUNT.replace(None).unwrap())
}

#[test]
fn composition_with_empty_object_keeps_the_first_map() {
    let mut first = serde_json::Map::new();
    for i in (0..48).rev() {
        first.insert(
            format!("key-{i}"),
            if i == 17 {
                Value::Null
            } else {
                Value::Bool(true)
            },
        );
    }
    let first = Value::Object(first);
    let second = json!({});
    let (control, clone_allocations) = measure(|| first.clone());
    let (combined, allocations) = measure(|| compose_merge_patches(&first, &second).unwrap());
    assert_eq!(
        serde_json::to_vec(&combined).unwrap(),
        serde_json::to_vec(&control).unwrap()
    );
    let source = json!({"other": true, "key-17": 3});
    assert_eq!(
        merge_patch(&source, &combined).unwrap(),
        merge_patch(&merge_patch(&source, &first).unwrap(), &second).unwrap()
    );
    assert!(compose_merge_patches(&json!(false), &second).is_err());
    println!("composition allocated bytes {allocations}; direct clone bytes {clone_allocations}");
    assert!(allocations <= clone_allocations);
}
