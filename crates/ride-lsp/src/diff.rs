use crate::types::{IncrementalChange, LspPosition, LspRange, TextEdit, WorkspaceEdit};
use std::collections::HashMap;
use std::path::PathBuf;

/// Computes the minimal single-range incremental change transforming `old` into `new`.
/// Returns `None` if `old == new`.
pub fn compute_incremental_change(old: &str, new: &str) -> Option<IncrementalChange> {
    if old == new {
        return None;
    }

    let mut prefix_bytes = 0usize;
    let mut start_line = 0usize;
    let mut start_col = 0usize;

    for (oc, nc) in old.chars().zip(new.chars()) {
        if oc != nc {
            break;
        }
        prefix_bytes += oc.len_utf8();
        if oc == '\n' {
            start_line += 1;
            start_col = 0;
        } else {
            start_col += 1;
        }
    }

    // Avoid splitting a CRLF sequence at the prefix boundary
    if prefix_bytes > 0 && old.as_bytes()[prefix_bytes - 1] == b'\r' {
        let old_next_lf = old.as_bytes().get(prefix_bytes) == Some(&b'\n');
        let new_next_lf = new.as_bytes().get(prefix_bytes) == Some(&b'\n');
        if old_next_lf || new_next_lf {
            prefix_bytes -= 1;
            start_col = start_col.saturating_sub(1);
        }
    }

    let old_rem = &old[prefix_bytes..];
    let new_rem = &new[prefix_bytes..];

    let mut suffix_bytes = 0usize;
    for (oc, nc) in old_rem.chars().rev().zip(new_rem.chars().rev()) {
        if oc != nc {
            break;
        }
        suffix_bytes += oc.len_utf8();
    }

    let old_changed_end = old.len() - suffix_bytes;
    let new_changed_end = new.len() - suffix_bytes;

    let mut end_line = start_line;
    let mut end_col = start_col;
    for ch in old[prefix_bytes..old_changed_end].chars() {
        if ch == '\n' {
            end_line += 1;
            end_col = 0;
        } else {
            end_col += 1;
        }
    }

    Some(IncrementalChange {
        range: LspRange {
            start: LspPosition {
                line: start_line,
                character: start_col,
            },
            end: LspPosition {
                line: end_line,
                character: end_col,
            },
        },
        text: new[prefix_bytes..new_changed_end].to_string(),
    })
}

/// Applies a slice of LSP `TextEdit`s to `original` and returns the resulting string.
pub fn apply_text_edits(original: &str, edits: &[TextEdit]) -> String {
    if edits.is_empty() {
        return original.to_string();
    }

    let mut line_starts = vec![0usize];
    for (idx, b) in original.bytes().enumerate() {
        if b == b'\n' {
            line_starts.push(idx + 1);
        }
    }

    let pos_to_byte = |pos: LspPosition| -> usize {
        let start = *line_starts.get(pos.line).unwrap_or(&original.len());
        let rest = &original[start..];
        let mut offset = 0usize;
        for (c_idx, ch) in rest.chars().enumerate() {
            if c_idx >= pos.character || ch == '\n' {
                break;
            }
            offset += ch.len_utf8();
        }
        (start + offset).min(original.len())
    };

    let mut indexed: Vec<(usize, usize, usize, &str)> = edits
        .iter()
        .enumerate()
        .map(|(idx, e)| {
            let s = pos_to_byte(e.range.start);
            let end = pos_to_byte(e.range.end).max(s);
            (s, end, idx, e.new_text.as_str())
        })
        .collect();

    // Sort from end to start so earlier byte offsets remain valid; preserve reverse order for ties.
    indexed.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| b.2.cmp(&a.2))
    });

    let mut out = original.to_string();
    for (s, e, _, rep) in indexed {
        if s <= e && e <= out.len() {
            out.replace_range(s..e, rep);
        }
    }
    out
}

/// Applies a `WorkspaceEdit` to open buffers (falling back to reading files from disk when a path
/// is not present in `open_buffers`). Returns a map of modified paths to their new full contents.
pub fn apply_workspace_edit(
    edit: &WorkspaceEdit,
    open_buffers: &HashMap<PathBuf, String>,
) -> Result<HashMap<PathBuf, String>, String> {
    let mut updated = HashMap::new();
    for (path, edits) in &edit.changes {
        let original = if let Some(buf) = open_buffers.get(path) {
            buf.clone()
        } else {
            let canon = path.canonicalize().unwrap_or_else(|_| path.clone());
            if let Some(buf) = open_buffers.get(&canon) {
                buf.clone()
            } else {
                std::fs::read_to_string(path)
                    .map_err(|e| format!("Failed to read {}: {e}", path.display()))?
            }
        };
        let new_text = apply_text_edits(&original, edits);
        updated.insert(path.clone(), new_text);
    }
    Ok(updated)
}

/// Applies a `WorkspaceEdit` directly to files on disk, returning the list of modified paths.
pub fn apply_workspace_edit_to_disk(edit: &WorkspaceEdit) -> Result<Vec<PathBuf>, String> {
    let empty = HashMap::new();
    let updated = apply_workspace_edit(edit, &empty)?;
    let mut written = Vec::with_capacity(updated.len());
    for (path, content) in updated {
        std::fs::write(&path, content)
            .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
        written.push(path);
    }
    Ok(written)
}
