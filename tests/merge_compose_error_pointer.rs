use palim::compose_merge_patches;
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
fn composition_constructs_the_escaped_error_pointer_once() {
    let key = "a".repeat(KEY_BYTES);
    let first = json!({(key.clone()): {"a/b": {"~雪": {"": 0}}}});
    let second = json!({(key.clone()): {"a/b": {"~雪": {"": {}}}}});

    COUNTING.store(true, Relaxed);
    let error = compose_merge_patches(&first, &second).unwrap_err();
    COUNTING.store(false, Relaxed);
    let allocations = LARGE_ALLOCATIONS.load(Relaxed);
    assert_eq!(error.path, format!("/{key}/a~1b/~0雪/"));
    assert_eq!(
        allocations, 2,
        "one cloned top-level key and one error pointer"
    );
}
