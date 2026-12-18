use palim::{CompareOptions, CompareReport, compare};
use serde_json::{Value, json};
use std::sync::Arc;

#[test]
fn nested_removals_and_moves_reference_original_document() {
    let from = json!([{"id":1,"a/b~":[{"id":10,"":null},{"id":11,"v":5}],"drop":"old"},
                   {"id":2,"a/b~":[]}]);
    let to = json!([{"id":2,"a/b~":[]},
                  {"id":1,"a/b~":[{"id":11,"v":6},{"id":10}],"new":"added"}]);
    for unordered in [false, true] {
        let options = CompareOptions {
            object_hash: Some(Arc::new(|v, _| v.get("id").map(Value::to_string))),
            unordered: Some(Arc::new(move |path| unordered && path.is_empty())),
            ..Default::default()
        };
        let report = compare(&from, &to, &options).unwrap();
        let restored: CompareReport =
            serde_json::from_slice(&serde_json::to_vec(&report).unwrap()).unwrap();
        assert_eq!(report.differences, restored.differences);
        assert_eq!(report.moves, restored.moves);
        assert_eq!(report.visited, restored.visited);
        assert!((report.similarity - restored.similarity).abs() <= f64::EPSILON);
        assert_eq!(report.moves.len(), if unordered { 2 } else { 4 });
        assert_eq!(report.differences.len(), 4);
        for change in &report.differences {
            if change.right.is_none() {
                assert_eq!(
                    from.pointer(&change.path),
                    change.left.as_ref(),
                    "removed at {}",
                    change.path
                );
            } else {
                assert_eq!(
                    to.pointer(&change.path),
                    change.right.as_ref(),
                    "target at {}",
                    change.path
                );
            }
        }
        for m in &report.moves {
            assert_eq!(
                from.pointer(&m.from).unwrap()["id"],
                to.pointer(&m.path).unwrap()["id"]
            );
        }
        assert!(
            report
                .moves
                .iter()
                .any(|m| m.from == "/0/a~1b~0/1" && m.path == "/1/a~1b~0/0")
        );
        assert!(
            report
                .differences
                .iter()
                .any(|d| d.path == "/0/a~1b~0/0/" && d.left == Some(Value::Null))
        );
    }
}
#[test]
fn source_coordinates_do_not_leak_to_an_unmoved_sibling() {
    let options = CompareOptions {
        array_item_matcher: Some(Arc::new(|_, a, b| a["id"] == b["id"])),
        ..Default::default()
    };
    let a = json!([{"id":0},{"id":1,"old":true},{"id":2,"old":false}]);
    let b = json!([{"id":1},{"id":0},{"id":2}]);
    let r = compare(&a, &b, &options).unwrap();
    assert_eq!(
        r.differences
            .iter()
            .map(|d| d.path.as_str())
            .collect::<Vec<_>>(),
        ["/1/old", "/2/old"]
    );
}

#[test]
fn difference_budget_reports_the_same_pointer_as_the_omitted_removal() {
    let source = json!([{"id": "a", "old/~": null}, {"id": "b"}]);
    let target = json!([{"id": "b"}, {"id": "a"}]);
    for unordered in [false, true] {
        let mut options = CompareOptions {
            object_hash: Some(Arc::new(|v, _| v.get("id").map(Value::to_string))),
            unordered: Some(Arc::new(move |_| unordered)),
            ..Default::default()
        };
        let report = compare(&source, &target, &options).unwrap();
        assert_eq!(report.differences.len(), 1);
        let removal = &report.differences[0];
        assert_eq!(removal.path, "/0/old~1~0");
        options.max_differences = Some(report.moves.len());
        let error = compare(&source, &target, &options).unwrap_err();
        assert!(error.message.contains("max_differences"));
        assert_eq!(error.path, removal.path);
        assert_eq!(source.pointer(&error.path), Some(&Value::Null));

        options.max_differences = Some(report.moves.len() + 1);
        assert_eq!(compare(&source, &target, &options).unwrap(), report);
    }
}

#[test]
fn budget_keeps_target_coordinates_for_changes_inside_a_moved_item() {
    let source = json!([{"id": "a", "n": 1}, {"id": "b"}]);
    let target = json!([{"id": "b"}, {"id": "a", "n": 2}]);
    let options = CompareOptions {
        array_item_matcher: Some(Arc::new(|_, a, b| a["id"] == b["id"])),
        unordered: Some(Arc::new(|_| true)),
        max_differences: Some(0),
        ..Default::default()
    };
    let error = compare(&source, &target, &options).unwrap_err();
    assert_eq!(error.path, "/1/n");
}
