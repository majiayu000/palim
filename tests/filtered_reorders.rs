use palim::{DiffOptions, DiffPatcher, apply_json_patch, patch, unpatch};
use serde_json::{Value, json};
use std::sync::Arc;

fn check_projection(options: DiffOptions, expected: Value) {
    let before = json!([
        {"id": "red", "label": "old", "local": "red-note"},
        {"id": "blue", "label": "old", "local": "blue-note"}
    ]);
    let after = json!([
        {"id": "blue", "label": "new", "local": "incoming"},
        {"id": "red", "label": "new", "local": "incoming"}
    ]);

    for detect_moves in [true, false] {
        let engine = DiffPatcher::new(DiffOptions {
            detect_moves,
            ..options.clone()
        });
        let delta = engine.diff(&before, &after).unwrap().unwrap();
        let edits = delta.as_value().as_object().unwrap();
        let move_present = edits
            .iter()
            .any(|(key, edit)| key.starts_with('_') && edit.get(2) == Some(&json!(3)));
        assert_eq!(move_present, detect_moves);
        assert_eq!(patch(&before, &delta).unwrap(), expected);
        assert_eq!(unpatch(&expected, &delta).unwrap(), before);
        let exported = delta.to_json_patch(&before).unwrap();
        assert_eq!(apply_json_patch(&before, &exported).unwrap(), expected);
        let standard = engine
            .diff_json_patch(&before, &after, &Default::default())
            .unwrap();
        assert_eq!(apply_json_patch(&before, &standard).unwrap(), expected);
    }
}

fn expected() -> Value {
    json!([
        {"id": "blue", "label": "new", "local": "blue-note"},
        {"id": "red", "label": "new", "local": "red-note"}
    ])
}

#[test]
fn keyed_reorders_keep_node_filtered_source_fields_without_moves() {
    check_projection(
        DiffOptions {
            object_hash: Some(Arc::new(|v, _| v.get("id").map(Value::to_string))),
            node_filter: Some(Arc::new(|path, _, _| !path.ends_with("/local"))),
            ..Default::default()
        },
        expected(),
    );
}

#[test]
fn custom_pairing_keeps_property_filtered_source_fields_without_moves() {
    check_projection(
        DiffOptions {
            array_item_matcher: Some(Arc::new(|_, a, b| a["id"] == b["id"])),
            property_filter: Some(Arc::new(|key, _, _, _| key != "local")),
            ..Default::default()
        },
        expected(),
    );
}

#[test]
fn unfiltered_reorder_still_takes_the_incoming_values() {
    check_projection(
        DiffOptions {
            object_hash: Some(Arc::new(|v, _| v.get("id").map(Value::to_string))),
            ..Default::default()
        },
        json!([
            {"id": "blue", "label": "new", "local": "incoming"},
            {"id": "red", "label": "new", "local": "incoming"}
        ]),
    );
}

#[test]
fn exact_value_matching_keeps_excluded_descendants_of_unchanged_objects() {
    let before = json!([
        {"id": "red", "local": "red-note"},
        {"id": "blue", "local": "blue-note"}
    ]);
    let after = json!([before[1], before[0]]);
    let engine = DiffPatcher::new(DiffOptions {
        match_by_position: false,
        detect_moves: false,
        node_filter: Some(Arc::new(|path, _, _| !path.ends_with("/local"))),
        ..Default::default()
    });
    let delta = engine.diff(&before, &after).unwrap().unwrap();
    assert_eq!(patch(&before, &delta).unwrap(), after);
    assert_eq!(unpatch(&after, &delta).unwrap(), before);
}
