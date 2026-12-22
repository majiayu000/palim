use palim::{JsonPatchOptions, apply_json_patch, diff_json_patch};
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counter;

thread_local! {
    static LARGE_ALLOCS: Cell<Option<usize>> = const { Cell::new(None) };
}

#[global_allocator]
static ALLOCATOR: Counter = Counter;

unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() >= 64 * 1024 {
            let _ = LARGE_ALLOCS.try_with(|counter| {
                if let Some(n) = counter.get() {
                    counter.set(Some(n + 1));
                }
            });
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

const OPTIONS: JsonPatchOptions = JsonPatchOptions {
    factorize: false,
    rationalize: false,
    tests: false,
};

#[test]
fn disjoint_array_export_only_allocates_a_large_operation_buffer() {
    const N: usize = 4096;
    let source = json!((0..N).collect::<Vec<_>>());
    let mut observed = Vec::new();
    for target in [json!([]), json!([N])] {
        LARGE_ALLOCS.with(|count| count.set(Some(0)));
        let patch = diff_json_patch(&source, &target, &OPTIONS);
        observed.push(LARGE_ALLOCS.with(|count| count.replace(None).unwrap()));
        let patch = patch.unwrap();

        let mut expected = Vec::new();
        let retains_first_position = !target.as_array().unwrap().is_empty();
        if retains_first_position {
            expected.push(json!({"op":"replace","path":"/0","value": N}));
        }
        for i in (usize::from(retains_first_position)..N).rev() {
            expected.push(json!({"op":"remove","path":format!("/{i}")}));
        }
        assert_eq!(
            serde_json::to_vec(&patch).unwrap(),
            serde_json::to_vec(&serde_json::from_value::<palim::Patch>(json!(expected)).unwrap())
                .unwrap()
        );
        assert_eq!(apply_json_patch(&source, &patch).unwrap(), target);
    }

    println!("large allocation calls (empty, one item): {observed:?}");
    assert_eq!(observed, [1, 1]);
}

#[test]
fn a_shared_value_later_in_the_smaller_array_keeps_the_native_script() {
    let source = json!([1, 2, 3, 4, 5]);
    let target = json!([7, 3]);
    let patch = diff_json_patch(&source, &target, &OPTIONS).unwrap();
    assert_eq!(
        serde_json::to_value(&patch).unwrap(),
        json!([
            {"op":"remove","path":"/4"},
            {"op":"remove","path":"/3"},
            {"op":"remove","path":"/1"},
            {"op":"remove","path":"/0"},
            {"op":"add","path":"/0","value":7}
        ])
    );
    assert_eq!(apply_json_patch(&source, &patch).unwrap(), target);
}
