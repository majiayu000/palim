use palim::{Patch, apply_json_patch, invert_json_patch};
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Tracker;

thread_local! {
    static LARGE: Cell<Option<usize>> = const { Cell::new(None) };
}

#[global_allocator]
static ALLOCATOR: Tracker = Tracker;

fn count_large(size: usize) {
    if size >= 64 * 1024 {
        let _ = LARGE.try_with(|count| {
            if let Some(n) = count.get() {
                count.set(Some(n + 1));
            }
        });
    }
}

unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_large(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count_large(size);
        unsafe { System.realloc(pointer, layout, size) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[test]
fn inverse_append_reuses_pointer_output_allocation() {
    let key = "/~".repeat(32 * 1024);
    let path = format!("/{}", "~1~0".repeat(32 * 1024));
    let before = json!({(&key): [0,1,2], "source":42});
    let dest = format!("{path}/-");
    let cases = [
        json!({"op":"add","path":&dest,"value":42}),
        json!({"op":"copy","from":"/source","path":&dest}),
        json!({"op":"move","from":"/source","path":&dest}),
    ];
    let counts = cases.map(|op| {
        let moved = op["op"] == "move";
        let patch: Patch = serde_json::from_value(json!([op])).unwrap();
        LARGE.with(|count| count.set(Some(0)));
        let inverse = invert_json_patch(&before, &patch).unwrap();
        let count = LARGE.with(|count| count.replace(None)).unwrap();
        let mut expected = vec![json!({"op":"remove","path":format!("{path}/3")})];
        if moved {
            expected.push(json!({"op":"add","path":"/source","value":42}));
        }
        assert_eq!(serde_json::to_value(&inverse).unwrap(), json!(expected));
        let after = apply_json_patch(&before, &patch).unwrap();
        assert_eq!(apply_json_patch(&after, &inverse).unwrap(), before);
        count
    });
    eprintln!("append large allocations: {counts:?}");
    assert_eq!(counts, [6, 6, 6]);
}
