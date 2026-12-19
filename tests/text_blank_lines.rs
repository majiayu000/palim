use palim::{Delta, ForwardDelta, TextPatchOptions, apply_text_patch, patch, unpatch};
use serde_json::json;

fn check_import(wire: &str, before: &str, after: &str) {
    let delta = Delta::from_value(json!([wire, 0, 2])).unwrap();
    assert_eq!(patch(&json!(before), &delta).unwrap(), json!(after));
    assert_eq!(unpatch(&json!(after), &delta).unwrap(), json!(before));
    let forward = ForwardDelta::from_value(json!([wire, 0, 2])).unwrap();
    assert_eq!(forward.patch(&json!(before)).unwrap(), json!(after));
    assert_eq!(
        apply_text_patch(before, wire, &TextPatchOptions::default()).unwrap(),
        after
    );
}

#[test]
fn a_copied_patch_can_end_with_an_extra_newline() {
    check_import("@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n\n", "abc", "aBc");
}

#[test]
fn blank_separators_do_not_consume_hunks_or_encoded_newlines() {
    let text = "@@ -1 +1 @@\n-a\n+A\n\n@@ -3,2 +3,2 @@\n-c\n+C\n %0A\n";
    for wire in [text.to_string(), text.replace('\n', "\r\n")] {
        check_import(&wire, "abc\n", "AbC\n");
    }
}

#[test]
fn ignore_only_empty_lines_not_bad_operations_or_lengths() {
    for invalid in [
        "\n",
        "@@ -1 +1 @@\n\n",
        "@@ -1 +1 @@\n-a\n\n!b\n",
        "@@ -1 +1 @@\n-a\n\n+bb\n",
    ] {
        assert!(Delta::from_value(json!([invalid, 0, 2])).is_err());
        assert!(apply_text_patch("a", invalid, &TextPatchOptions::default()).is_err());
    }
}
