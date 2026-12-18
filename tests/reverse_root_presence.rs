use palim::{Delta, diff, patch, reverse};
use serde_json::json;

#[test]
fn a_native_root_without_an_old_document_has_no_usable_inverse() {
    let before = json!({"setting": "old"});
    let after = json!({"setting": "new"});
    let imported_add = Delta::from_value(json!([after])).unwrap();
    assert_eq!(patch(&before, &imported_add).unwrap(), after);
    let err = reverse(&imported_add).unwrap_err();
    assert!(
        err.message
            .contains("root insertion retains no previous document")
    );
    let complete = diff(&before, &after).unwrap().unwrap();
    assert_eq!(patch(&after, &reverse(&complete).unwrap()).unwrap(), before);
    let nested = Delta::from_value(json!({"a":[null]})).unwrap();
    assert_eq!(
        patch(&json!({"a":null}), &reverse(&nested).unwrap()).unwrap(),
        json!({})
    );
}
