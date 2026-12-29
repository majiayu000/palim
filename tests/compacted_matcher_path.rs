use palim::{DiffOptions, DiffPatcher, apply_json_patch, patch, unpatch};
use serde_json::json;
use std::sync::{Arc, Mutex};

#[test]
fn compacted_parent_keeps_nested_matcher_in_input_coordinates() {
    let left = json!({"rows":[{"id":"A","tasks":[{"id":"q","n":1,"local":"saved"}]}]});
    let right =
        json!({"rows":[{"id":"B"},null,{"id":"A","tasks":[{"id":"q","n":2,"local":"incoming"}]}]});
    let expected =
        json!({"rows":[{"id":"B"},{"id":"A","tasks":[{"id":"q","n":2,"local":"saved"}]}]});
    let seen = Arc::new(Mutex::new(Vec::new()));
    let paths = seen.clone();
    let engine = DiffPatcher::new(DiffOptions {
        array_item_matcher: Some(Arc::new(move |path, a, b| {
            paths.lock().unwrap().push(path.to_owned());
            matches!(path, "/rows" | "/rows/2/tasks") && a.get("id") == b.get("id")
        })),
        node_filter: Some(Arc::new(|path, _, _| {
            path != "/rows/1" && !path.ends_with("/local")
        })),
        ..Default::default()
    });
    let change = engine.diff(&left, &right).unwrap().unwrap();
    assert_eq!(patch(&left, &change).unwrap(), expected);
    assert_eq!(unpatch(&expected, &change).unwrap(), left);
    assert_eq!(
        apply_json_patch(&left, &change.to_json_patch(&left).unwrap()).unwrap(),
        expected
    );
    let standard = engine
        .diff_json_patch(&left, &right, &Default::default())
        .unwrap();
    assert_eq!(apply_json_patch(&left, &standard).unwrap(), expected);
    let seen = seen.lock().unwrap();
    assert!(seen.iter().any(|path| path == "/rows/2/tasks"));
    assert!(!seen.iter().any(|path| path == "/rows/1/tasks"));
}
