use palim::{Patch, apply_json_patch, invert_json_patch, invert_json_patch_guarded};
use serde_json::{Value, json};

fn check(before: Value, destination: &str, expected: Value) {
    let forward: Patch =
        serde_json::from_value(json!([{"op":"move","from":"/a~1b~0/0","path":destination}]))
            .unwrap();
    let after = apply_json_patch(&before, &forward).unwrap();
    assert_eq!(after, expected);
    for invert in [invert_json_patch, invert_json_patch_guarded] {
        let undo = invert(&before, &forward).unwrap();
        let saved: Patch = serde_json::from_slice(&serde_json::to_vec(&undo).unwrap()).unwrap();
        assert_eq!(
            apply_json_patch(&after, &saved).unwrap(),
            before,
            "undo {destination}: {saved:?}"
        );
    }
}

#[test]
fn shifted_move_preserves_empty_pointer_tokens() {
    for dest in [
        json!({"":"旧值","keep":3}),
        json!({"":null,"keep":3}),
        json!({"keep":3}),
    ] {
        check(
            json!({"a/b~":["new",{"skip":1},dest]}),
            "/a~1b~0/1/",
            json!({"a/b~":[{"skip":1},{"":"new","keep":3}]}),
        );
    }
}

#[test]
fn shifted_move_into_an_array_at_an_empty_key_undoes_append() {
    check(
        json!({"a/b~":["new",0,{"":[1,2],"keep":3}]}),
        "/a~1b~0/1//-",
        json!({"a/b~":[0,{"":[1,2,"new"],"keep":3}]}),
    );
}
