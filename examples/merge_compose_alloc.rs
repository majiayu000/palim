use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
struct A;
static ON: AtomicBool = AtomicBool::new(false);
static N: AtomicUsize = AtomicUsize::new(0);
static B: AtomicUsize = AtomicUsize::new(0);
fn record(size: usize) {
    if ON.load(Relaxed) {
        N.fetch_add(1, Relaxed);
        B.fetch_add(size, Relaxed);
    }
}
unsafe impl GlobalAlloc for A {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        record(l.size());
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        record(l.size());
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, s: usize) -> *mut u8 {
        record(s);
        unsafe { System.realloc(p, l, s) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static G: A = A;
fn main() {
    let old = serde_json::json!({"x": "a".repeat(4_194_304), "retained": {"k": 5}});
    let new = serde_json::json!({"x": 42, "other": null});
    ON.store(true, Relaxed);
    let result = palim::compose_merge_patches(&old, &new);
    ON.store(false, Relaxed);
    assert_eq!(
        result.unwrap(),
        serde_json::json!({"x":42,"retained":{"k":5},"other":null})
    );
    println!(
        "{} allocations, {} requested bytes",
        N.load(Relaxed),
        B.load(Relaxed)
    );
    assert!(B.load(Relaxed) < 4096, "overwritten payload was copied");
}
