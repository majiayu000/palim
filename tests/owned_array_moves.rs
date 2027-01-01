use palim::{Delta, patch, patch_owned, unpatch};
use serde_json::{Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};
thread_local! {static BYTES:Cell<Option<usize>> = const { Cell::new(None) };}
struct Measure;
#[global_allocator]
static GLOBAL: Measure = Measure;
unsafe impl GlobalAlloc for Measure {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = BYTES.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + layout.size()));
            }
        });
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let _ = BYTES.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + size));
            }
        });
        unsafe { System.realloc(p, layout, size) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) }
    }
}
fn measured(f: impl FnOnce() -> Value) -> (Value, usize) {
    BYTES.set(Some(0));
    let v = f();
    (v, BYTES.replace(None).unwrap())
}

#[test]
fn owned_moves_need_no_extra_payload_table() {
    // Booleans need no payload allocation even for the borrowed control.
    for count in [4096, 64] {
        let mut wire = json!({"_t":"a"});
        let source = Value::Array((0..count).map(|i| Value::Bool(i % 3 == 0)).collect());
        for old in 0..count {
            wire[format!("_{old}")] = json!(["", count - 1 - old, 3]);
        }
        let delta = Delta::from_value(wire).unwrap();
        let (expected, borrowed) = measured(|| patch(&source, &delta).unwrap());
        let (actual, owned) = measured(|| patch_owned(source, &delta).unwrap());
        assert_eq!(actual, expected);
        eprintln!("{count} moves: borrowed={borrowed} owned={owned} bytes");
        assert!(owned <= borrowed, "unexpected extra owned move storage");
    }
}

#[test]
fn moved_and_surviving_values_can_both_be_edited() {
    let source = json!([null,"drop",{"x":1},false,null,"last"]);
    let delta = Delta::from_value(json!({
        "_t":"a", "_0":[null,5,3], "_1":["drop",0,0], "_2":[{"x":1},2,3],
        "_5":["last",0,3], "1":[false,true], "2":{"x":[1,2]}, "4":["new"]
    }))
    .unwrap();
    let result = patch_owned(source.clone(), &delta).unwrap();
    assert_eq!(result, json!(["last",true,{"x":2},null,"new",null]));
    assert_eq!(unpatch(&result, &delta).unwrap(), source);
}

#[test]
fn move_errors_still_name_original_and_destination_indices() {
    let source = json!({"~/":[1,2]});
    for (change, path) in [
        (json!({"_t":"a","_0":[9,1,3]}), "/~0~1/0"),
        (json!({"_t":"a","_0":[1,2,3]}), "/~0~1/2"),
        (json!({"_t":"a","_0":[1,1,3],"1":[2,9]}), "/~0~1/1"),
    ] {
        let delta = Delta::from_value(json!({"~/":change})).unwrap();
        let err = patch_owned(source.clone(), &delta).unwrap_err();
        assert_eq!(err.path, path);
        assert_eq!(err, patch(&source, &delta).unwrap_err());
    }
}

#[test]
fn every_pair_of_move_targets_matches_borrowed_replay() {
    let rows = json!([0, 1, null, 3, 4, 5, 6, 7]);
    for a in 0..8 {
        for b in 0..8 {
            if a == b {
                continue;
            }
            let delta = Delta::from_value(json!({"_t":"a","_1":[1,a,3],"_6":[6,b,3]})).unwrap();
            let result = patch_owned(rows.clone(), &delta).unwrap();
            assert_eq!(result, patch(&rows, &delta).unwrap());
            assert_eq!(result[a as usize], 1);
            assert_eq!(result[b as usize], 6);
            assert_eq!(unpatch(&result, &delta).unwrap(), rows);
        }
    }
    // Growth without moves also uses the general array builder.
    let delta = Delta::from_value(json!({"_t":"a","0":[null],"9":["end"]})).unwrap();
    assert_eq!(
        patch_owned(rows.clone(), &delta).unwrap(),
        patch(&rows, &delta).unwrap()
    );
}
