use palim::{Delta, TextPatchOptions, patch, patch_fuzzy, patch_owned};
use serde_json::{Value, json};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Tracker;
thread_local! {
    static LARGE: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}
#[global_allocator]
static ALLOCATOR: Tracker = Tracker;
const SIZE: usize = 131_071;

fn count(size: usize) {
    if size >= SIZE {
        let _ = LARGE.try_with(|c| {
            if let Some((n, bytes)) = c.get() {
                c.set(Some((n + 1, bytes + size)));
            }
        });
    }
}

unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size);
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn track<T>(operation: impl FnOnce() -> T) -> (T, (usize, usize)) {
    LARGE.with(|c| c.set(Some((0, 0))));
    let result = operation();
    (result, LARGE.with(|c| c.replace(None)).unwrap())
}

#[test]
fn borrowed_array_does_not_copy_discarded_payloads() {
    let source = json!([
        "a".repeat(SIZE),
        "keep".repeat(SIZE / 4 + 1),
        "b".repeat(SIZE),
        "c".repeat(SIZE),
        9
    ]);
    let delta = Delta::from_value(
        json!({"_t":"a", "_0":[source[0],0,0], "_2":[source[2],0,0], "1":[source[3],7]}),
    )
    .unwrap();
    let expected = json!([source[1], 7, 9]);
    let forward = delta.to_forward_only();
    let options = TextPatchOptions::default();
    let modes = [
        track(|| patch(&source, &delta)),
        track(|| patch_fuzzy(&source, &delta, &options)),
        track(|| forward.patch(&source)),
    ];
    let counts = modes.each_ref().map(|(_, count)| *count);
    for (result, (requests, bytes)) in modes {
        assert_eq!(result.unwrap(), expected);
        eprintln!("large allocations {requests}, bytes {bytes}");
    }
    assert_eq!(source[0].as_str().unwrap().len(), SIZE);
    assert_eq!(patch_owned(source.clone(), &delta).unwrap(), expected);
    assert_eq!(counts, [(1, source[1].as_str().unwrap().len()); 3]);
}

#[test]
fn borrowed_array_validation_and_target_mapping_match_owned() {
    let mut count = 0;
    for len in 0..=7 {
        let source = Value::Array(
            (0..len)
                .map(|i| json!({"n":i, "a/~": [true, null, "雪"]}))
                .collect(),
        );
        for mask in 0..(1 << len) {
            let mut edits = serde_json::Map::new();
            edits.insert("_t".into(), json!("a"));
            let mut expected = vec![];
            for i in 0..len {
                if mask & (1 << i) != 0 {
                    edits.insert(format!("_{i}"), json!([source[i], 0, 0]));
                } else {
                    let j = expected.len();
                    if i % 2 == 0 {
                        edits.insert(j.to_string(), json!({"n":[i,999]}));
                        let mut row = source[i].clone();
                        row["n"] = json!(999);
                        expected.push(row);
                    } else {
                        expected.push(source[i].clone());
                    }
                }
            }
            let delta = Delta::from_value(Value::Object(edits)).unwrap();
            let actual = patch(&source, &delta).unwrap();
            assert_eq!(actual, Value::Array(expected));
            assert_eq!(
                actual.to_string(),
                patch_owned(source.clone(), &delta).unwrap().to_string()
            );
            assert_eq!(actual, delta.to_forward_only().patch(&source).unwrap());
            count += 1;
        }
    }
    assert_eq!(count, 255);
    let source = json!(["a".repeat(SIZE), 1, 2]);
    for (raw, path, message) in [
        (
            json!({"_t":"a","_0":["wrong",0,0],"99":[2,7]}),
            "/0",
            "array operation old value does not match",
        ),
        (
            json!({"_t":"a","_3":[0,0,0]}),
            "/3",
            "original array index out of bounds",
        ),
        (
            json!({"_t":"a","_0":[source[0],0,0],"0":[9,4],"2":[2,7]}),
            "/2",
            "target array index out of bounds",
        ),
        (
            json!({"_t":"a","_0":[source[0],0,0],"1":[9,4]}),
            "/1",
            "replacement old value does not match",
        ),
    ] {
        let delta = Delta::from_value(raw).unwrap();
        let error = patch(&source, &delta).unwrap_err();
        assert_eq!(
            (error.path.as_str(), error.message.as_str()),
            (path, message)
        );
        let owned = patch_owned(source.clone(), &delta).unwrap_err();
        assert_eq!((error.path, error.message), (owned.path, owned.message));
    }
    // Mixed structure keeps existing move/addition semantics.
    for raw in [
        json!({"_t":"a","_1":[1,2,3],"2":[1,9]}),
        json!({"_t":"a","_1":[1,0,0],"1":[9]}),
    ] {
        let delta = Delta::from_value(raw).unwrap();
        assert_eq!(
            patch(&source, &delta).unwrap(),
            patch_owned(source.clone(), &delta).unwrap()
        );
    }
}

#[test]
fn borrowed_array_insertions_do_not_clone_discarded_payloads() {
    let source = json!([
        "a".repeat(SIZE),
        {"a/~": "kept"},
        "b".repeat(SIZE),
        9
    ]);
    let delta = Delta::from_value(json!({
        "_t": "a", "_0": [source[0],0,0], "0": [true],
        "2": [source[2], 7], "4": ["new"]
    }))
    .unwrap();
    let expected = json!([true, source[1], 7, 9, "new"]);
    let forward = delta.to_forward_only();
    let options = TextPatchOptions::default();
    let modes = [
        track(|| patch(&source, &delta)),
        track(|| patch_fuzzy(&source, &delta, &options)),
        track(|| forward.patch(&source)),
    ];
    let counts = modes.each_ref().map(|(_, count)| *count);
    for (result, (requests, bytes)) in modes {
        assert_eq!(result.unwrap(), expected);
        eprintln!("mixed insertion large allocations {requests}, bytes {bytes}");
    }
    assert_eq!(patch_owned(source.clone(), &delta).unwrap(), expected);
    assert_eq!(palim::unpatch(&expected, &delta).unwrap(), source);
    assert_eq!(counts, [(0, 0); 3]);
}

#[test]
fn borrowed_array_insertion_controls_match_owned() {
    let mut checked = 0;
    for len in 0..=5 {
        let source = Value::Array((0..len).map(|i| json!({"n": i})).collect());
        for mask in 0..(1 << len) {
            for position in 0..=len - (mask as u32).count_ones() as usize {
                let mut edits = serde_json::Map::new();
                edits.insert("_t".into(), json!("a"));
                let mut expected = vec![];
                for i in 0..len {
                    if mask & (1 << i) != 0 {
                        edits.insert(format!("_{i}"), json!([source[i], 0, 0]));
                    } else {
                        if expected.len() == position {
                            edits.insert(position.to_string(), json!(["insertion"]));
                            expected.push(json!("insertion"));
                        }
                        if i % 2 == 0 {
                            edits.insert(expected.len().to_string(), json!({"n":[i,99]}));
                            expected.push(json!({"n":99}));
                        } else {
                            expected.push(source[i].clone());
                        }
                    }
                }
                if expected.len() == position {
                    edits.insert(position.to_string(), json!(["insertion"]));
                    expected.push(json!("insertion"));
                }
                let delta = Delta::from_value(Value::Object(edits)).unwrap();
                let actual = patch(&source, &delta).unwrap();
                assert_eq!(actual, Value::Array(expected));
                assert_eq!(
                    actual.to_string(),
                    patch_owned(source.clone(), &delta).unwrap().to_string()
                );
                assert_eq!(actual, delta.to_forward_only().patch(&source).unwrap());
                assert_eq!(palim::unpatch(&actual, &delta).unwrap(), source);
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 192);
    let source = json!([1, 2]);
    for raw in [
        json!({"_t":"a","_0":[9,0,0],"1":[true]}),
        json!({"_t":"a","0":[true],"4":[false]}),
        json!({"_t":"a","0":[true],"1":[9,4]}),
    ] {
        let delta = Delta::from_value(raw).unwrap();
        let a = patch(&source, &delta).unwrap_err();
        let b = patch_owned(source.clone(), &delta).unwrap_err();
        assert_eq!((a.path, a.message), (b.path, b.message));
    }
}

#[test]
fn borrowed_array_moves_copy_only_retained_payloads() {
    let source = json!([
        "a".repeat(SIZE),
        "b".repeat(SIZE),
        "c".repeat(SIZE),
        "d".repeat(SIZE + 1),
        "tail"
    ]);
    // Two crossing moves, one with a replacement, plus a deletion, an
    // insertion and a replacement of a survivor at its shifted position.
    let delta = Delta::from_value(json!({
        "_t":"a", "_0":[source[0],3,3], "_1":[source[1],0,0], "_3":["",0,3],
        "1":["new"], "2":[source[2],false], "3":[source[0],true]
    }))
    .unwrap();
    let expected = json!([source[3], "new", false, true, "tail"]);
    let forward = delta.to_forward_only();
    let options = TextPatchOptions::default();
    let modes = [
        track(|| patch(&source, &delta)),
        track(|| patch_fuzzy(&source, &delta, &options)),
        track(|| forward.patch(&source)),
    ];
    let counts = modes.each_ref().map(|(_, count)| *count);
    for (result, (requests, bytes)) in modes {
        assert_eq!(result.unwrap(), expected);
        eprintln!("mixed move large allocations {requests}, bytes {bytes}");
    }
    assert_eq!(patch_owned(source.clone(), &delta).unwrap(), expected);
    assert_eq!(palim::unpatch(&expected, &delta).unwrap(), source);
    assert_eq!(counts, [(1, SIZE + 1); 3]);
}

#[test]
fn borrowed_array_move_edits_follow_target_coordinates() {
    for from in 0..4 {
        for to in 0..4 {
            for edited in 0..4 {
                let source = json!([{"a/~":0},{"a/~":1},{"a/~":2},{"a/~":3}]);
                let mut rows = source.as_array().unwrap().clone();
                let moved = rows.remove(from);
                rows.insert(to, moved);
                let delta = Delta::from_value(json!({
                    "_t":"a", (format!("_{from}")):[source[from],to,3],
                    (edited.to_string()):{"a/~":[rows[edited]["a/~"],99]}
                }))
                .unwrap();
                rows[edited]["a/~"] = json!(99);
                let actual = patch(&source, &delta).unwrap();
                assert_eq!(actual, Value::Array(rows));
                assert_eq!(
                    actual.to_string(),
                    patch_owned(source.clone(), &delta).unwrap().to_string()
                );
                assert_eq!(actual, delta.to_forward_only().patch(&source).unwrap());
                assert_eq!(palim::unpatch(&actual, &delta).unwrap(), source);
            }
        }
    }

    let source = json!([{"a/~":0},1,2]);
    for (raw, path) in [
        (
            json!({"_t":"a","_0":["",2,3],"2":{"a/~":[9,10]}}),
            "/2/a~1~0",
        ),
        (json!({"_t":"a","_0":[true,2,3]}), "/0"),
        (json!({"_t":"a","_3":["",1,3]}), "/3"),
        (json!({"_t":"a","_0":["",4,3]}), "/4"),
    ] {
        let delta = Delta::from_value(raw).unwrap();
        let a = patch(&source, &delta).unwrap_err();
        let b = patch_owned(source.clone(), &delta).unwrap_err();
        assert_eq!(a.path, path);
        assert_eq!((a.path, a.message), (b.path, b.message));
    }
}
