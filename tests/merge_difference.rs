use palim::{diff_merge_patch, merge_patch};
use serde_json::{Value, json};

#[test]
fn representable_edits_include_replacements_deletions_and_empty_objects() {
    let before = json!({"": {"a/b": {"~": null, "remove": true}}, "雪": [1], "new": false});
    let after = json!({"": {"a/b": {"~": null, "": {"nested": true}}}, "雪": [null, 2], "new": {}});
    let patch = diff_merge_patch(&before, &after).unwrap();
    assert_eq!(
        patch,
        json!({"": {"a/b": {"remove": null, "": {"nested": true}}}, "雪": [null, 2], "new": {}})
    );
    assert_eq!(merge_patch(&before, &patch).unwrap(), after);
    assert_eq!(diff_merge_patch(&after, &Value::Null).unwrap(), Value::Null);
}

#[test]
fn null_assignment_errors_keep_empty_and_escaped_pointer_tokens() {
    for (before, after, path) in [
        (json!({}), json!({"":null}), "/"),
        (json!({"":1}), json!({"":{"":null}}), "//"),
        (
            json!({}),
            json!({"雪":{"a/b":{"~x":{"":null}}}}),
            "/雪/a~1b/~0x/",
        ),
        (
            json!({"~0/":{"": {"x":1}}}),
            json!({"~0/":{"": {"x":null}}}),
            "/~00~1//x",
        ),
        (json!({"a":null}), json!({"a":null,"b":null,"c":null}), "/b"),
    ] {
        let error = diff_merge_patch(&before, &after).unwrap_err();
        assert_eq!(error.path, path);
        assert_eq!(
            error.message,
            "RFC 7396 cannot assign null to an object member; null means deletion"
        );
    }
}
