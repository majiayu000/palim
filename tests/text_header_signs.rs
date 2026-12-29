use palim::{Delta, TextPatchOptions, apply_text_patch};
use serde_json::json;

#[test]
fn text_header_numbers_do_not_accept_a_leading_plus() {
    let options = TextPatchOptions::default();
    for header in [
        "@@ -+1 +1 @@",
        "@@ -1 ++1 @@",
        "@@ -1,+1 +1 @@",
        "@@ -1 +1,+1 @@",
    ] {
        let text = format!("{header}\n-a\n+b\n");
        assert!(Delta::from_value(json!([text, 0, 2])).is_err(), "{header}");
        assert!(apply_text_patch("a", &text, &options).is_err(), "{header}");
    }
    for header in ["@@ -1 +1 @@", "@@ -01,01 +01,01 @@"] {
        let text = format!("{header}\n-a\n+b\n");
        assert!(Delta::from_value(json!([text, 0, 2])).is_ok(), "{header}");
        assert_eq!(apply_text_patch("a", &text, &options).unwrap(), "b");
    }
}
