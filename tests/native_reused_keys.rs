use palim::{Delta, patch_owned};
use serde_json::{Map, Value, json};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

struct CountingAllocator;
static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.load(Relaxed) {
            ALLOCATIONS.fetch_add(1, Relaxed);
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[test]
fn owned_native_patch_reuses_keys_for_existing_entries() {
    let keys: Vec<_> = (0..256)
        .map(|i| format!("long native delta object key {i:03}"))
        .collect();
    let object = |value: Value| {
        keys.iter()
            .cloned()
            .map(|key| (key, value.clone()))
            .collect::<Map<_, _>>()
    };
    let mut original = object(json!(false));
    original.insert("delete".into(), json!(3));
    let mut edits = object(json!([false, true]));
    edits.insert("delete".into(), json!([3, 0, 0]));
    edits.insert("insert".into(), json!([4]));
    let delta = Delta::from_value(Value::Object(edits)).unwrap();
    let mut expected = object(json!(true));
    expected.insert("insert".into(), json!(4));
    let key_pointer = original.keys().find(|k| **k == keys[17]).unwrap().as_ptr();

    COUNTING.store(true, Relaxed);
    let result = patch_owned(Value::Object(original), &delta);
    COUNTING.store(false, Relaxed);
    let allocations = ALLOCATIONS.load(Relaxed);
    let result = result.unwrap();
    assert_eq!(result, Value::Object(expected));
    eprintln!("owned native application allocations: {allocations}");
    let bad = Delta::from_value(json!({"a/b~":[false, true]})).unwrap();
    let error = patch_owned(json!({"a/b~": null}), &bad).unwrap_err();
    assert_eq!(error.path, "/a~1b~0");
    assert_eq!(error.message, "replacement old value does not match");
    assert!(
        allocations < 760,
        "existing keys allocated again: {allocations}"
    );
    assert_eq!(
        result
            .as_object()
            .unwrap()
            .keys()
            .find(|k| **k == keys[17])
            .unwrap()
            .as_ptr(),
        key_pointer,
        "owned entry should retain its key allocation"
    );
}
