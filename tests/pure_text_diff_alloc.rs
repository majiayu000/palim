use palim::{DiffOptions, DiffPatcher, patch, unpatch};
use serde_json::json;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct Counter;
thread_local! { static COST: Cell<Option<(usize, usize)>> = const { Cell::new(None) }; }
#[global_allocator]
static ALLOCATOR: Counter = Counter;

fn record(bytes: usize) {
    let _ = COST.try_with(|c| {
        if let Some((calls, total)) = c.get() {
            c.set(Some((calls + 1, total + bytes)));
        }
    });
}
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record(size);
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[test]
fn large_contiguous_text_insertion_and_deletion_skip_matching_workspace() {
    let payload = "line of inserted text abcdefghijklmnopqrstuvwxyz\n".repeat(4096);
    let short = json!("🧪head|tail🚀rest");
    let long = json!(format!("🧪head|{payload}tail🚀rest"));
    let dp = DiffPatcher::new(DiffOptions {
        text_diff_min_length: Some(1),
        ..Default::default()
    });
    let encoded = payload.replace('\n', "%0A");
    let changed_units = payload.encode_utf16().count();
    let mut results = Vec::new();
    for (left, right, old_len, new_len, op) in [
        (&short, &long, 8, 8 + changed_units, '+'),
        (&long, &short, 8 + changed_units, 8, '-'),
    ] {
        COST.set(Some((0, 0)));
        let delta = dp.diff(left, right).unwrap().unwrap();
        let cost = COST.replace(None).unwrap();
        let wire = delta.as_value()[0].as_str().unwrap();
        assert_eq!(
            wire,
            format!("@@ -4,{old_len} +4,{new_len} @@\n ead%7C\n{op}{encoded}\n tail\n")
        );
        assert_eq!(patch(left, &delta).unwrap(), *right);
        assert_eq!(unpatch(right, &delta).unwrap(), *left);
        println!(
            "{op}: requests={}, bytes={}, wire={}",
            cost.0,
            cost.1,
            wire.len()
        );
        results.push((cost.1, wire.len()));
    }
    for (bytes, wire_len) in results {
        assert!(
            bytes < wire_len * 7,
            "requested bytes {bytes} for wire {wire_len}"
        );
    }
}
