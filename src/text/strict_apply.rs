//! Strict diff-match-patch application in UTF-16 target coordinates.
use super::parse;
use crate::Error;

pub(crate) fn apply(source: &str, text: &str, path: &str) -> Result<String, Error> {
    let patches = parse(text, path)?;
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
