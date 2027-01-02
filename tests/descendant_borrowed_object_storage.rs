use palim::{Delta, TextPatchOptions, diff, patch, patch_fuzzy, patch_owned, unpatch};
use serde_json::{Map, Value, json};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Tracker;
thread_local! {
    static COUNT: Cell<Option<usize>> = const { Cell::new(None) };
    static TARGET_SIZE: Cell<usize> = const { Cell::new(SIZE) };
}
const SIZE: usize = 131_071;
#[global_allocator]
static ALLOC: Tracker = Tracker;
fn count(size: usize) {
    if TARGET_SIZE
        .try_with(|target| target.get() == size)
        .unwrap_or(false)
    {
        let _ = COUNT.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + 1));
            }
        });
    }
}
unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size);
        unsafe { System.realloc(p, layout, size) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) }
    }
}
fn track_size(size: usize, f: impl FnOnce() -> Result<Value, palim::Error>) -> (Value, usize) {
    TARGET_SIZE.set(size);
    COUNT.set(Some(0));
    let result = f();
    let count = COUNT.replace(None).unwrap();
    (result.unwrap(), count)
}

fn track(f: impl FnOnce() -> Result<Value, palim::Error>) -> (Value, usize) {
    track_size(SIZE, f)
}

#[test]
fn descendant_only_object_edits_do_not_clone_discarded_payloads() {
    let source = json!({"keep":true,"outer":{"config":{"remove":"x".repeat(SIZE),"replace":"y".repeat(SIZE),"kept":"text"}}});
    let target = json!({"keep":true,"outer":{"config":{"replace":7,"kept":"text","new":false}}});
    let delta = diff(&source, &target).unwrap().unwrap();
    let expected = delta.as_value();
    assert_eq!(expected.as_object().unwrap().len(), 1);
    assert_eq!(expected["outer"].as_object().unwrap().len(), 1);
    assert!(expected["outer"]["config"].is_object());
    let forward = delta.to_forward_only();
    let owned = patch_owned(source.clone(), &delta).unwrap();
    let options = TextPatchOptions::default();
    let measured = [
        track(|| patch(&source, &delta)),
        track(|| patch_fuzzy(&source, &delta, &options)),
        track(|| forward.patch(&source)),
    ];
    let counts = measured.each_ref().map(|(_, n)| *n);
    for (result, _) in measured {
        assert_eq!(result, target);
        assert_eq!(result.to_string(), owned.to_string());
    }
    assert_eq!(unpatch(&owned, &delta).unwrap(), source);
    eprintln!("descendant-only discarded payload copies {counts:?}");
    assert_eq!(counts, [0; 3]);
}

#[test]
fn descendant_only_object_edits_match_owned_order_and_errors() {
    // Explicit insertion order matters when serde_json/preserve_order is unified downstream.
    let mut config = Map::new();
    config.insert("z".into(), json!(1));
    config.insert("a/~".into(), json!("old"));
    config.insert("q".into(), json!(true));
    let mut source = Map::new();
    source.insert("before".into(), json!("keep"));
    source.insert("outer".into(), json!({"config":Value::Object(config)}));
    source.insert("after".into(), json!(false));
    let source = Value::Object(source);
    for value in [
        json!({"outer":{"config":{"a/~":["old",0,0],"z":[1,4],"new":[null]}}}),
        json!({"outer":{"config":{"a/~":["wrong",0,0],"z":[1,4]}}}),
        json!({"outer":{"config":{"missing":[1,4]}}}),
        json!({"outer":{"config":{"q":{"leaf":[false,true]}}}}),
        json!({"outer":{"config":{"z":[1,4],"q":{"_t":"a","0":[true,false]}}}}),
        json!({"outer":{"config":{"new":[true]}}}),
        json!({"outer":{"config":{"z":[1,{"_t":"a","0":[true,false]}]}}}),
    ] {
        let delta = Delta::from_value(value).unwrap();
        let owned = patch_owned(source.clone(), &delta)
            .map(|v| v.to_string())
            .map_err(|e| e.to_string());
        let borrowed = patch(&source, &delta)
            .map(|v| v.to_string())
            .map_err(|e| e.to_string());
        assert_eq!(borrowed, owned);
        let fuzzy = patch_fuzzy(&source, &delta, &TextPatchOptions::default())
            .map(|v| v.to_string())
            .map_err(|e| e.to_string());
        assert_eq!(fuzzy, owned);
    }
}

#[test]
fn deep_single_child_chain_and_broad_non_discarding_edits() {
    let mut source = json!({"old":"x".repeat(SIZE)});
    let mut target = json!({"old":true});
    let mut wire = json!({"old":["x".repeat(SIZE),true]});
    for _ in 0..64 {
        source = json!({"nested":source});
        target = json!({"nested":target});
        wire = json!({"nested":wire});
    }
    let delta = Delta::from_value(wire).unwrap();
    let (result, copies) = track(|| patch(&source, &delta));
    assert_eq!(result, target);
    assert_eq!(copies, 0);
    assert_eq!(unpatch(&target, &delta).unwrap(), source);

    let mut source = Map::new();
    let mut target = Map::new();
    for i in 0..512 {
        source.insert(i.to_string(), json!({"keep":true}));
        target.insert(i.to_string(), json!({"keep":true,"new":false}));
    }
    source.insert("large".into(), json!("x".repeat(SIZE)));
    target.insert("large".into(), json!("x".repeat(SIZE)));
    let source = Value::Object(source);
    let target = Value::Object(target);
    let delta = diff(&source, &target).unwrap().unwrap();
    let (result, copies) = track(|| patch(&source, &delta));
    assert_eq!(result, target);
    assert_eq!(copies, 1, "the retained payload is cloned exactly once");
}

#[test]
fn descendant_guard_uses_actual_source_string_size_even_for_forward_only() {
    for size in [64 * 1024 - 1, 64 * 1024, 64 * 1024 + 1] {
        let source = json!({"outer":{"old":"x".repeat(size)}});
        let target = json!({"outer":{"old":true}});
        let delta = diff(&source, &target).unwrap().unwrap();
        let forward = delta.to_forward_only();
        let (strict, strict_copies) = track_size(size, || patch(&source, &delta));
        let (projected, forward_copies) = track_size(size, || forward.patch(&source));
        assert_eq!(strict, target);
        assert_eq!(projected, target);
        assert_eq!(unpatch(&target, &delta).unwrap(), source);
        eprintln!("source size {size}: strict {strict_copies}, forward {forward_copies}");
        if size < 64 * 1024 {
            assert!(strict_copies <= 1 && forward_copies <= 1);
        } else {
            assert_eq!([strict_copies, forward_copies], [0; 2]);
        }
    }
}
