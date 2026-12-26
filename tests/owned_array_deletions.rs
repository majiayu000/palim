use palim::{Delta, patch, patch_in_place, patch_owned, unpatch};
use serde_json::{Value, json};
#[test]
fn deletion_only_reuses_owned_array_buffer_and_edits_target_indices() {
    let source = Value::Array((0..2048).map(|i| json!({"n":i})).collect());
    let saved = source.clone();
    let buffer = source.as_array().unwrap().as_ptr();
    let delta = Delta::from_value(json!({"_t":"a", "_0":[{"n":0},0,0], "_1024":[{"n":1024},0,0], "_2047":[{"n":2047},0,0], "1023":{"n":[1025,9999]}})).unwrap();
    let mut expected = saved.as_array().unwrap().clone();
    for index in [2047, 1024, 0] {
        expected.remove(index);
    }
    expected[1023]["n"] = json!(9999);
    let result = patch_owned(source, &delta).unwrap();
    assert_eq!(result, Value::Array(expected));
    assert_eq!(result.as_array().unwrap().as_ptr(), buffer);
    assert_eq!(unpatch(&result, &delta).unwrap(), saved);
    assert_eq!(patch(&saved, &delta).unwrap(), result);
    assert_eq!(delta.to_forward_only().patch(&saved).unwrap(), result);
}
#[test]
fn deletion_only_preserves_strict_removal_and_target_error_paths() {
    let mut source = json!({"~a/":[0,1,2,3]});
    let saved = source.clone();
    for (d, path, message) in [
        (
            json!({"_t":"a","_1":[9,0,0],"0":[0,4]}),
            "/~0a~1/1",
            "array operation old value does not match",
        ),
        (
            json!({"_t":"a","_1":[1,0,0],"3":[3,4]}),
            "/~0a~1/3",
            "target array index out of bounds",
        ),
        (
            json!({"_t":"a","_1":[1,0,0],"1":[9,4]}),
            "/~0a~1/1",
            "replacement old value does not match",
        ),
    ] {
        let delta = Delta::from_value(json!({"~a/":d})).unwrap();
        let err = patch_in_place(&mut source, &delta).unwrap_err();
        assert_eq!((err.path.as_str(), err.message.as_str()), (path, message));
        assert_eq!(source, saved);
    }
    let delta = Delta::from_value(json!({"_t":"a","_0":[1,0,0],"_1":[2,0,0]})).unwrap();
    assert_eq!(patch_owned(json!([1, 2]), &delta).unwrap(), json!([]));
}
