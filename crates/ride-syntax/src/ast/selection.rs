use ride_core::Language;
use tree_sitter::Tree;

use super::{SyntaxTree, TextPoint, byte_to_point, clamp_char_boundary, point_to_byte};

/// Expands a byte selection `(start_byte, end_byte)` to the next strictly enclosing AST node.
///
/// Returns `None` if the selection already covers the entire document.
pub fn expand_selection(
    source: &str,
    lang: Language,
    start_byte: usize,
    end_byte: usize,
) -> Option<(usize, usize)> {
    let st = SyntaxTree::parse(source, lang);
    st.expand_selection(start_byte, end_byte)
}

/// Shrinks a byte selection `(start_byte, end_byte)` to a strictly smaller child AST node.
///
/// Returns `None` if the selection cannot be shrunk further.
pub fn shrink_selection(
    source: &str,
    lang: Language,
    start_byte: usize,
    end_byte: usize,
) -> Option<(usize, usize)> {
    let st = SyntaxTree::parse(source, lang);
    st.shrink_selection(start_byte, end_byte)
}

/// Expands a line/column selection `(start, end)` to the next strictly enclosing AST node.
pub fn expand_selection_lines(
    source: &str,
    lang: Language,
    start: TextPoint,
    end: TextPoint,
) -> Option<(TextPoint, TextPoint)> {
    let start_b = point_to_byte(source, start);
    let end_b = point_to_byte(source, end);
    let (ns, ne) = expand_selection(source, lang, start_b, end_b)?;
    Some((byte_to_point(source, ns), byte_to_point(source, ne)))
}

/// Shrinks a line/column selection `(start, end)` to a strictly smaller child AST node.
pub fn shrink_selection_lines(
    source: &str,
    lang: Language,
    start: TextPoint,
    end: TextPoint,
) -> Option<(TextPoint, TextPoint)> {
    let start_b = point_to_byte(source, start);
    let end_b = point_to_byte(source, end);
    let (ns, ne) = shrink_selection(source, lang, start_b, end_b)?;
    Some((byte_to_point(source, ns), byte_to_point(source, ne)))
}

pub(crate) fn expand_selection_in_tree(
    tree: &Tree,
    source: &str,
    start_byte: usize,
    end_byte: usize,
) -> Option<(usize, usize)> {
    if source.is_empty() {
        return None;
    }
    let (start, end) = normalize_range(source, start_byte, end_byte);
    let root = tree.root_node();

    let mut current = root.descendant_for_byte_range(start, end)?;

    loop {
        let cs = current.start_byte();
        let ce = current.end_byte();
        if cs <= start && ce >= end && (cs < start || ce > end) {
            return Some((cs, ce));
        }
        match current.parent() {
            Some(parent) => current = parent,
            None => break,
        }
    }

    // If root itself doesn't cover leading/trailing trivia, expand to whole source.
    if start > 0 || end < source.len() {
        return Some((0, source.len()));
    }
    None
}

pub(crate) fn shrink_selection_in_tree(
    tree: &Tree,
    source: &str,
    start_byte: usize,
    end_byte: usize,
) -> Option<(usize, usize)> {
    if source.is_empty() {
        return None;
    }
    let (start, end) = normalize_range(source, start_byte, end_byte);
    if start == end {
        return None;
    }

    let root = tree.root_node();
    let mut node = root.descendant_for_byte_range(start, end)?;

    // Descend through single-child wrappers that have the exact same span as (start, end).
    loop {
        let mut best_named: Option<(usize, usize)> = None;
        let mut best_any: Option<(usize, usize)> = None;
        let mut same_span_child = None;

        let mut cursor = node.walk();
        if cursor.goto_first_child() {
            loop {
                let child = cursor.node();
                let cs = child.start_byte();
                let ce = child.end_byte();
                if cs >= start && ce <= end {
                    if cs == start && ce == end {
                        if same_span_child.is_none() || child.is_named() {
                            same_span_child = Some(child);
                        }
                    } else if ce > cs {
                        let len = ce - cs;
                        if child.is_named() {
                            if best_named.is_none_or(|(bs, be)| len > be - bs) {
                                best_named = Some((cs, ce));
                            }
                        }
                        if best_any.is_none_or(|(bs, be)| len > be - bs) {
                            best_any = Some((cs, ce));
                        }
                    }
                }
                if !cursor.goto_next_sibling() {
                    break;
                }
            }
        }

        if let Some(best) = best_named.or(best_any) {
            return Some(best);
        }
        if let Some(next) = same_span_child {
            node = next;
        } else {
            return None;
        }
    }
}

pub(crate) fn expand_selection_fallback(
    source: &str,
    start_byte: usize,
    end_byte: usize,
) -> Option<(usize, usize)> {
    if source.is_empty() {
        return None;
    }
    let (start, end) = normalize_range(source, start_byte, end_byte);

    // 1. Expand to word around cursor/selection
    let (ws, we) = enclosing_word(source, start, end);
    if ws <= start && we >= end && (ws < start || we > end) {
        return Some((ws, we));
    }

    // 2. Expand to current line (excluding trailing \n)
    let (ls, le) = enclosing_line(source, start, end);
    if ls <= start && le >= end && (ls < start || le > end) {
        return Some((ls, le));
    }

    // 3. Expand to whole document
    if start > 0 || end < source.len() {
        return Some((0, source.len()));
    }

    None
}

pub(crate) fn shrink_selection_fallback(
    source: &str,
    start_byte: usize,
    end_byte: usize,
) -> Option<(usize, usize)> {
    if source.is_empty() {
        return None;
    }
    let (start, end) = normalize_range(source, start_byte, end_byte);
    if start == end {
        return None;
    }

    let slice = &source[start..end];
    // If multi-line, shrink to the first non-empty line inside the selection
    if slice.contains('\n') {
        let mut offset = start;
        for line in slice.split('\n') {
            let trimmed = line.strip_suffix('\r').unwrap_or(line);
            if !trimmed.trim().is_empty() {
                let s = offset;
                let e = offset + trimmed.len();
                if s > start || e < end {
                    return Some((s, e));
                }
            }
            offset += line.len() + 1;
        }
    }

    // If trimmed slice is smaller, shrink to trimmed slice
    let lead = slice.len() - slice.trim_start().len();
    let trail = slice.len() - slice.trim_end().len();
    if lead > 0 || trail > 0 {
        let ns = start + lead;
        let ne = end.saturating_sub(trail);
        if ne > ns {
            return Some((ns, ne));
        }
    }

    // Otherwise shrink to first word inside the selection
    let bytes = slice.as_bytes();
    let mut i = 0;
    while i < bytes.len() && !is_word_byte(bytes[i]) {
        i += 1;
    }
    let ws = i;
    while i < bytes.len() && is_word_byte(bytes[i]) {
        i += 1;
    }
    if i > ws && (ws > 0 || i < bytes.len()) {
        return Some((start + ws, start + i));
    }

    None
}

fn normalize_range(source: &str, start_byte: usize, end_byte: usize) -> (usize, usize) {
    let a = clamp_char_boundary(source, start_byte);
    let b = clamp_char_boundary(source, end_byte);
    if a <= b { (a, b) } else { (b, a) }
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn enclosing_word(source: &str, start: usize, end: usize) -> (usize, usize) {
    let bytes = source.as_bytes();
    let mut s = start;
    let mut e = end;
    while s > 0 && is_word_byte(bytes[s - 1]) {
        s -= 1;
    }
    while e < bytes.len() && is_word_byte(bytes[e]) {
        e += 1;
    }
    (s, e)
}

fn enclosing_line(source: &str, start: usize, end: usize) -> (usize, usize) {
    let ls = source[..start].rfind('\n').map_or(0, |i| i + 1);
    let le = source[end..]
        .find('\n')
        .map_or(source.len(), |rel| end + rel);
    (ls, le)
}
