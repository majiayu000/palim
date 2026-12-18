use palim::{compose_merge_patches, merge_patch};
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

struct CountingAllocator;
static COUNTING: AtomicBool = AtomicBool::new(false);
static LARGE_ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
const KEY_BYTES: usize = 65_536;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() >= KEY_BYTES && COUNTING.load(Relaxed) {
            LARGE_ALLOCATIONS.fetch_add(1, Relaxed);
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[test]
fn composition_clones_a_replaced_key_only_once() {
    let key = "a/雪~".repeat(KEY_BYTES / 6);
    // Push the key past the threshold without relying on JSON escaping.
    let key = format!("{key}---end");
    assert!(key.len() >= KEY_BYTES);
    let first = json!({(key.clone()): true, "keep": "a", "remove": 1});
    let second = json!({(key.clone()): false, "remove": null, "new": "b"});
    let expected = json!({(key.clone()): false, "keep": "a", "remove": null, "new": "b"});

    COUNTING.store(true, Relaxed);
    let composed = compose_merge_patches(&first, &second);
    COUNTING.store(false, Relaxed);
    let allocations = LARGE_ALLOCATIONS.load(Relaxed);
    let composed = composed.unwrap();
    assert_eq!(composed, expected);
    for baseline in [json!(3), json!({"extra": 42, "remove": 2, (key): null})] {
        let sequential = merge_patch(&merge_patch(&baseline, &first).unwrap(), &second).unwrap();
        assert_eq!(merge_patch(&baseline, &composed).unwrap(), sequential);
    }
    assert_eq!(allocations, 1, "the output needs just one owned key");
}
