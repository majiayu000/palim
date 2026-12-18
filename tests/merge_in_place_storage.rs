use palim::merge_patch_in_place;
use serde_json::json;

#[test]
fn in_place_merge_retains_unmodified_string_storage() {
    let mut document = json!({"kept": "retain this original string", "nested": {"old": 1}});
    let pointer = document["kept"].as_str().unwrap().as_ptr();
    merge_patch_in_place(&mut document, &json!({"nested": {"old": null, "new": 2}})).unwrap();
    assert_eq!(
        document,
        json!({"kept": "retain this original string", "nested": {"new": 2}})
    );
    assert_eq!(document["kept"].as_str().unwrap().as_ptr(), pointer);
}

#[test]
fn in_place_merge_validates_before_changes() {
    let mut deep = json!(0);
    for _ in 0..129 {
        deep = json!([deep]);
    }
    let mut document = json!({"a": 1, "z": 2});
    let original = document.clone();
    assert!(merge_patch_in_place(&mut document, &json!({"a": null, "z": deep})).is_err());
    assert_eq!(document, original);
}
