use palim::{Delta, apply_json_patch, patch, reverse, unpatch};
use serde_json::json;

fn check_undo(before: &str, after: &str, wire: &str) {
    let delta = Delta::from_value(json!([wire, 0, 2])).unwrap();
    let (before, after) = (json!(before), json!(after));
    assert_eq!(patch(&before, &delta).unwrap(), after);
    assert_eq!(unpatch(&after, &delta).unwrap(), before);

    let inverse = reverse(&delta).unwrap();
    let decoded: Delta = serde_json::from_str(&serde_json::to_string(&inverse).unwrap()).unwrap();
    assert_eq!(patch(&after, &decoded).unwrap(), before);
    let standard = decoded.to_json_patch(&after).unwrap();
    assert_eq!(apply_json_patch(&after, &standard).unwrap(), before);
    assert_eq!(patch(&before, &reverse(&decoded).unwrap()).unwrap(), after);
}

#[test]
fn imported_hunks_undo_the_edited_occurrence_after_an_insertion() {
    // The second hunk records the original and target positions separately.
    // Applying its inverse at the first 'a' silently changes "ab" into "ba".
    check_undo("ab", "xaa", "@@ -0,0 +1 @@\n+x\n@@ -2 +3 @@\n-b\n+a\n");
}

#[test]
fn undo_accounts_for_two_utf16_units_removed_before_a_later_hunk() {
    check_undo(
        "🦀song",
        "sang",
        "@@ -1,2 +0,0 @@\n-%F0%9F%A6%80\n@@ -3,4 +1,4 @@\n s\n-o\n+a\n ng\n",
    );
}
