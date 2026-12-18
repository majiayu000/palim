use palim::merge_patch_in_place;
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
fn updating_existing_merge_patch_keys_does_not_allocate() {
    let keys: Vec<_> = (0..256)
        .map(|i| format!("nested merge patch key {i:03}"))
        .collect();
    let object = |flag| {
        keys.iter()
            .cloned()
            .map(|key| (key, Value::Bool(flag)))
            .collect::<Map<_, _>>()
    };
    let mut document = json!({"retained": ["keep"], "nested": object(false)});
    let patch = json!({"nested": object(true)});
    let expected = json!({"retained": ["keep"], "nested": object(true)});

    COUNTING.store(true, Relaxed);
    let result = merge_patch_in_place(&mut document, &patch);
    COUNTING.store(false, Relaxed);
    let allocations = ALLOCATIONS.load(Relaxed);
    result.unwrap();
    assert_eq!(document, expected);
    assert_eq!(allocations, 0);
}
