use palim::{Delta, patch, reverse};
use serde_json::{Map, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};
thread_local! {static LARGE:Cell<Option<usize>> = const { Cell::new(None) };}
struct Measure;
#[global_allocator]
static GLOBAL: Measure = Measure;
unsafe impl GlobalAlloc for Measure {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = LARGE.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + usize::from(layout.size() >= 4096)));
            }
        });
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let _ = LARGE.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n + usize::from(size >= 4096)));
            }
        });
        unsafe { System.realloc(p, layout, size) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) }
    }
}
#[test]
fn reverse_array_parts_do_not_construct_successful_index_pointers() {
    let key = "k".repeat(4096);
    let mut changes = Map::new();
    changes.insert("_t".into(), json!("a"));
    for i in 0..256 {
        changes.insert(i.to_string(), json!([true]));
    }
    let delta = Delta::from_value(json!({(key.clone()):changes})).unwrap();
    let before = json!({(key.clone()):[]});
    let after = json!({(key):vec![true;256]});
    assert_eq!(patch(&before, &delta).unwrap(), after);
    LARGE.set(Some(0));
    let inverse = reverse(&delta).unwrap();
    let count = LARGE.replace(None).unwrap();
    assert_eq!(patch(&after, &inverse).unwrap(), before);
    assert_eq!(reverse(&inverse).unwrap().as_value(), delta.as_value());
    eprintln!("large reverse allocations={count}");
    assert!(
        count < 16,
        "successful index parsing constructed long diagnostic pointers: {count}"
    );
}

#[test]
fn array_parts_mix_move_add_remove_and_target_changes() {
    let delta = Delta::from_value(json!({
        "a/~": {"_t":"a","_0":["a",2,3],"_1":["b",0,0],"0":["d"],"1":["c","C"]}
    }))
    .unwrap();
    let source = json!({"a/~":["a","b","c"]});
    let target = json!({"a/~":["d","C","a"]});
    assert_eq!(patch(&source, &delta).unwrap(), target);
    assert_eq!(patch(&target, &reverse(&delta).unwrap()).unwrap(), source);
    let operations = delta.to_json_patch(&source).unwrap();
    let mut exported = source;
    json_patch::patch(&mut exported, &operations).unwrap();
    assert_eq!(exported, target);
    for (k, msg) in [
        ("_01", "array index must be canonical decimal"),
        ("~bad/", "invalid array index"),
    ] {
        let invalid = Delta::from_value(json!({"a/~":{"_t":"a",(k):[true,0,0]}})).unwrap_err();
        assert_eq!(
            invalid.path,
            format!("/a~1~0/{}", k.replace('~', "~0").replace('/', "~1"))
        );
        assert_eq!(invalid.message, msg);
    }
}
