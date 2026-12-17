use palim::{Delta, patch, patch_in_place, patch_owned, unpatch};
use serde_json::{Value, json};

#[test]
fn nonstructural_changes_reuse_the_owned_array_buffer() {
    let mut source = Value::Array(vec![json!("unchanged"); 2048]);
    source[17] = json!({"n": 2});
    let mut expected = source.clone();
    expected[17]["n"] = json!(3);
    expected[512] = json!("updated");
    let delta = Delta::from_value(json!({
        "_t": "a", "17": {"n":[2,3]}, "512": ["unchanged","updated"]
    }))
    .unwrap();
    let saved = source.clone();
    let buffer = source.as_array().unwrap().as_ptr();
    let updated = patch_owned(source, &delta).unwrap();
    assert_eq!(updated, expected);
    assert_eq!(updated.as_array().unwrap().as_ptr(), buffer);
    assert_eq!(unpatch(&updated, &delta).unwrap(), saved);
    assert_eq!(delta.to_forward_only().patch(&saved).unwrap(), expected);
}

#[test]
fn validate_all_target_indices_before_applying_edits_and_keep_strict_paths() {
    let mut source = json!({"~a/": [1, 2]});
    let saved = source.clone();
    let bounds = Delta::from_value(json!({"~a/": {"_t":"a", "0":[0,1], "2":[2,3]}})).unwrap();
    let error = patch(&source, &bounds).unwrap_err();
    assert_eq!(error.path, "/~0a~1/2");
    assert_eq!(error.message, "target array index out of bounds");
    let drift = Delta::from_value(json!({"~a/": {"_t":"a", "0":[1,3], "1":[9,4]}})).unwrap();
    assert_eq!(
        patch_in_place(&mut source, &drift).unwrap_err().path,
        "/~0a~1/1"
    );
    assert_eq!(source, saved);
    assert_eq!(
        drift.to_forward_only().patch(&source).unwrap(),
        json!({"~a/": [3,4]})
    );
}

#[test]
fn structural_replacement_with_unchanged_length_still_moves_then_edits() {
    let source = json!([1, 2, 3]);
    let delta = Delta::from_value(json!({"_t":"a", "_2":["",0,3], "0":[3,4]})).unwrap();
    assert_eq!(patch_owned(source, &delta).unwrap(), json!([4, 1, 2]));
    let delta = Delta::from_value(json!({"_t":"a", "_0":[1,0,0], "2":[4]})).unwrap();
    assert_eq!(
        patch_owned(json!([1, 2, 3]), &delta).unwrap(),
        json!([2, 3, 4])
    );
}
