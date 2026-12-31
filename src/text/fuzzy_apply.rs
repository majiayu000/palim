//! Bounded fuzzy text application in UTF-16 coordinates.
use super::{TextPatch, len, parse};
use crate::Error;
use imara_diff::{Algorithm, Diff, InternedInput, Interner};

// Locate a short Unicode anchor in a bounded UTF-16 window. Semi-global edit
// distance permits an insertion/deletion/substitution in the context while
// retaining the start and end of the actual substring. Only two rows are kept.
fn anchor_match(
    source: &[char],
    coords: &[usize],
    anchor: &[char],
    expected: i128,
    options: &crate::TextPatchOptions,
) -> Option<(usize, usize)> {
    let distance = options.max_distance as i128;
    let low = expected.saturating_sub(distance).max(0);
    let high = expected.saturating_add(distance);
    if high < 0 || low > *coords.last()? as i128 {
        return None;
    }
    let first = coords.partition_point(|p| (*p as i128) < low);
    let last = coords
        .partition_point(|p| (*p as i128) <= high)
        .saturating_sub(1);
    if first > last {
        return None;
    }
    if let Ok(expected) = usize::try_from(expected) {
        if let Ok(at) = coords.binary_search(&expected) {
            if source.get(at..at.saturating_add(anchor.len())) == Some(anchor) {
                return Some((at, at + anchor.len()));
            }
        }
    }
    let budget = (anchor.len() as f64 * options.max_error_ratio).floor() as usize;
    let end = last
        .saturating_add(anchor.len())
        .saturating_add(budget)
        .min(source.len());
    let window = &source[first..end];
    let invalid = anchor.len() + 1;
    let mut previous: Vec<_> = (0..=window.len())
        .map(|j| if first + j <= last { 0 } else { invalid })
        .collect();
    let mut origins: Vec<_> = (first..=end).collect();
    let mut current = vec![invalid; window.len() + 1];
    let mut next_origins = vec![first; window.len() + 1];
    let rank =
        |cost: usize, start: usize| (cost, (coords[start] as i128 - expected).unsigned_abs());
    for (i, a) in anchor.iter().enumerate() {
        current[0] = i + 1;
        next_origins[0] = first;
        for (j, b) in window.iter().enumerate() {
            let candidates = [
                (previous[j] + usize::from(a != b), origins[j]),
                (previous[j + 1] + 1, origins[j + 1]),
                (current[j] + 1, next_origins[j]),
            ];
            let &(cost, origin) = candidates
                .iter()
                .min_by_key(|(cost, start)| rank(*cost, *start))?;
            current[j + 1] = cost.min(invalid);
            next_origins[j + 1] = origin;
        }
        std::mem::swap(&mut previous, &mut current);
        std::mem::swap(&mut origins, &mut next_origins);
    }
    let mut best: Option<(f64, usize, u128, usize, usize, usize)> = None;
    for (j, errors) in previous.into_iter().enumerate() {
        let start = origins[j];
        let displacement = (coords[start] as i128 - expected).unsigned_abs();
        if errors > budget || displacement > options.max_distance as u128 || start > first + j {
            continue;
        }
        let score = errors as f64 / anchor.len().max(1) as f64
            + displacement as f64 / (options.max_distance as f64 + 1.0);
        // A trailing substitution and deletion can have the same edit cost.
        // Prefer the span closest to the expected size, rather than a shorter
        // match that leaves the substituted character outside the replacement.
        let end = first + j;
        let length_gap = (end - start).abs_diff(anchor.len());
        let candidate = (score, errors, displacement, length_gap, start, end);
        if best.as_ref().is_none_or(|old| candidate < *old) {
            best = Some(candidate);
        }
    }
    best.map(|(_, _, _, _, start, end)| (start, end))
}

// Map boundaries of the expected old fragment into the nearby actual fragment.
// Unchanged runs remain exact; changed runs are mapped monotonically so extra
// baseline context is preserved rather than replaced by the patch's old text.
fn alignment(old: &[char], actual: &[char]) -> (Vec<usize>, usize) {
    let mut interner = Interner::new(old.len() + actual.len());
    let before = old.iter().map(|c| interner.intern(*c)).collect();
    let after = actual.iter().map(|c| interner.intern(*c)).collect();
    let input = InternedInput {
        before,
        after,
        interner,
    };
    let differences = Diff::compute(Algorithm::Histogram, &input);
    let mut map = vec![0usize; old.len() + 1];
    let (mut before, mut after, mut errors) = (0usize, 0usize, 0usize);
    for hunk in differences.hunks() {
        let start = hunk.before.start as usize;
        for (i, mapped) in map.iter_mut().enumerate().take(start + 1).skip(before) {
            *mapped = after + i - before;
        }
        let old_count = hunk.before.len();
        let new_count = hunk.after.len();
        let new_start = hunk.after.start as usize;
        for (i, mapped) in map
            .iter_mut()
            .enumerate()
            .take(hunk.before.end as usize)
            .skip(start)
        {
            *mapped = new_start + (i - start).min(new_count);
        }
        before = hunk.before.end as usize;
        after = hunk.after.end as usize;
        map[before] = after;
        errors += old_count.max(new_count);
    }
    for (i, mapped) in map.iter_mut().enumerate().skip(before) {
        *mapped = after + i - before;
    }
    (map, errors)
}

// Prefer the complete context when it still exists. The two bounded searches
// include overlapping occurrences on either side of the expected position.
fn exact_fuzzy_match(
    source: &[char],
    coords: &[usize],
    old: &[char],
    expected: i128,
    distance: usize,
) -> Option<(usize, usize)> {
    if old.is_empty() {
        return None;
    }
    if let Ok(expected) = usize::try_from(expected) {
        if let Ok(at) = coords.binary_search(&expected) {
            if source.get(at..at.saturating_add(old.len())) == Some(old) {
                return Some((at, at + old.len()));
            }
        }
    }
    let low = expected.saturating_sub(distance as i128).max(0);
    let high = expected.saturating_add(distance as i128);
    let first = coords.partition_point(|p| (*p as i128) < low);
    let last = coords
        .partition_point(|p| (*p as i128) <= high)
        .checked_sub(1)?;
    if first > last || first > source.len() {
        return None;
    }
    let middle = coords
        .partition_point(|p| (*p as i128) < expected)
        .clamp(first, last);
    let wanted: String = old.iter().collect();
    // Keep the candidate at middle on the right. If the expected UTF-16
    // offset bisects a scalar, including middle on the left can mask an
    // equally close earlier occurrence (including an overlapping one).
    let left: String = source[first..middle.saturating_add(old.len() - 1).min(source.len())]
        .iter()
        .collect();
    let right: String = source[middle..last.saturating_add(old.len()).min(source.len())]
        .iter()
        .collect();
    let left = left
        .rfind(&wanted)
        .map(|at| first + left[..at].chars().count());
    let right = right
        .find(&wanted)
        .map(|at| middle + right[..at].chars().count());
    [left, right]
        .into_iter()
        .flatten()
        .filter(|at| *at >= first && *at <= last)
        .min_by_key(|at| ((coords[*at] as i128 - expected).unsigned_abs(), *at))
        .map(|at| (at, at + old.len()))
}

// Match edited text with a small Unicode-safe context. Overlapping hunks can
// retain context from an earlier state that no longer occurs in the baseline.
fn trim_fuzzy_context(patch: &mut TextPatch) {
    if let Some((' ', text)) = patch.ops.first_mut() {
        let mut units = 0;
        let at = text
            .char_indices()
            .rev()
            .take_while(|(_, c)| {
                units += c.len_utf16();
                units <= 4
            })
            .last()
            .map_or(text.len(), |(at, _)| at);
        let removed = len(&text[..at]);
        *text = text[at..].to_owned();
        patch.start_old += removed;
        patch.start_new += removed;
        patch.len_old -= removed;
        patch.len_new -= removed;
    }
    if let Some((' ', text)) = patch.ops.last_mut() {
        let mut units = 0;
        let at = text
            .char_indices()
            .take_while(|(_, c)| {
                units += c.len_utf16();
                units <= 4
            })
            .last()
            .map_or(0, |(at, c)| at + c.len_utf8());
        let removed = len(&text[at..]);
        text.truncate(at);
        patch.len_old -= removed;
        patch.len_new -= removed;
    }
}

/// Bounded fuzzy application, intentionally distinct from DMP's match scoring.
/// Protocol coordinates and displacement bounds use UTF-16; edits and matching
/// operate on Unicode scalars. Complete exact context takes priority. For long
/// hunks without an exact match, nonzero-error matching retains at most four
/// UTF-16 units of surrounding context per side, then checks the retained
/// fragment's error ratio. A failed hunk discards the private result.
pub(crate) fn apply_fuzzy(
    source: &str,
    text: &str,
    path: &str,
    options: &crate::TextPatchOptions,
) -> Result<String, Error> {
    let mut patches = parse(text, path)?.into_iter().peekable();
    let mut result: Vec<char> = source.chars().collect();
    let mut offset = 0i128;
    // Rebuild UTF-16 offsets after each edit, retaining the workspace across
    // hunks rather than allocating a source-sized buffer for each one.
    let mut coords = Vec::new();
    while let Some(mut patch) = patches.next() {
        coords.clear();
        coords.reserve_exact(result.len() + 1);
        coords.push(0usize);
        for c in &result {
            coords.push(coords.last().copied().unwrap_or(0) + c.len_utf16());
        }
        let mut old: Vec<char> = patch
            .ops
            .iter()
            .filter(|(op, _)| *op != '+')
            .flat_map(|(_, s)| s.chars())
            .collect();
        let mut expected = patch.start_new as i128 + offset;
        let exact = exact_fuzzy_match(&result, &coords, &old, expected, options.max_distance);
        if exact.is_none() && patch.len_old > 32 && options.max_error_ratio > 0.0 {
            trim_fuzzy_context(&mut patch);
            old = patch
                .ops
                .iter()
                .filter(|(op, _)| *op != '+')
                .flat_map(|(_, s)| s.chars())
                .collect();
            expected = patch.start_new as i128 + offset;
        }
        let (start, end) = if let Some(found) = exact {
            found
        } else if old.is_empty() {
            let at = usize::try_from(expected)
                .ok()
                .and_then(|p| coords.binary_search(&p).ok())
                .ok_or_else(|| {
                    Error::new(
                        path,
                        "text insertion position does not match a Unicode boundary",
                    )
                })?;
            (at, at)
        } else if old.len() <= 32 {
            anchor_match(&result, &coords, &old, expected, options).ok_or_else(|| {
                Error::new(path, "text patch context not found within fuzzy bounds")
            })?
        } else {
            let (start, head_end) = anchor_match(&result, &coords, &old[..32], expected, options)
                .ok_or_else(|| {
                Error::new(
                    path,
                    "text patch leading context not found within fuzzy bounds",
                )
            })?;
            let tail = &old[old.len() - 32..];
            let tail_units: usize = tail.iter().map(|c| c.len_utf16()).sum();
            let expected_tail = coords[start] as i128 + patch.len_old as i128 - tail_units as i128;
            let (_, end) = anchor_match(&result, &coords, tail, expected_tail, options)
                .filter(|(_, end)| *end >= head_end)
                .ok_or_else(|| {
                    Error::new(
                        path,
                        "text patch trailing context not found within fuzzy bounds",
                    )
                })?;
            (start, end)
        };
        let actual = &result[start..end];
        // Keep the same sequence length boundary for both paths.
        if old
            .len()
            .checked_add(actual.len())
            .is_none_or(|n| n >= i32::MAX as usize)
        {
            return Err(Error::new(path, "text exceeds sequence index capacity"));
        }
        let replacement = if exact.is_some() {
            // A complete match (including a relocated match) already establishes
            // that every old scalar is identical. Avoid constructing a diff
            // interner, token arrays and an identity alignment for it.
            // The matched scalars are no longer needed. Reuse their buffer
            // for the replacement, growing only if the new hunk needs it.
            let mut replacement = old;
            replacement.clear();
            replacement.reserve_exact(patch.len_new);
            for (op, value) in patch.ops {
                if op != '-' {
                    replacement.extend(value.chars());
                }
            }
            replacement
        } else {
            let (map, errors) = alignment(&old, actual);
            if errors as f64 > old.len().max(1) as f64 * options.max_error_ratio {
                return Err(Error::new(path, "text patch exceeds max_error_ratio"));
            }
            let mut replacement = Vec::new();
            let (mut old_cursor, mut actual_cursor) = (0usize, 0usize);
            for (op, value) in patch.ops {
                let at = map[old_cursor];
                replacement.extend_from_slice(&actual[actual_cursor..at]);
                actual_cursor = at;
                if op == '+' {
                    replacement.extend(value.chars());
                    continue;
                }
                old_cursor += value.chars().count();
                let end = map[old_cursor];
                if op == ' ' {
                    replacement.extend_from_slice(&actual[actual_cursor..end]);
                }
                actual_cursor = end;
            }
            replacement.extend_from_slice(&actual[actual_cursor..]);
            replacement
        };
        offset = coords[start] as i128 - patch.start_new as i128;
        // Local edits retained in the replacement context can shift a later,
        // non-overlapping hunk. Track the end displacement in UTF-16 for
        // that case; backward/overlapping hunks keep the start displacement.
        if patches
            .peek()
            .is_some_and(|next| next.start_new >= patch.start_new + patch.len_new)
        {
            let replacement_len: usize = replacement.iter().map(|c| c.len_utf16()).sum();
            offset += replacement_len as i128 - patch.len_new as i128;
        }
        result.splice(start..end, replacement);
    }
    Ok(result.into_iter().collect())
}
