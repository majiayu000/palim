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
fn inverse_borrows_unchanged_destination_lookups() {
    let key = "/~".repeat(32 * 1024);
    let path = format!("/{}", "~1~0".repeat(32 * 1024));
    let before = json!({(&key): {"": "previous"}, "source": 42});
    let dest = format!("{path}/");
    let removal = json!({"op":"move", "from":"/source", "path": &dest});
    let add = json!({"op":"add", "path": &dest, "value": 42});
    let fixture = [add, removal];
    let offsets = fixture.map(|operation| {
        let moved = operation["op"] == "move";
        let forward: Patch = serde_json::from_value(json!([operation])).unwrap();
        LARGE.with(|count| count.set(Some(0)));
        let inverse = invert_json_patch(&before, &forward);
        let large = LARGE.with(|count| count.replace(None)).unwrap();
        let inverse = inverse.unwrap();
        let mut expected = vec![json!({"op":"replace", "path": &dest, "value": "previous"})];
        if moved {
            expected.push(json!({"op":"add", "path":"/source", "value":42}));
        }
        assert_eq!(serde_json::to_value(&inverse).unwrap(), json!(expected));
        let after = apply_json_patch(&before, &forward).unwrap();
        assert_eq!(apply_json_patch(&after, &inverse).unwrap(), before);
        large
    });
    assert_eq!(offsets, [6, 6], "large inverse allocations");
}

#[test]
fn inverse_translates_shifted_array_destination_with_empty_key() {
    let before = json!([42, {"":"first"}, {"":"restore"}]);
    let forward: Patch = serde_json::from_value(json!([
        {"op":"move", "from":"/0", "path":"/1/"}
    ]))
    .unwrap();
    let after = apply_json_patch(&before, &forward).unwrap();
    assert_eq!(after, json!([{"":"first"}, {"":42}]));
    let inverse = invert_json_patch(&before, &forward).unwrap();
    assert_eq!(
        serde_json::to_value(&inverse).unwrap(),
        json!([
            {"op":"replace", "path":"/1/", "value":"restore"},
            {"op":"add", "path":"/0", "value":42}
        ])
    );
    assert_eq!(apply_json_patch(&after, &inverse).unwrap(), before);
}

#[test]
fn inverse_object_lookup_preserves_decoded_keys_and_missing_destinations() {
    for (key, token) in [
        ("", ""),
        ("a/b", "a~1b"),
        ("~1", "~01"),
        ("世界", "世界"),
        ("-", "-"),
    ] {
        for occupied in [false, true] {
            let mut object = serde_json::Map::new();
            if occupied {
                object.insert(key.to_owned(), json!("previous"));
            }
            let before = json!([42, {"other": 5}, object]);
            let destination = format!("/1/{token}");
            let patch: Patch = serde_json::from_value(json!([
                {"op":"move","from":"/0","path":destination}
            ]))
            .unwrap();
            let inverse = invert_json_patch(&before, &patch).unwrap();
            let destination_undo = if occupied {
                json!({"op":"replace","path":destination,"value":"previous"})
            } else {
                json!({"op":"remove","path":destination})
            };
            assert_eq!(
                serde_json::to_value(&inverse).unwrap(),
                json!([destination_undo, {"op":"add","path":"/0","value":42}])
            );
            let after = apply_json_patch(&before, &patch).unwrap();
            assert_eq!(apply_json_patch(&after, &inverse).unwrap(), before);
        }
    }
}
