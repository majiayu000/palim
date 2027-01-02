use palim::{Delta, patch, reverse};
use serde_json::json;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct Counter;
thread_local! { static COST: Cell<Option<(usize, usize, usize)>> = const { Cell::new(None) }; }
#[global_allocator]
static ALLOCATOR: Counter = Counter;

fn record(bytes: usize, alignment: usize) {
    let _ = COST.try_with(|c| {
        if let Some((calls, total, utf16)) = c.get() {
            c.set(Some((
                calls + 1,
                total + bytes,
                utf16 + usize::from(alignment == 2 && bytes >= 64 * 1024),
            )));
        }
    });
}
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(layout.size(), layout.align());
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record(size, layout.align());
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[test]
fn strict_single_hunk_avoids_full_utf16_workspace() {
    let mut costs = Vec::new();
    for prefix in [
        String::new(),
        "a".repeat(16),
        "界😀".repeat(4),
        "a".repeat(131072),
        "界😀".repeat(32768),
    ] {
        let offset = prefix.encode_utf16().count();
        let tail = "tail".repeat(if prefix.len() >= 64 * 1024 { 32768 } else { 2 });
        let source = json!(format!("{prefix}old{tail}"));
        let expected = json!(format!("{prefix}new!{tail}"));
        // Imported header's old offset differs, strict application uses target coordinates.
        let delta = Delta::from_value(json!([
            format!("@@ -1,3 +{},4 @@\n-old\n+new!\n", offset + 1),
            0,
            2
        ]))
        .unwrap();
        COST.set(Some((0, 0, 0)));
        let result = patch(&source, &delta).unwrap();
        let (requests, bytes, utf16) = COST.replace(None).unwrap();
        assert_eq!(result, expected);
        assert_eq!(patch(&result, &reverse(&delta).unwrap()).unwrap(), source);
        println!(
            "prefix={} output={} requests={requests} bytes={bytes} large_utf16={utf16}",
            prefix.len(),
            result.as_str().unwrap().len()
        );
        costs.push((utf16, bytes, result.as_str().unwrap().len()));
    }
    for (utf16, bytes, len) in costs {
        assert_eq!(utf16, 0);
        assert!(bytes < len + 4096);
    }
}

#[test]
fn strict_single_hunk_coordinate_and_context_controls() {
    // Use actual native API and preserve original error diagnostics.
    let controls = [
        ("abc", "@@ -0,0 +1,1 @@\n+x\n", Some("xabc"), None),
        ("abc", "@@ -3,0 +3,1 @@\n+x\n", Some("abxc"), None),
        ("abc", "@@ -3,0 +4,1 @@\n+x\n", Some("abcx"), None),
        ("😀abc", "@@ -3,1 +3,2 @@\n-a\n+xy\n", Some("😀xybc"), None),
        (
            "界😀abc",
            "@@ -4,1 +4,1 @@\n-a\n+é\n",
            Some("界😀ébc"),
            None,
        ),
        ("😀abc", "@@ -1,2 +0,0 @@\n-😀\n", Some("abc"), None),
        ("abc", "@@ -1,3 +1,3 @@\n abc\n", Some("abc"), None),
        ("😀", "@@ -1,0 +1,0 @@\n", Some("😀"), None),
        (
            "😀",
            "@@ -1,0 +2,1 @@\n+x\n",
            None,
            Some("text patch produced invalid Unicode"),
        ),
        (
            "😀",
            "@@ -2 +2 @@\n-a\n+b\n",
            None,
            Some("text patch context does not match at expected position"),
        ),
        (
            "abc",
            "@@ -1 +4 @@\n-z\n+x\n",
            None,
            Some("text patch context does not match at expected position"),
        ),
        (
            "abc",
            "@@ -1 +2 @@\n-z\n+x\n",
            None,
            Some("text patch context does not match at expected position"),
        ),
        (
            "😀a",
            "@@ -1,2 +1,3 @@\n-😀\n+hot\n@@ -4 +4 @@\n-a\n+b\n",
            Some("hotb"),
            None,
        ),
    ];
    for (source, wire, expected, error) in controls {
        let delta = Delta::from_value(json!([wire, 0, 2])).unwrap();
        let result = patch(&json!(source), &delta);
        match (result, expected, error) {
            (Ok(actual), Some(expected), None) => {
                assert_eq!(actual, json!(expected));
                println!("ok {source:?} -> {actual}");
            }
            (Err(actual), None, Some(expected)) => {
                assert_eq!(actual.message, expected);
                assert_eq!(actual.path, "");
                println!("error {source:?} -> {}", actual.message);
            }
            (actual, _, _) => panic!("unexpected {wire:?}: {actual:?}"),
        }
    }
}

#[test]
fn strict_single_hunk_matches_utf16_reference_for_all_short_offsets() {
    use percent_encoding::{CONTROLS, utf8_percent_encode};
    fn coord(start: usize, length: usize) -> String {
        if length == 0 {
            format!("{start},0")
        } else {
            format!("{},{length}", start + 1)
        }
    }
    let mut count = 0;
    for source in ["", "abc", "😀a", "界e\u{301}😀", "a\r\n\0界"] {
        let original: Vec<u16> = source.encode_utf16().collect();
        for start in 0..=original.len() + 1 {
            for old in ["", "a", "😀", "界", "e\u{301}", "\r\n", "\0"] {
                let old_units: Vec<_> = old.encode_utf16().collect();
                let end = start + old_units.len();
                for new in ["", "x", "😀", "界\n"] {
                    let new_units: Vec<_> = new.encode_utf16().collect();
                    let wire = format!(
                        "@@ -{} +{} @@\n-{}\n+{}\n",
                        coord(start, old_units.len()),
                        coord(start, new_units.len()),
                        utf8_percent_encode(old, CONTROLS),
                        utf8_percent_encode(new, CONTROLS)
                    );
                    let expected = if original.get(start..end) == Some(old_units.as_slice()) {
                        let mut expected = original.clone();
                        expected.splice(start..end, new_units);
                        String::from_utf16(&expected)
                            .map_err(|_| "text patch produced invalid Unicode")
                    } else {
                        Err("text patch context does not match at expected position")
                    };
                    let delta = Delta::from_value(json!({"a/b~": [wire, 0, 2]})).unwrap();
                    let actual = patch(&json!({"a/b~":source}), &delta);
                    match (actual, expected) {
                        (Ok(value), Ok(expected)) => assert_eq!(value, json!({"a/b~":expected})),
                        (Err(error), Err(expected)) => {
                            assert_eq!(error.path, "/a~1b~0");
                            assert_eq!(error.message, expected);
                        }
                        (actual, expected) => {
                            panic!("source={source:?} wire={wire:?}: {actual:?} != {expected:?}")
                        }
                    }
                    count += 1;
                }
            }
        }
    }
    println!("exact UTF-16 reference controls: {count}");
}
