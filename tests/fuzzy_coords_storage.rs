use palim::{TextPatchOptions, apply_text_patch};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

thread_local! {
    static COUNTS: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}

struct Measure;
#[global_allocator]
static ALLOCATOR: Measure = Measure;

fn record(align: usize, size: usize) {
    if align == std::mem::align_of::<usize>() && size >= 256 * 1024 {
        let _ = COUNTS.try_with(|count| {
            if let Some((n, bytes)) = count.get() {
                count.set(Some((n + 1, bytes + size)));
            }
        });
    }
}

unsafe impl GlobalAlloc for Measure {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(layout.align(), layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record(layout.align(), size);
        unsafe { System.realloc(ptr, layout, size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[test]
fn fuzzy_multihunk_reuses_coordinate_buffer() {
    use std::fmt::Write;
    const HUNKS: usize = 128;
    let mut wire = String::new();
    let mut source = String::new();
    let mut expected = String::new();
    // Each hunk operates on an astral character after 512 ordinary scalars.
    // The change has exactly the same UTF-16 width but different Unicode text.
    let filler = "a".repeat(512);
    let mut units = 0;
    for _ in 0..HUNKS {
        source.push_str(&filler);
        expected.push_str(&filler);
        units += 512;
        let at = units + 1;
        writeln!(wire, "@@ -{at},2 +{at},2 @@\n-🦀\n+🚀").unwrap();
        source.push('🦀');
        expected.push('🚀');
        units += 2;
    }
    COUNTS.set(Some((0, 0)));
    let applied = apply_text_patch(&source, &wire, &TextPatchOptions::default());
    let (count, bytes) = COUNTS.replace(None).unwrap();
    assert_eq!(applied.unwrap(), expected);
    eprintln!("large coordinate allocations={count}, bytes={bytes}");
    assert!(count <= 2, "coordinate allocations={count}");
}

#[test]
fn changing_utf16_coordinates_with_reused_buffer_remain_exact() {
    let options = TextPatchOptions::default();
    let wire = "@@ -1,2 +1,3 @@\n-🦀\n+hot\n@@ -4 +5,2 @@\n-a\n+🚀\n@@ -5,2 +7 @@\n-🦀\n+x\n";
    assert_eq!(
        apply_text_patch("🦀Xa🦀", wire, &options).unwrap(),
        "hotX🚀x"
    );
    // The final hunk must use rebuilt coordinate data rather than stale offsets.
    let error = apply_text_patch("🦀XaQ", wire, &options).unwrap_err();
    assert!(error.to_string().contains("text patch"));
}
