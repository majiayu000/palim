//! Strict diff-match-patch application in UTF-16 target coordinates.
use super::{TextPatch, parse};
use crate::Error;

pub(crate) fn apply(source: &str, text: &str, path: &str) -> Result<String, Error> {
    let patches = parse(text, path)?;
    if let [patch] = patches.as_slice() {
        if let Some(result) = single_hunk(source, patch, path) {
            return result;
        }
    }
    let mut result: Vec<u16> = source.encode_utf16().collect();
    // Keep the UTF-16 scratch capacity between hunks. The splice drains
    // the replacement without consuming its allocation.
    let mut old = Vec::new();
    let mut new = Vec::new();
    for patch in patches {
        old.clear();
        for (op, s) in patch.ops {
            if op != '+' {
                old.extend(s.encode_utf16());
            }
            if op != '-' {
                new.extend(s.encode_utf16());
            }
        }
        let end = patch
            .start_new
            .checked_add(old.len())
            .ok_or_else(|| Error::new(path, "text patch index overflow"))?;
        if result.get(patch.start_new..end) != Some(old.as_slice()) {
            return Err(Error::new(
                path,
                "text patch context does not match at expected position",
            ));
        }
        result.splice(patch.start_new..end, new.drain(..));
    }
    String::from_utf16(&result).map_err(|_| Error::new(path, "text patch produced invalid Unicode"))
}

// A valid Unicode scalar boundary maps an exact UTF-16 offset to UTF-8.
// ASCII prefixes need no scalar decoding; non-ASCII prefixes are walked once.
fn byte_offset(source: &str, mut units: usize) -> Option<usize> {
    if source.get(..units).is_some_and(str::is_ascii) {
        return Some(units);
    }
    for (byte, ch) in source.char_indices() {
        if units == 0 {
            return Some(byte);
        }
        units = units.checked_sub(ch.len_utf16())?;
    }
    (units == 0).then_some(source.len())
}

// In a single hunk the source need not become a mutable UTF-16 document.
// Match old/context operations directly against borrowed UTF-8, then
// allocate only the final string. Split-surrogate or out-of-range starts
// fall back to the existing algorithm, preserving its exact diagnostics.
fn single_hunk(source: &str, patch: &TextPatch, path: &str) -> Option<Result<String, Error>> {
    let start = byte_offset(source, patch.start_new)?;
    let mut suffix = &source[start..];
    let mut inserted = 0usize;
    for (op, text) in &patch.ops {
        if *op != '+' {
            let Some(rest) = suffix.strip_prefix(text) else {
                return Some(Err(Error::new(
                    path,
                    "text patch context does not match at expected position",
                )));
            };
            suffix = rest;
        }
        if *op != '-' {
            inserted = inserted.checked_add(text.len())?;
        }
    }
    let capacity = start.checked_add(inserted)?.checked_add(suffix.len())?;
    let mut result = String::with_capacity(capacity);
    result.push_str(&source[..start]);
    for (op, text) in &patch.ops {
        if *op != '-' {
            result.push_str(text);
        }
    }
    result.push_str(suffix);
    Some(Ok(result))
}
