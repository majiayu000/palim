use palim::{CompareOptions, compare};
use serde_json::{Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::{Arc, Mutex},
};
thread_local! { static COST: Cell<Option<(usize,usize)>> = const { Cell::new(None) }; }
struct Tracker;
#[global_allocator]
static GLOBAL: Tracker = Tracker;
fn account(size: usize) {
    let _ = COST.try_with(|c| {
        if let Some((n, b)) = c.get() {
            c.set(Some((n + 1, b + size)));
        }
    });
}
unsafe impl GlobalAlloc for Tracker {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        account(l.size());
        unsafe { System.alloc(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        account(n);
        unsafe { System.realloc(p, l, n) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}
#[test]
fn equal_leaf_children_do_not_allocate_unused_paths() {
    let mut entries = serde_json::Map::new();
    for i in 0..1024 {
        let key = format!("{i:04}{}", "/~".repeat(64));
        entries.insert(
            key,
            match i % 3 {
                0 => Value::Null,
                1 => Value::Bool(true),
                _ => json!("é🙂"),
            },
        );
    }
    entries.insert(
        "array/~".into(),
        Value::Array(
            (0..1024)
                .map(|i| {
                    if i % 2 == 0 {
                        json!(false)
                    } else {
                        json!("界")
                    }
                })
                .collect(),
        ),
    );
    let input = Value::Object(entries);
    COST.set(Some((0, 0)));
    let result = compare(&input, &input, &CompareOptions::default()).unwrap();
    let cost = COST.replace(None).unwrap();
    eprintln!(
        "visits={} allocations={} requested_bytes={}",
        result.visited, cost.0, cost.1
    );
    assert_eq!(result.visited, 2050);
    assert_eq!(result.similarity, 1.0);
    assert!(result.differences.is_empty() && result.moves.is_empty());
    assert!(cost.0 < 32, "unused path allocation count: {}", cost.0);
}
#[test]
fn identical_number_children_do_not_allocate_unused_paths() {
    let mut entries = serde_json::Map::new();
    for i in 0..1024 {
        let key = format!("{i:04}{}", "/~".repeat(64));
        entries.insert(
            key,
            match i % 4 {
                0 => json!(i),
                1 => json!(-1.125),
                2 => json!(0.0),
                _ => json!(u64::MAX),
            },
        );
    }
    entries.insert(
        "array/~".into(),
        Value::Array((0..1024).map(|i| json!(i)).collect()),
    );
    let input = Value::Object(entries);
    for options in [
        CompareOptions::default(),
        CompareOptions {
            absolute_tolerance: 0.001,
            relative_tolerance: 0.01,
            ..Default::default()
        },
    ] {
        COST.set(Some((0, 0)));
        let result = compare(&input, &input, &options).unwrap();
        let cost = COST.replace(None).unwrap();
        eprintln!(
            "numeric visits={} allocations={} requested_bytes={}",
            result.visited, cost.0, cost.1
        );
        assert_eq!(result.visited, 2050);
        assert_eq!(result.similarity, 1.0);
        assert!(result.differences.is_empty() && result.moves.is_empty());
        assert!(
            cost.0 < 32,
            "unused numeric path allocation count: {}",
            cost.0
        );
    }
}

#[test]
fn lazy_paths_preserve_budget_errors_callbacks_and_reports() {
    let values = [
        Value::Null,
        json!(true),
        json!(false),
        json!("é🙂"),
        json!(1),
        json!(1.0),
        json!([]),
        json!({}),
    ];
    for (i, a) in values.iter().enumerate() {
        for (j, b) in values.iter().enumerate() {
            let left = json!({"a/~":[a, true],"z/~":a});
            let right = json!({"a/~":[b, true],"z/~":b});
            // No-op callbacks force normal node traversal; compare full reports and errors,
            // including count and pointer under exact work/difference budgets.
            for cap in [
                None,
                Some(0),
                Some(1),
                Some(2),
                Some(3),
                Some(4),
                Some(5),
                Some(20),
            ] {
                for differences in [None, Some(0), Some(1)] {
                    let ordinary = CompareOptions {
                        max_comparisons: cap,
                        max_differences: differences,
                        ..Default::default()
                    };
                    let callback = CompareOptions {
                        node_filter: Some(Arc::new(|_, _, _| true)),
                        custom_equal: Some(Arc::new(|_, _, _| None)),
                        ..ordinary.clone()
                    };
                    let expected = compare(&left, &right, &callback);
                    let actual = compare(&left, &right, &ordinary);
                    match (actual, expected) {
                        (Ok(a), Ok(b)) => assert_eq!(a, b, "{i},{j} {cap:?} {differences:?}"),
                        (Err(a), Err(b)) => assert_eq!(a, b, "{i},{j} {cap:?} {differences:?}"),
                        (a, b) => panic!("unequal outcome: {a:?} {b:?}"),
                    }
                }
            }
        }
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let trace = Arc::clone(&seen);
    let opts = CompareOptions {
        custom_equal: Some(Arc::new(move |path, _, _| {
            trace.lock().unwrap().push(path.to_owned());
            (path == "/a~1~0/0").then_some(false)
        })),
        ..Default::default()
    };
    let v = json!({"a/~":[true,false]});
    let report = compare(&v, &v, &opts).unwrap();
    assert_eq!(report.differences.len(), 1);
    assert_eq!(report.differences[0].path, "/a~1~0/0");
    assert_eq!(
        *seen.lock().unwrap(),
        ["", "/a~1~0", "/a~1~0/0", "/a~1~0/1"]
    );
}
