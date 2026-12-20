use palim::{DiffOptions, DiffPatcher, patch, unpatch};
use serde_json::json;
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

#[test]
fn text_wire_escapes_without_temporary_encoded_lines() {
    let left = json!("aa%é😀bb");
    let right = json!("aa<中🚀bb");
    let dp = DiffPatcher::new(DiffOptions {
        text_diff_min_length: Some(1),
        ..Default::default()
    });
    COUNT.set(Some(0));
    let delta = dp.diff(&left, &right).unwrap().unwrap();
    let bytes = COUNT.replace(None).unwrap();
    let wire = delta.as_value()[0].as_str().unwrap();
    println!("wire={wire:?} allocated={bytes}");
    assert_eq!(patch(&left, &delta).unwrap(), right);
    assert_eq!(unpatch(&right, &delta).unwrap(), left);
    assert_eq!(
        wire,
        "@@ -1,8 +1,8 @@\n aa\n-%25%C3%A9%F0%9F%98%80\n+%3C%E4%B8%AD%F0%9F%9A%80\n bb\n"
    );
    // Downstream serde_json/preserve_order adds IndexMap storage to the
    // surrounding diff; establish the map representation outside the count.
    let mut map = serde_json::Map::new();
    map.insert("z".into(), json!(0));
    map.insert("a".into(), json!(0));
    let limit = if map.keys().next().unwrap() == "z" {
        1450
    } else {
        1330
    };
    assert!(
        bytes < limit,
        "text diff allocated {bytes} bytes, limit {limit}"
    );
}
