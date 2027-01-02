//! UTF-16 coordinates and UTF-8 URI text, as used by JavaScript diff-match-patch.
use crate::Error;
use imara_diff::{Algorithm, Diff, Hunk, InternedInput, Interner};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use std::fmt::Write;

mod fuzzy_apply;
mod strict_apply;
pub(crate) use fuzzy_apply::apply_fuzzy;
pub(crate) use strict_apply::apply;

const ENCODE: &AsciiSet = &CONTROLS
    .add(b'"')
    .add(b'<')
    .add(b'>')
    .add(b'`')
    .add(b'{')
    .add(b'}')
    .add(b'%')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'|');

#[derive(Clone)]
pub(crate) struct TextPatch {
    start_old: usize,
    start_new: usize,
    len_old: usize,
    len_new: usize,
    ops: Vec<(char, String)>,
}

fn len(text: &str) -> usize {
    if text.is_ascii() {
        return text.len();
    }
    if text.len() < 32 {
        return text.encode_utf16().count();
    }
    // Valid UTF-8 has one scalar per non-continuation byte, plus one extra
    // UTF-16 unit per four-byte leading byte. Classify eight byte lanes at a
    // time, independently of native endianness, without decoding each scalar.
    const HIGH: u64 = 0x8080_8080_8080_8080;
    const SECOND: u64 = 0x4040_4040_4040_4040;
    let mut chunks = text.as_bytes().chunks_exact(8);
    let mut count = 0usize;
    for chunk in chunks.by_ref() {
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(chunk);
        let word = u64::from_ne_bytes(bytes);
        let continuation = word & !((word & SECOND) << 1) & HIGH;
        let astral = word & (word << 1) & (word << 2) & (word << 3) & HIGH;
        count += 8 - continuation.count_ones() as usize + astral.count_ones() as usize;
    }
    for byte in chunks.remainder() {
        count += usize::from(byte & 0xC0 != 0x80) + usize::from(*byte >= 0xF0);
    }
    count
}

fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    let mut matched = 0;
    // Slice equality uses the standard library's optimized byte comparison.
    // The scalar tail sees at most one mismatching or partial block.
    for (a, b) in a.chunks_exact(256).zip(b.chunks_exact(256)) {
        if a != b {
            break;
        }
        matched += 256;
    }
    matched
        + a[matched..]
            .iter()
            .zip(&b[matched..])
            .take_while(|(a, b)| a == b)
            .count()
}

fn common_suffix(a: &[u8], b: &[u8]) -> usize {
    let mut matched = 0;
    for (a, b) in a.rchunks_exact(256).zip(b.rchunks_exact(256)) {
        if a != b {
            break;
        }
        matched += 256;
    }
    matched
        + a[..a.len() - matched]
            .iter()
            .rev()
            .zip(b[..b.len() - matched].iter().rev())
            .take_while(|(a, b)| a == b)
            .count()
}
fn write_coord(result: &mut String, start: usize, length: usize) {
    match length {
        0 => write!(result, "{start},0"),
        1 => write!(result, "{}", start + 1),
        _ => write!(result, "{},{}", start + 1, length),
    }
    .expect("formatting into a String cannot fail");
}
fn write_header(
    result: &mut String,
    start_old: usize,
    len_old: usize,
    start_new: usize,
    len_new: usize,
) {
    result.push_str("@@ -");
    write_coord(result, start_old, len_old);
    result.push_str(" +");
    write_coord(result, start_new, len_new);
    result.push_str(" @@\n");
}

fn write_op(result: &mut String, op: char, text: &str) {
    result.push(op);
    result.extend(utf8_percent_encode(text, ENCODE));
    result.push('\n');
}

fn render(patches: &[TextPatch]) -> String {
    let mut result = String::new();
    for patch in patches {
        write_header(
            &mut result,
            patch.start_old,
            patch.len_old,
            patch.start_new,
            patch.len_new,
        );
        for (op, text) in &patch.ops {
            write_op(&mut result, *op, text);
        }
    }
    result
}
fn parse_coord(coord: &str, path: &str) -> Result<(usize, usize), Error> {
    let (start, count) = coord
        .split_once(',')
        .map_or((coord, None), |(s, c)| (s, Some(c)));
    // Rust accepts a leading plus on unsigned integers; DMP headers do not.
    if start.starts_with('+') || count.is_some_and(|s| s.starts_with('+')) {
        return Err(Error::new(path, "invalid text patch coordinate"));
    }
    let start = start
        .parse::<usize>()
        .map_err(|_| Error::new(path, "invalid text patch coordinate"))?;
    let count = count.map_or(Ok(1), |s| {
        s.parse::<usize>()
            .map_err(|_| Error::new(path, "invalid text patch length"))
    })?;
    if count == 0 {
        Ok((start, 0))
    } else {
        Ok((
            start
                .checked_sub(1)
                .ok_or_else(|| Error::new(path, "text patch coordinate must start at one"))?,
            count,
        ))
    }
}

fn decode_uri(encoded: &str, path: &str) -> Result<String, Error> {
    let bytes = encoded.as_bytes();
    // An operation without percent escapes is already valid UTF-8.
    // Copy the complete line instead of decoding it one byte at a time.
    if !bytes.contains(&b'%') {
        return Ok(encoded.to_owned());
    }
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            decoded.push(bytes[i]);
            i += 1;
            continue;
        }
        let digits = bytes
            .get(i + 1..i + 3)
            .filter(|digits| digits.iter().all(u8::is_ascii_hexdigit))
            .ok_or_else(|| Error::new(path, "invalid URI escape in text patch"))?;
        let hex = |b: u8| {
            if b.is_ascii_digit() {
                b - b'0'
            } else {
                b.to_ascii_lowercase() - b'a' + 10
            }
        };
        let byte = hex(digits[0]) * 16 + hex(digits[1]);
        // JavaScript decodeURI preserves escapes for URI syntax, including their
        // original hex case. decodeURIComponent would have different semantics.
        if b";/?:@&=+$,#".contains(&byte) {
            decoded.extend_from_slice(&bytes[i..i + 3]);
        } else {
            decoded.push(byte);
        }
        i += 3;
    }
    String::from_utf8(decoded).map_err(|_| Error::new(path, "text patch is not valid Unicode"))
}

pub(crate) fn parse(text: &str, path: &str) -> Result<Vec<TextPatch>, Error> {
    let mut result = Vec::new();
    let mut lines = text.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        // Infer framing from each header. A CR just before LF in an LF
        // hunk can be literal data, so str::lines() would lose payload.
        let delimiter = if line.ends_with("\r\n") { "\r\n" } else { "\n" };
        let header = line
            .strip_suffix(delimiter)
            .unwrap_or(line)
            .strip_prefix("@@ -")
            .and_then(|s| s.strip_suffix(" @@"))
            .ok_or_else(|| Error::new(path, "invalid text patch header"))?;
        let (old, new) = header
            .split_once(" +")
            .ok_or_else(|| Error::new(path, "invalid text patch header"))?;
        let (start_old, len_old) = parse_coord(old, path)?;
        let (start_new, len_new) = parse_coord(new, path)?;
        let mut patch = TextPatch {
            start_old,
            start_new,
            len_old,
            len_new,
            ops: Vec::new(),
        };
        let (mut actual_old, mut actual_new) = (0usize, 0usize);
        while let Some(line) = lines.next_if(|line| !line.starts_with("@@ ")) {
            let line = line
                .strip_suffix(delimiter)
                .or_else(|| line.strip_suffix('\n'))
                .unwrap_or(line);
            let Some(op) = line.chars().next() else {
                if !patch.ops.is_empty() {
                    continue; // DMP permits empty separators after operations.
                }
                return Err(Error::new(path, "empty text patch operation"));
            };
            if !matches!(op, ' ' | '+' | '-') {
                return Err(Error::new(path, "invalid text patch operation"));
            }
            let value = decode_uri(&line[1..], path)?;
            let length = len(&value);
            if op != '+' {
                actual_old = actual_old
                    .checked_add(length)
                    .ok_or_else(|| Error::new(path, "text patch length overflow"))?;
            }
            if op != '-' {
                actual_new = actual_new
                    .checked_add(length)
                    .ok_or_else(|| Error::new(path, "text patch length overflow"))?;
            }
            patch.ops.push((op, value));
        }
        // @dmsnell/diff-match-patch 1.1.0 repairs surrogate boundaries after
        // counting context. Its two declared lengths can therefore share an
        // offset. The edit length must still agree; operations define context.
        if actual_new as i128 - actual_old as i128 != len_new as i128 - len_old as i128 {
            return Err(Error::new(
                path,
                "text patch header length does not match operations",
            ));
        }
        patch.len_old = actual_old;
        patch.len_new = actual_new;
        start_old
            .checked_add(len_old.max(actual_old))
            .and_then(|_| start_new.checked_add(len_new.max(actual_new)))
            .ok_or_else(|| Error::new(path, "text patch coordinate overflow"))?;
        result.push(patch);
    }
    Ok(result)
}

// Bound character-level work: imara-diff 0.2's Myers preprocessing repeatedly
// scans common tokens on a small alphabet. Larger replacements may be coarser,
// but still describe the exact edit without a timeout or a partial result.
const MAX_DIFF_TOKENS: usize = 4096;

fn character_hunks(a: &[char], b: &[char]) -> Vec<Hunk> {
    let head = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let a = &a[head..a.len() - tail];
    let b = &b[head..b.len() - tail];
    if a.is_empty() && b.is_empty() {
        return Vec::new();
    }
    if a.is_empty() || b.is_empty() || a.len() + b.len() > MAX_DIFF_TOKENS {
        return vec![Hunk {
            before: head as u32..(head + a.len()) as u32,
            after: head as u32..(head + b.len()) as u32,
        }];
    }
    let mut interner = Interner::new(a.len() + b.len());
    let before = a.iter().map(|c| interner.intern(*c)).collect();
    let after = b.iter().map(|c| interner.intern(*c)).collect();
    let input = InternedInput {
        before,
        after,
        interner,
    };
    Diff::compute(Algorithm::Histogram, &input)
        .hunks()
        .map(|h| Hunk {
            before: h.before.start + head as u32..h.before.end + head as u32,
            after: h.after.start + head as u32..h.after.end + head as u32,
        })
        .collect()
}

fn line_boundaries(text: &str, group: usize) -> Vec<usize> {
    let mut boundaries = vec![0];
    let mut lines = 0;
    let mut newline_at = |byte| {
        lines += 1;
        if lines == group {
            boundaries.push(byte + 1);
            lines = 0;
        }
    };
    const LOW: u64 = 0x7f7f_7f7f_7f7f_7f7f;
    const HIGH: u64 = 0x8080_8080_8080_8080;
    let mut chunks = text.as_bytes().chunks_exact(8);
    for (block, chunk) in chunks.by_ref().enumerate() {
        let mut bytes = [0; 8];
        bytes.copy_from_slice(chunk);
        let different = u64::from_le_bytes(bytes) ^ 0x0a0a_0a0a_0a0a_0a0a;
        // Each low-seven-bit lane adds at most 254, so no carry reaches
        // its neighbor. Only exact zero lanes retain a high bit.
        let mut newlines = !((different & LOW).wrapping_add(LOW) | different | LOW) & HIGH;
        while newlines != 0 {
            newline_at(block * 8 + newlines.trailing_zeros() as usize / 8);
            newlines &= newlines - 1;
        }
    }
    let remainder_start = text.len() - chunks.remainder().len();
    for (byte, value) in chunks.remainder().iter().enumerate() {
        if *value == b'\n' {
            newline_at(remainder_start + byte);
        }
    }
    if boundaries.last() != Some(&text.len()) {
        boundaries.push(text.len());
    }
    boundaries
}

fn text_hunks(a: &[char], b: &[char], old: &str, new: &str) -> Vec<Hunk> {
    if a.len() + b.len() <= MAX_DIFF_TOKENS {
        return character_hunks(a, b);
    }
    // As in DMP's line mode, find unchanged lines before refining changes into
    // character edits. Group very large line counts to bound the token diff,
    // including documents containing only a few repeated lines.
    let lines = a.iter().chain(b).filter(|c| **c == '\n').count() + 2;
    // Rounding the two documents separately can add one token to their sum.
    let group = lines.div_ceil(MAX_DIFF_TOKENS - 1);
    let before_lines = line_boundaries(old, group);
    let after_lines = line_boundaries(new, group);
    let mut interner = Interner::new(before_lines.len() + after_lines.len());
    let before = before_lines
        .windows(2)
        .map(|w| interner.intern(&old[w[0]..w[1]]))
        .collect();
    let after = after_lines
        .windows(2)
        .map(|w| interner.intern(&new[w[0]..w[1]]))
        .collect();
    let input = InternedInput {
        before,
        after,
        interner,
    };
    let mut before_byte = 0;
    let mut after_byte = 0;
    let mut before_chars = 0;
    let mut after_chars = 0;
    Diff::compute(Algorithm::Histogram, &input)
        .hunks()
        .flat_map(|h| {
            // Line hunks are ordered and disjoint in both documents. Count
            // character offsets only when refining a changed line range.
            let start_byte_a = before_lines[h.before.start as usize];
            let end_byte_a = before_lines[h.before.end as usize];
            before_chars += old[before_byte..start_byte_a].chars().count();
            let start_a = before_chars;
            before_chars += old[start_byte_a..end_byte_a].chars().count();
            before_byte = end_byte_a;
            let start_byte_b = after_lines[h.after.start as usize];
            let end_byte_b = after_lines[h.after.end as usize];
            after_chars += new[after_byte..start_byte_b].chars().count();
            let start_b = after_chars;
            after_chars += new[start_byte_b..end_byte_b].chars().count();
            after_byte = end_byte_b;
            character_hunks(&a[start_a..before_chars], &b[start_b..after_chars])
                .into_iter()
                .map(move |h| Hunk {
                    before: h.before.start + start_a as u32..h.before.end + start_a as u32,
                    after: h.after.start + start_b as u32..h.after.end + start_b as u32,
                })
        })
        .collect()
}

pub(crate) fn diff(old: &str, new: &str, path: &str) -> Result<String, Error> {
    // Trim on borrowed UTF-8 first: sparse long-text edits should not allocate
    // character vectors and UTF-16 prefix sums for the unchanged document.
    let mut head = common_prefix(old.as_bytes(), new.as_bytes());
    while !old.is_char_boundary(head) || !new.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = common_suffix(&old.as_bytes()[head..], &new.as_bytes()[head..]);
    while !old.is_char_boundary(old.len() - tail) || !new.is_char_boundary(new.len() - tail) {
        tail -= 1;
    }
    let window_start = old[..head]
        .char_indices()
        .rev()
        .nth(3)
        .map_or(0, |(i, _)| i);
    let context_end = old[old.len() - tail..]
        .char_indices()
        .nth(4)
        .map_or(tail, |(i, _)| i);
    let changed_old = &old[head..old.len() - tail];
    let changed_new = &new[head..new.len() - tail];
    let old_window = &old[window_start..old.len() - tail + context_end];
    let new_window = &new[window_start..new.len() - tail + context_end];
    if changed_old.is_empty() != changed_new.is_empty() {
        // A trimmed pure insertion or deletion has exactly one hunk. The
        // maximal common prefix/suffix and four-scalar context are already
        // borrowed UTF-8 slices; avoid building char arrays, line matches
        // and owned operation payloads just to render those slices again.
        // The sequence limit counts scalars, not bytes. A smaller byte
        // count proves the bound; otherwise count scalars exactly.
        let limit = i32::MAX as usize;
        if old_window
            .len()
            .checked_add(new_window.len())
            .is_none_or(|n| n >= limit)
            && old_window
                .chars()
                .count()
                .checked_add(new_window.chars().count())
                .is_none_or(|n| n >= limit)
        {
            return Err(Error::new(path, "text exceeds sequence index capacity"));
        }
        let mut result = String::new();
        let offset = len(&old[..window_start]);
        write_header(
            &mut result,
            offset,
            len(old_window),
            offset,
            len(new_window),
        );
        for (op, text) in [
            (' ', &old[window_start..head]),
            ('-', changed_old),
            ('+', changed_new),
            (' ', &old[old.len() - tail..old.len() - tail + context_end]),
        ] {
            if !text.is_empty() {
                write_op(&mut result, op, text);
            }
        }
        return Ok(result);
    }
    let a: Vec<char> = old_window.chars().collect();
    let b: Vec<char> = new_window.chars().collect();
    if a.len()
        .checked_add(b.len())
        .is_none_or(|n| n >= i32::MAX as usize)
    {
        return Err(Error::new(path, "text exceeds sequence index capacity"));
    }
    // Sparse edits in long strings should not intern the unchanged prefix/tail.
    let head = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let changed_a = &a[head..a.len() - tail];
    let changed_b = &b[head..b.len() - tail];
    let hunks: Vec<_> = text_hunks(changed_a, changed_b, changed_old, changed_new)
        .into_iter()
        .map(|mut h| {
            h.before.start += head as u32;
            h.before.end += head as u32;
            h.after.start += head as u32;
            h.after.end += head as u32;
            h
        })
        .collect();
    let mut result = Vec::new();
    let mut i = 0;
    // Measure the unchanged document prefix once; then count target coordinates
    // only as far as each header needs. ASCII prefixes require no UTF-16 decoding.
    let prefix = &old[..window_start];
    let mut offset = len(prefix);
    let mut coordinate_cursor = 0;
    while i < hunks.len() {
        let first = &hunks[i];
        let start_a = (first.before.start as usize).saturating_sub(4);
        let start_b = (first.after.start as usize).saturating_sub(4);
        let mut cursor_a = start_a;
        let mut cursor_b;
        let mut ops: Vec<(char, String)> = Vec::new();
        loop {
            let h = &hunks[i];
            let old_start = h.before.start as usize;
            let new_start = h.after.start as usize;
            if cursor_a < old_start {
                ops.push((' ', a[cursor_a..old_start].iter().collect()));
            }
            if old_start < h.before.end as usize {
                ops.push(('-', a[old_start..h.before.end as usize].iter().collect()));
            }
            if new_start < h.after.end as usize {
                ops.push(('+', b[new_start..h.after.end as usize].iter().collect()));
            }
            cursor_a = h.before.end as usize;
            cursor_b = h.after.end as usize;
            i += 1;
            if i == hunks.len() || hunks[i].before.start as usize - cursor_a > 8 {
                break;
            }
        }
        let tail = 4.min(a.len() - cursor_a).min(b.len() - cursor_b);
        if tail > 0 {
            ops.push((' ', a[cursor_a..cursor_a + tail].iter().collect()));
        }
        let len_old = ops
            .iter()
            .filter(|(op, _)| *op != '+')
            .map(|(_, s)| len(s))
            .sum();
        let len_new = ops
            .iter()
            .filter(|(op, _)| *op != '-')
            .map(|(_, s)| len(s))
            .sum();
        // Hunks are ordered in target coordinates. Count only the next header's
        // UTF-16 prefix instead of materializing a coordinate for every character.
        offset += b[coordinate_cursor..start_b]
            .iter()
            .map(|c| c.len_utf16())
            .sum::<usize>();
        coordinate_cursor = start_b;
        // Earlier patches have already been applied: both headers use the target prefix.
        result.push(TextPatch {
            start_old: offset,
            start_new: offset,
            len_old,
            len_new,
            ops,
        });
    }
    Ok(render(&result))
}

pub(crate) fn reverse(text: &str, path: &str) -> Result<String, Error> {
    let mut patches = parse(text, path)?;
    patches.reverse();
    for patch in &mut patches {
        // Undoing later hunks first restores each edit at its applied target
        // offset, not necessarily the source offset in an imported header.
        patch.start_old = patch.start_new;
        std::mem::swap(&mut patch.len_old, &mut patch.len_new);
        for (op, _) in &mut patch.ops {
            *op = match *op {
                '+' => '-',
                '-' => '+',
                other => other,
            };
        }
    }
    Ok(render(&patches))
}

#[cfg(test)]
mod tests {
    use super::line_boundaries;

    #[test]
    fn newline_words_match_character_boundaries() {
        let check = |text: &str| {
            for group in [1, 2, 3, 7, 8, 9, 12] {
                let mut expected = vec![0];
                let mut lines = 0;
                for (byte, character) in text.char_indices() {
                    if character == '\n' {
                        lines += 1;
                        if lines == group {
                            expected.push(byte + 1);
                            lines = 0;
                        }
                    }
                }
                if expected.last() != Some(&text.len()) {
                    expected.push(text.len());
                }
                assert_eq!(line_boundaries(text, group), expected);
            }
        };
        // LF next to VT catches the false neighboring zero lane produced
        // by the usual subtract-one mask when a borrow crosses bytes.
        for lane in 0..8 {
            for value in 0..=127 {
                let mut bytes = [b'\n'; 8];
                bytes[lane] = value;
                check(std::str::from_utf8(&bytes).unwrap());
            }
        }
        for prefix in 0..8 {
            for suffix in 0..8 {
                check(&format!(
                    "{}🦀界\n\u{b}\n\0e\u{301}\r\n🚀\n\n{}",
                    "x".repeat(prefix),
                    "y".repeat(suffix)
                ));
            }
            check(&"x".repeat(prefix));
            check(&"\n".repeat(prefix));
        }
    }
}
