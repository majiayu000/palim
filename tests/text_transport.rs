use palim::{Delta, apply_json_patch, patch, unpatch};
use serde_json::json;

#[test]
fn transport_crlf_is_distinct_from_escaped_text_breaks() {
    // The leading emoji occupies two UTF-16 units. %0D and %0A belong
    // to the payload, while physical CRLF belongs to the patch transport.
    let old = json!("🧩a\r\n尾");
    let new = json!("🧩b\r\n尾");
    let lf = "@@ -3,3 +3,3 @@\n-a\n+b\n %0D%0A\n";
    for wire in [
        lf.to_string(),
        lf.replace('\n', "\r\n"),
        lf.replace('\n', "\r\n").trim_end_matches("\r\n").to_owned(),
    ] {
        let delta = Delta::from_value(json!([wire, 0, 2])).unwrap();
        assert_eq!(patch(&old, &delta).unwrap(), new);
        assert_eq!(unpatch(&new, &delta).unwrap(), old);
        let rfc = delta.to_json_patch(&old).unwrap();
        assert_eq!(apply_json_patch(&old, &rfc).unwrap(), new);
    }
}
#[test]
fn mixed_line_endings_work_across_hunks_without_relaxing_edit_lengths() {
    let text = "@@ -1 +1 @@\r\n-a\r\n+A\r\n@@ -4 +4 @@\n-d\n+D\n";
    let delta = Delta::from_value(json!([text, 0, 2])).unwrap();
    assert_eq!(patch(&json!("abcd"), &delta).unwrap(), json!("AbcD"));
    assert_eq!(unpatch(&json!("AbcD"), &delta).unwrap(), json!("abcd"));
    assert!(Delta::from_value(json!(["@@ -1 +1 @@\r\n-a\r\n+AB\r\n", 0, 2])).is_err());
}

#[test]
fn lf_header_preserves_literal_trailing_carriage_returns() {
    for wire in [
        "@@ -0,0 +1 @@\n+\r\n",
        "@@ -0,0 +1 @@\r\n+\r\r\n",
        "@@ -0,0 +1 @@\r\n+\r",
    ] {
        let delta = Delta::from_value(json!([wire, 0, 2])).unwrap();
        assert_eq!(patch(&json!(""), &delta).unwrap(), json!("\r"));
        assert_eq!(unpatch(&json!("\r"), &delta).unwrap(), json!(""));
    }
}

#[test]
fn imported_long_raw_lines_and_mixed_uri_escapes_roundtrip() {
    let raw_ascii = "plain + ! / ? ~".repeat(4096);
    let raw_unicode = "é中😀".repeat(4096);
    let cases = [
        (raw_ascii, "raw ASCII replacement".to_owned()),
        (raw_unicode, "raw Unicode replacement 🚀".to_owned()),
        (
            "raw %2f % é\r\n😀".to_owned(),
            "raw %2f % é\r\n😀".to_owned(),
        ),
    ];
    for (index, (old, new)) in cases.into_iter().enumerate() {
        let (old_wire, new_wire) = if index == 2 {
            let mixed = "raw %2f %25 %C3%A9%0D%0A😀".to_owned();
            (mixed.clone(), mixed)
        } else {
            (old.clone(), new.clone())
        };
        let wire = format!(
            "@@ -1,{} +1,{} @@\n-{old_wire}\n+{new_wire}\n",
            old.encode_utf16().count(),
            new.encode_utf16().count(),
        );
        let old = json!(old);
        let new = json!(new);
        let delta = Delta::from_value(json!([wire, 0, 2])).unwrap();
        assert_eq!(patch(&old, &delta).unwrap(), new);
        assert_eq!(unpatch(&new, &delta).unwrap(), old);
        let rfc = delta.to_json_patch(&old).unwrap();
        assert_eq!(apply_json_patch(&old, &rfc).unwrap(), new);
    }
    for invalid in ["%", "%xz", "%C3"] {
        assert!(Delta::from_value(json!([format!("@@ -0,0 +1 @@\n+{invalid}\n"), 0, 2])).is_err());
    }
}
