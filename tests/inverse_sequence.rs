use palim::{Patch, apply_json_patch, invert_json_patch, invert_json_patch_guarded};
use serde_json::{Value, json};

#[test]
fn inverse_reverses_the_steps_but_not_the_actions_inside_a_move() {
    let amount: Value = serde_json::from_str("9007199254740993.125").unwrap();
    let saved = json!({"amount":amount, "extra":[true, null, "雪"]});
    let before = json!({"src":saved, "a/~":[1,2,3], "slot":"old", "rev":1});
    let patch: Patch = serde_json::from_value(json!([
        {"op":"test", "path":"/rev", "value":1},
        {"op":"replace", "path":"/rev", "value":2},
        {"op":"move", "from":"/src", "path":"/slot"},
        {"op":"copy", "from":"/slot", "path":"/backup"},
        {"op":"move", "from":"/a~1~0/0", "path":"/a~1~0/-"},
        {"op":"remove", "path":"/slot"},
        {"op":"add", "path":"/flag", "value":true}
    ]))
    .unwrap();
    let after = apply_json_patch(&before, &patch).unwrap();
    let undo = invert_json_patch(&before, &patch).unwrap();
    assert_eq!(
        serde_json::to_value(&undo).unwrap(),
        json!([
            {"op":"remove", "path":"/flag"},
            {"op":"add", "path":"/slot", "value":saved},
            {"op":"remove", "path":"/a~1~0/2"},
            {"op":"add", "path":"/a~1~0/0", "value":1},
            {"op":"remove", "path":"/backup"},
            {"op":"replace", "path":"/slot", "value":"old"},
            {"op":"add", "path":"/src", "value":saved},
            {"op":"replace", "path":"/rev", "value":1}
        ])
    );
    assert_eq!(apply_json_patch(&after, &undo).unwrap(), before);
    let guarded = invert_json_patch_guarded(&before, &patch).unwrap();
    assert_eq!(apply_json_patch(&after, &guarded).unwrap(), before);
    let mut drift = after;
    drift["flag"] = json!(false);
    assert!(apply_json_patch(&drift, &guarded).is_err());
}

#[test]
fn invalid_step_keeps_the_forward_error_even_after_a_valid_move() {
    let before = json!({"a":1,"b":2});
    let patch: Patch = serde_json::from_value(json!([
        {"op":"move", "from":"/a", "path":"/b"},
        {"op":"replace", "path":"/a", "value":3}
    ]))
    .unwrap();
    let error = apply_json_patch(&before, &patch).unwrap_err();
    assert_eq!(invert_json_patch(&before, &patch).unwrap_err(), error);
    assert_eq!(
        invert_json_patch_guarded(&before, &patch).unwrap_err(),
        error
    );
}
