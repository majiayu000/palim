use palim::{Delta, DiffOptions, DiffPatcher, patch, unpatch};
use serde_json::{Value, json};
use std::sync::Arc;

#[test]
fn inserted_and_moved_rows_keep_owned_nested_payloads() {
    let amount: Value = serde_json::from_str("9007199254740993.125").unwrap();
    let row = json!({"id": "c", "a/~": [null, {"price": amount, "label": "雪"}]});
    let new = json!({"id": "d", "items": [{"price": amount}]});
    let before = json!([{"id":"a"}, {"id":"b"}, row]);
    let after = json!([row, {"id":"a"}, {"id":"b"}, new]);
    let diff = DiffPatcher::new(DiffOptions {
        include_value_on_move: true,
        object_hash: Some(Arc::new(|v, _| v["id"].as_str().map(str::to_owned))),
        ..Default::default()
    });
    let delta = diff.diff(&before, &after).unwrap().unwrap();
    assert_eq!(
        delta.as_value(),
        &json!({"_t":"a", "_2":[row, 0, 3], "3":[new]})
    );
    let decoded: Delta = serde_json::from_slice(&serde_json::to_vec(&delta).unwrap()).unwrap();
    assert_eq!(patch(&before, &decoded).unwrap(), after);
    assert_eq!(unpatch(&after, &decoded).unwrap(), before);
}

#[test]
fn projected_addition_drops_excluded_children_before_encoding() {
    let diff = DiffPatcher::new(DiffOptions {
        node_filter: Some(Arc::new(|path, _, _| path != "/0/note")),
        ..Default::default()
    });
    let delta = diff
        .diff(&json!([]), &json!([{"id":"c","note":"skip"}]))
        .unwrap()
        .unwrap();
    assert_eq!(delta.as_value(), &json!({"_t":"a", "0":[{"id":"c"}]}));
}
