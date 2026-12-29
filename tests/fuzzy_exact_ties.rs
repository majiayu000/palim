use palim::{TextPatchOptions, apply_text_patch};

#[test]
fn fuzzy_exact_ties_choose_the_earlier_utf16_start() {
    let opts = TextPatchOptions {
        max_distance: 1,
        max_error_ratio: 0.0,
    };
    for (source, wire, expected) in [
        ("🦀🦀", "@@ -2,2 +2 @@\n-🦀\n+X\n", "X🦀"),
        ("🦀🦀🦀", "@@ -2,4 +2 @@\n-🦀🦀\n+X\n", "X🦀"),
        ("🦀🦀", "@@ -3,2 +3 @@\n-🦀\n+X\n", "🦀X"),
    ] {
        assert_eq!(apply_text_patch(source, wire, &opts).unwrap(), expected);
    }
}
