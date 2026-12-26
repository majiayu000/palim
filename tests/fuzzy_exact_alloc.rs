use palim::{TextPatchOptions, apply_text_patch};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

thread_local! {
    static BYTES: Cell<Option<usize>> = const { Cell::new(None) };
}

struct Measure;
#[global_allocator]
static ALLOCATOR: Measure = Measure;

unsafe impl GlobalAlloc for Measure {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = BYTES.try_with(|count| {
            if let Some(bytes) = count.get() {
                count.set(Some(bytes + layout.size()));
            }
        });
        unsafe { System.alloc(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let _ = BYTES.try_with(|count| {
            if let Some(bytes) = count.get() {
                count.set(Some(bytes + size));
            }
        });
        unsafe { System.realloc(ptr, layout, size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn measured(source: &str, wire: &str, options: &TextPatchOptions) -> (String, usize) {
    BYTES.set(Some(0));
    let result = apply_text_patch(source, wire, options);
    let bytes = BYTES.replace(None).unwrap();
    (result.unwrap(), bytes)
}

#[test]
fn exact_fuzzy_hunks_skip_alignment_workspace() {
    // Unicode context spans 131,072 scalar values (and includes astral units).
    let head = "ab🦀c".repeat(16_384);
    let tail = "文de🚀".repeat(16_384);
    let units = head.encode_utf16().count() + tail.encode_utf16().count() + 1;
    let wire = format!("@@ -1,{units} +1,{units} @@\n {head}\n-x\n+y\n {tail}\n");
    let source = format!("{head}x{tail}");
    let expected = format!("{head}y{tail}");
    let options = TextPatchOptions::default();
    let (out, exact_bytes) = measured(&source, &wire, &options);
    assert_eq!(out, expected);
    let (out, shifted_bytes) = measured(&format!("Q🦀{source}"), &wire, &options);
    assert_eq!(out, format!("Q🦀{expected}"));
    eprintln!("exact allocated={exact_bytes}; shifted allocated={shifted_bytes}");
    assert!(exact_bytes < 8 * 1024 * 1024, "exact: {exact_bytes}");
    assert!(shifted_bytes < 10 * 1024 * 1024, "shifted: {shifted_bytes}");
}

#[test]
fn exact_and_approximate_hunks_keep_utf16_offset_and_retained_context() {
    let options = TextPatchOptions::default();
    // A relocated exact Unicode hunk grows by one UTF-16 unit. The next
    // exact hunk must use the same target offset and displacement as before.
    let wire = "@@ -1,2 +1,3 @@\n-🦀\n+hot\n@@ -4 +5 @@\n-a\n+b\n";
    assert_eq!(apply_text_patch("Z🦀Xa", wire, &options).unwrap(), "ZhotXb");
    // A mismatched context character remains in place during approximate
    // matching, unlike the exact path's substitution of known equal context.
    let wire = "@@ -1,3 +1,3 @@\n A\n-x\n+y\n B\n";
    assert_eq!(apply_text_patch("AxC", wire, &options).unwrap(), "AyC");
}
