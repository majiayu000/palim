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
fn exact_replacements_reuse_old_scalar_storage() {
    use std::fmt::Write;
    let before = "a".repeat(4096);
    let after = "b".repeat(4096);
    let mut wire = String::new();
    for index in 0..16 {
        let at = 4096 * index + 1;
        writeln!(wire, "@@ -{at},4096 +{at},4096 @@\n-{before}\n+{after}").unwrap();
    }
    let (result, bytes) = measured(&before.repeat(16), &wire, &TextPatchOptions::default());
    assert_eq!(result, after.repeat(16));
    eprintln!("requested bytes={bytes}");
    // Allow for one source-wide UTF-16 coordinate vector on either pointer width.
    let budget = 1_275_000 + 65_537 * size_of::<usize>();
    assert!(bytes < budget, "requested bytes={bytes}");
}

#[test]
fn growing_and_shrinking_exact_edits_keep_unicode_offsets() {
    let wire = "@@ -1 +1,6 @@\n-x\n+abcd🦀\n@@ -2,2 +7 @@\n-🚀\n+y\n";
    let out = apply_text_patch("Qx🚀", wire, &TextPatchOptions::default()).unwrap();
    assert_eq!(out, "Qabcd🦀y");
}
