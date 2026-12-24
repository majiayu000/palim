use palim::{Delta, reverse};
use serde_json::{Map, Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};
thread_local! {static COUNTS:Cell<Option<(usize,usize)>>=const{Cell::new(None)};}
const REMOVED: usize = 513;
const INSERTED: usize = 997;
struct Tracker;
#[global_allocator]
static GLOBAL: Tracker = Tracker;
fn count(size: usize) {
    let _ = COUNTS.try_with(|c| {
        if let Some((a, b)) = c.get() {
            c.set(Some((
                a + usize::from(size == REMOVED * std::mem::size_of::<usize>()),
                b + usize::from(size == INSERTED * std::mem::size_of::<usize>()),
            )))
        }
    });
}
unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count(l.size());
        unsafe { System.alloc(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        count(n);
        unsafe { System.realloc(p, l, n) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}
#[test]
fn reversing_pure_insertions_and_removals_needs_no_rank_vectors() {
    let mut map = Map::new();
    map.insert("_t".into(), json!("a"));
    let mut expected = Map::new();
    expected.insert("_t".into(), json!("a"));
    for i in 0..REMOVED {
        map.insert(format!("_{i}"), json!([i, 0, 0]));
        expected.insert(i.to_string(), json!([i]));
    }
    for i in 0..INSERTED {
        map.insert(i.to_string(), json!([i]));
        expected.insert(format!("_{i}"), json!([i, 0, 0]));
    }
    let delta = Delta::from_value(Value::Object(map)).unwrap();
    COUNTS.set(Some((0, 0)));
    let result = reverse(&delta).unwrap();
    let counts = COUNTS.replace(None).unwrap();
    assert_eq!(result.into_value(), Value::Object(expected));
    eprintln!("rank-vector allocation sizes: {counts:?}");
    assert_eq!(counts, (0, 0));
}

#[test]
fn reverse_keeps_survivor_rank_and_moved_edit_mapping() {
    let left = json!(["remove", {"x":1}, "keep", {"y":1}]);
    let right = json!([{"y":2}, "add", {"x":2}, "keep"]);
    let delta=Delta::from_value(json!({"_t":"a","_0":["remove",0,0],"_3":[{"y":1},0,3],"1":["add"],"0":{"y":[1,2]},"2":{"x":[1,2]}})).unwrap();
    assert_eq!(palim::patch(&left, &delta).unwrap(), right);
    let inverse = reverse(&delta).unwrap();
    assert_eq!(palim::patch(&right, &inverse).unwrap(), left);
    assert_eq!(
        inverse.as_value(),
        &json!({"_t":"a","0":["remove"],"_0":[{"y":2},3,3],"_1":["add",0,0],"1":{"x":[2,1]},"3":{"y":[2,1]}})
    );
}
