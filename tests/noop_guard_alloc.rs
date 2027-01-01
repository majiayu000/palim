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

#[test]
fn descendant_guard_lookups_borrow_the_prefix() {
    use palim::{JsonPatchOptions, apply_json_patch, diff_json_patch};

    const N: usize = 32;
    let measure = |keys: &[&str]| {
        let mut left = json!({});
        let mut right = json!({});
        for key in keys {
            left[*key] = json!([]);
            right[*key] = json!((0..N).collect::<Vec<_>>());
        }
        let options = JsonPatchOptions {
            factorize: false,
            rationalize: false,
            tests: true,
        };
        LARGE.with(|count| count.set(Some(0)));
        let patch = diff_json_patch(&left, &right, &options).unwrap();
        let large = LARGE.with(|count| count.replace(None)).unwrap();
        assert_eq!(patch.0.len(), keys.len() * (N + 1));
        assert_eq!(apply_json_patch(&left, &patch).unwrap(), right);
        for key in keys {
            let mut drift = left.clone();
            drift[*key] = json!([1]);
            assert!(apply_json_patch(&drift, &patch).is_err());
        }
        large
    };

    let a = format!("a/~{}", "x".repeat(64 * 1024));
    let b = format!("{a}-");
    let separate = measure(&[&a]) + measure(&[&b]);
    let together = measure(&[&a, &b]);
    // Only the second array needs multi-guard searches, one for the
    // operation and one for its parent. Allow slack for fixed overhead.
    assert!(together <= separate + 3 * N, "{together} vs {separate}");
}

#[test]
fn guarded_leaf_edits_skip_unrelated_document_copies() {
    use palim::{JsonPatchOptions, apply_json_patch, diff_json_patch};

    let left = json!({
        "attachment": "x".repeat(512 * 1024),
        "settings": {"a/b~": false, "": 1, "owner": null},
    });
    let mut right = left.clone();
    right["settings"] = json!({"a/b~": true, "": 2, "owner": "sam"});
    let options = JsonPatchOptions {
        factorize: false,
        rationalize: false,
        tests: true,
    };
    LARGE.set(Some(0));
    let forward = diff_json_patch(&left, &right, &options).unwrap();
    let large = LARGE.replace(None).unwrap();
    assert_eq!(forward.0.len(), 6);
    assert_eq!(apply_json_patch(&left, &forward).unwrap(), right);
    let undo = invert_json_patch(&left, &forward).unwrap();
    assert_eq!(apply_json_patch(&right, &undo).unwrap(), left);
    for key in ["a/b~", "", "owner"] {
        let mut drift = left.clone();
        drift["settings"][key] = json!("unexpected");
        assert!(apply_json_patch(&drift, &forward).is_err());
    }
    assert_eq!(large, 0, "unrelated attachment copies");
}
