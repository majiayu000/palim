use palim::{Delta, patch};
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counter;
thread_local! {
    static BUFFERS: Cell<Option<usize>> = const { Cell::new(None) };
}

#[global_allocator]
static ALLOCATOR: Counter = Counter;

unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.align() == 2 && layout.size() >= 2048 {
            let _ = BUFFERS.try_with(|count| {
                if let Some(n) = count.get() {
                    count.set(Some(n + 1));
                }
            });
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[test]
fn strict_text_hunks_reuse_utf16_scratch() {
    const HUNKS: usize = 128;
    let old = "a".repeat(1024);
    let new = "b".repeat(1024);
    let mut wire = String::new();
    for offset in (1..).step_by(1024).take(HUNKS) {
        use std::fmt::Write;
        write!(
            wire,
            "@@ -{offset},1024 +{offset},1024 @@\n-{old}\n+{new}\n"
        )
        .unwrap();
    }
    let delta = Delta::from_value(json!([wire, 0, 2])).unwrap();
    let source = json!(old.repeat(HUNKS));
    let expected = json!(new.repeat(HUNKS));
    BUFFERS.with(|count| count.set(Some(0)));
    let result = patch(&source, &delta);
    let allocations = BUFFERS.with(|count| count.replace(None).unwrap());

    assert_eq!(result.unwrap(), expected);
    println!("large UTF-16 allocations: {allocations}");
    assert!(
        allocations <= 6,
        "allocated {allocations} large UTF-16 buffers"
    );
}

#[test]
fn strict_text_hunks_keep_unicode_target_offsets_and_check_context() {
    // The first hunk grows the result, so the second uses its target offset.
    let delta = Delta::from_value(json!([
        "@@ -1,2 +1,3 @@\n-%F0%9F%98%80\n+hot\n@@ -4 +4 @@\n-a\n+b\n",
        0,
        2
    ]))
    .unwrap();
    assert_eq!(patch(&json!("😀a"), &delta).unwrap(), json!("hotb"));
    let drift = patch(&json!("😀c"), &delta).unwrap_err();
    assert!(
        drift
            .to_string()
            .contains("text patch context does not match")
    );
}
