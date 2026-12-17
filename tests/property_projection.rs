use palim::{DiffOptions, DiffPatcher, apply_json_patch, patch, unpatch};
use serde_json::{Value, json};
use std::sync::Arc;

#[test]
fn property_filters_see_the_original_target_after_array_compaction() {
    let before = json!({"rows/~":[{"id":"a","details":{"local":"saved","score":1}}]});
    let after = json!({"rows/~":[
        {"id":"b"}, {"id":"skip"}, {"id":"a","details":{"local":"incoming","score":2}}
    ]});

    // The retained item is at /0 in the source and /1 in the output, but
    // its properties came from /2. Only that input path should filter it.
    for (excluded, local) in [
        ("/rows~1~0/2/details", "saved"),
        ("/rows~1~0/1/details", "incoming"),
    ] {
        let engine = DiffPatcher::new(DiffOptions {
            object_hash: Some(Arc::new(|item, _| item.get("id").map(Value::to_string))),
            node_filter: Some(Arc::new(|path, _, _| path != "/rows~1~0/1")),
            property_filter: Some(Arc::new(move |key, _, _, parent| {
                key != "local" || parent != excluded
            })),
            ..Default::default()
        });
        let expected = json!({"rows/~":[
            {"id":"b"}, {"id":"a","details":{"local":local,"score":2}}
        ]});
        let delta = engine.diff(&before, &after).unwrap().unwrap();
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

#[test]
fn property_filters_compose_across_compacted_arrays() {
    let before = json!([{"id":1,"items":[{"id":2,"local":"old"}]}]);
    let after = json!([
        {"id":3}, null, {"id":1,"items":[{"id":4}, null, {"id":2,"local":"new"}]}
    ]);
    let engine = DiffPatcher::new(DiffOptions {
        array_item_matcher: Some(Arc::new(|_, a, b| a["id"] == b["id"])),
        node_filter: Some(Arc::new(|path, _, _| !matches!(path, "/1" | "/2/items/1"))),
        property_filter: Some(Arc::new(|key, _, _, parent| {
            key != "local" || parent != "/2/items/2"
        })),
        ..Default::default()
    });
    let expected = json!([{"id":3},{"id":1,"items":[{"id":4},{"id":2,"local":"old"}]}]);
    let delta = engine.diff(&before, &after).unwrap().unwrap();
    assert_eq!(patch(&before, &delta).unwrap(), expected);
    assert_eq!(unpatch(&expected, &delta).unwrap(), before);
}

#[test]
fn retained_source_rows_never_take_properties_from_a_different_row() {
    let before = json!({"rows/~":[
        {"id":"a", "note":"first", "pinned":1},
        {"id":"b", "note":"second", "pinned":2}
    ]});
    for (excluded, retained) in [
        ("/rows~1~0/1", before["rows/~"][1].clone()),
        ("/rows~1~0/1/pinned", json!({"pinned":2,"note":"second"})),
        ("/rows~1~0/0/pinned", json!({"pinned":1,"note":"first"})),
    ] {
        let expected = json!({"rows/~":[retained]});
        for after in [json!({"rows/~":[]}), json!({})] {
            for keyed in [false, true] {
                let mut options = DiffOptions {
                    node_filter: Some(Arc::new(move |path, _, _| path != excluded)),
                    property_filter: Some(Arc::new(|name, _, _, _| name != "note")),
                    ..Default::default()
                };
                if keyed {
                    options.object_hash = Some(Arc::new(|v, _| v.get("id").map(Value::to_string)));
                }
                let engine = DiffPatcher::new(options);
                let delta = engine.diff(&before, &after).unwrap().unwrap();
                assert_eq!(patch(&before, &delta).unwrap(), expected);
                assert_eq!(unpatch(&expected, &delta).unwrap(), before);
                let standard = engine
                    .diff_json_patch(&before, &after, &Default::default())
                    .unwrap();
                assert_eq!(apply_json_patch(&before, &standard).unwrap(), expected);
            }
        }
    }
}

#[test]
fn property_filters_see_retained_source_parents_before_compaction() {
    let before = json!([{"id":1,"note":"one"},{"id":2,"note":"two","keep":true}]);
    let engine = DiffPatcher::new(DiffOptions {
        node_filter: Some(Arc::new(|path, _, _| path != "/1/keep")),
        property_filter: Some(Arc::new(|name, left, right, parent| {
            if name == "note" {
                assert_eq!(parent, "/1");
                assert_eq!(left["id"], 2);
                assert_eq!(right, &json!({"keep":true}));
                return false;
            }
            true
        })),
        ..Default::default()
    });
    let expected = json!([{"note":"two", "keep":true}]);
    let delta = engine.diff(&before, &json!([])).unwrap().unwrap();
    assert_eq!(patch(&before, &delta).unwrap(), expected);
    assert_eq!(unpatch(&expected, &delta).unwrap(), before);
}
