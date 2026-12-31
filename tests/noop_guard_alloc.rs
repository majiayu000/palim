use palim::{Patch, invert_json_patch, invert_json_patch_guarded};
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Tracker;

thread_local! {
    static LARGE: Cell<Option<usize>> = const { Cell::new(None) };
}

#[global_allocator]
static ALLOCATOR: Tracker = Tracker;

unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() >= 64 * 1024 {
            let _ = LARGE.try_with(|count| {
                if let Some(n) = count.get() {
                    count.set(Some(n + 1));
                }
            });
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[test]
fn empty_inverse_does_not_clone_large_baseline_values() {
    let baseline = json!({"large": "x".repeat(256 * 1024), "small": 1});
    let empty: Patch = serde_json::from_str("[]").unwrap();
    for invert in [invert_json_patch, invert_json_patch_guarded] {
        LARGE.with(|count| count.set(Some(0)));
        let result = invert(&baseline, &empty);
        let large = LARGE.with(|count| count.replace(None)).unwrap();
        assert!(result.unwrap().0.is_empty());
        assert_eq!(large, 0, "large allocations");

        let too_deep = (0..130).fold(json!(0), |value, _| json!([value]));
        assert!(invert(&too_deep, &empty).is_err());
    }
}

#[test]
fn guards_reuse_owned_replacement_payloads() {
    use palim::{JsonPatchOptions, apply_json_patch, diff_json_patch};

    let left = json!({"a/b~": 1});
    let right = json!({"a/b~": "x".repeat(256 * 1024)});
    let options = JsonPatchOptions {
        factorize: false,
        rationalize: false,
        tests: true,
    };
    LARGE.with(|count| count.set(Some(0)));
    let forward = diff_json_patch(&left, &right, &options).unwrap();
    let forward_large = LARGE.with(|count| count.replace(None)).unwrap();
    assert_eq!(apply_json_patch(&left, &forward).unwrap(), right);
    assert_eq!(
        serde_json::to_value(&forward).unwrap(),
        json!([
            {"op":"test", "path":"/a~1b~0", "value":1},
            {"op":"replace", "path":"/a~1b~0", "value":right["a/b~"]}
        ])
    );

    let undo: Patch = serde_json::from_value(json!([
        {"op":"replace", "path":"/a~1b~0", "value":1}
    ]))
    .unwrap();
    LARGE.with(|count| count.set(Some(0)));
    let inverse = invert_json_patch_guarded(&right, &undo).unwrap();
    let inverse_large = LARGE.with(|count| count.replace(None)).unwrap();
    assert_eq!(inverse, forward);
    assert!(apply_json_patch(&json!({"a/b~": 2}), &inverse).is_err());

    // The forward patch and replay each need a payload. Inversion also
    // needs its initial shadow, but inserting tests need not copy the op.
    assert!(
        forward_large <= 2 && inverse_large <= 3,
        "{forward_large}, {inverse_large}"
    );
}
