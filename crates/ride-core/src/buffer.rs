use crate::language::Language;
use ropey::Rope;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cursor {
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchMatch {
    pub line: usize,
    pub start_col: usize,
    pub end_col: usize,
}

#[derive(Debug, Clone)]
struct UndoState {
    text: String,
    cursor: Cursor,
}

#[derive(Debug, Clone)]
pub struct TextBuffer {
    pub rope: Rope,
    pub path: Option<PathBuf>,
    pub language: Language,
    pub cursor: Cursor,
    pub selection_anchor: Option<Cursor>,
    pub dirty: bool,
    pub scroll_y: f32,
    pub scroll_x: f32,
    undo_stack: Vec<UndoState>,
    redo_stack: Vec<UndoState>,
}

impl TextBuffer {
    pub fn empty() -> Self {
        Self {
            rope: Rope::new(),
            path: None,
            language: Language::PlainText,
            cursor: Cursor::default(),
            selection_anchor: None,
            dirty: false,
            scroll_y: 0.0,
            scroll_x: 0.0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn from_text(text: &str, language: Language) -> Self {
        Self {
            rope: Rope::from_str(text),
            path: None,
            language,
            cursor: Cursor::default(),
            selection_anchor: None,
            dirty: false,
            scroll_y: 0.0,
            scroll_x: 0.0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        let content = fs::read_to_string(path).map_err(|e| e.to_string())?;
        Ok(Self {
            rope: Rope::from_str(&content),
            path: Some(path.to_path_buf()),
            language: Language::from_path(path),
            cursor: Cursor::default(),
            selection_anchor: None,
            dirty: false,
            scroll_y: 0.0,
            scroll_x: 0.0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        })
    }

    pub fn save(&mut self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Err("No file path assigned to buffer".to_string());
        };
        fs::write(path, self.rope.to_string()).map_err(|e| e.to_string())?;
        self.dirty = false;
        Ok(())
    }

    pub fn title(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("Untitled")
            .to_string()
    }

    pub fn line_count(&self) -> usize {
        self.rope.len_lines().max(1)
    }

    pub fn line_text(&self, line_idx: usize) -> String {
        if line_idx >= self.rope.len_lines() {
            return String::new();
        }
        let s = self.rope.line(line_idx).to_string();
        s.trim_end_matches(&['\n', '\r'][..]).to_string()
    }

    pub fn line_len_chars(&self, line_idx: usize) -> usize {
        if line_idx >= self.rope.len_lines() {
            return 0;
        }
        let line = self.rope.line(line_idx);
        let mut len = line.len_chars();
        while len > 0 {
            let ch = line.char(len - 1);
            if ch == '\n' || ch == '\r' {
                len -= 1;
            } else {
                break;
            }
        }
        len
    }

    fn cursor_to_char_idx(&self, cur: Cursor) -> usize {
        let line = cur.line.min(self.rope.len_lines().saturating_sub(1));
        let line_start = self.rope.line_to_char(line);
        let max_col = self.line_len_chars(line);
        line_start + cur.col.min(max_col)
    }

    fn char_idx_to_cursor(&self, idx: usize) -> Cursor {
        let clamped = idx.min(self.rope.len_chars());
        let line = self.rope.char_to_line(clamped);
        let col = clamped - self.rope.line_to_char(line);
        Cursor { line, col }
    }

    fn push_undo(&mut self) {
        if self.undo_stack.len() >= 200 {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(UndoState {
            text: self.rope.to_string(),
            cursor: self.cursor,
        });
        self.redo_stack.clear();
    }

    pub fn undo(&mut self) -> bool {
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack.push(UndoState {
                text: self.rope.to_string(),
                cursor: self.cursor,
            });
            self.rope = Rope::from_str(&prev.text);
            self.cursor = prev.cursor;
            self.selection_anchor = None;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(UndoState {
                text: self.rope.to_string(),
                cursor: self.cursor,
            });
            self.rope = Rope::from_str(&next.text);
            self.cursor = next.cursor;
            self.selection_anchor = None;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn selection_range(&self) -> Option<(Cursor, Cursor)> {
        let anchor = self.selection_anchor?;
        if anchor == self.cursor {
            return None;
        }
        if (anchor.line, anchor.col) < (self.cursor.line, self.cursor.col) {
            Some((anchor, self.cursor))
        } else {
            Some((self.cursor, anchor))
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let (start, end) = self.selection_range()?;
        let a = self.cursor_to_char_idx(start);
        let b = self.cursor_to_char_idx(end);
        Some(self.rope.slice(a..b).to_string())
    }

    fn delete_selection_no_undo(&mut self) -> bool {
        let Some((start, end)) = self.selection_range() else {
            return false;
        };
        let a = self.cursor_to_char_idx(start);
        let b = self.cursor_to_char_idx(end);
        if a < b {
            self.rope.remove(a..b);
        }
        self.cursor = start;
        self.selection_anchor = None;
        self.dirty = true;
        true
    }

    pub fn insert_str(&mut self, s: &str) {
        self.push_undo();
        self.delete_selection_no_undo();
        let idx = self.cursor_to_char_idx(self.cursor);
        self.rope.insert(idx, s);
        let new_idx = idx + s.chars().count();
        self.cursor = self.char_idx_to_cursor(new_idx);
        self.dirty = true;
    }

    pub fn insert_newline(&mut self) {
        let indent: String = self
            .line_text(self.cursor.line)
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let mut to_insert = String::from("\n");
        to_insert.push_str(&indent);
        self.insert_str(&to_insert);
    }

    pub fn insert_tab(&mut self) {
        self.insert_str("    ");
    }

    pub fn backspace(&mut self) {
        self.push_undo();
        if self.delete_selection_no_undo() {
            return;
        }
        let idx = self.cursor_to_char_idx(self.cursor);
        if idx > 0 {
            self.rope.remove(idx - 1..idx);
            self.cursor = self.char_idx_to_cursor(idx - 1);
            self.dirty = true;
        }
    }

    pub fn delete(&mut self) {
        self.push_undo();
        if self.delete_selection_no_undo() {
            return;
        }
        let idx = self.cursor_to_char_idx(self.cursor);
        if idx < self.rope.len_chars() {
            self.rope.remove(idx..idx + 1);
            self.dirty = true;
        }
    }

    pub fn select_all(&mut self) {
        self.selection_anchor = Some(Cursor { line: 0, col: 0 });
        let last_line = self.rope.len_lines().saturating_sub(1);
        self.cursor = Cursor {
            line: last_line,
            col: self.line_len_chars(last_line),
        };
    }

    fn update_selection(&mut self, extend: bool) {
        if extend {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.cursor);
            }
        } else {
            self.selection_anchor = None;
        }
    }

    pub fn move_left(&mut self, extend: bool) {
        self.update_selection(extend);
        if self.cursor.col > 0 {
            self.cursor.col -= 1;
        } else if self.cursor.line > 0 {
            self.cursor.line -= 1;
            self.cursor.col = self.line_len_chars(self.cursor.line);
        }
    }

    pub fn move_right(&mut self, extend: bool) {
        self.update_selection(extend);
        let len = self.line_len_chars(self.cursor.line);
        if self.cursor.col < len {
            self.cursor.col += 1;
        } else if self.cursor.line + 1 < self.line_count() {
            self.cursor.line += 1;
            self.cursor.col = 0;
        }
    }

    pub fn move_up(&mut self, extend: bool) {
        self.update_selection(extend);
        if self.cursor.line > 0 {
            self.cursor.line -= 1;
            self.cursor.col = self.cursor.col.min(self.line_len_chars(self.cursor.line));
        }
    }

    pub fn move_down(&mut self, extend: bool) {
        self.update_selection(extend);
        if self.cursor.line + 1 < self.line_count() {
            self.cursor.line += 1;
            self.cursor.col = self.cursor.col.min(self.line_len_chars(self.cursor.line));
        }
    }

    pub fn move_home(&mut self, extend: bool) {
        self.update_selection(extend);
        self.cursor.col = 0;
    }

    pub fn move_end(&mut self, extend: bool) {
        self.update_selection(extend);
        self.cursor.col = self.line_len_chars(self.cursor.line);
    }

    pub fn set_cursor(&mut self, line: usize, col: usize, extend: bool) {
        self.update_selection(extend);
        let max_line = self.line_count().saturating_sub(1);
        let clamped_line = line.min(max_line);
        let clamped_col = col.min(self.line_len_chars(clamped_line));
        self.cursor = Cursor {
            line: clamped_line,
            col: clamped_col,
        };
    }

    pub fn select_word_at(&mut self, line: usize, col: usize) {
        let max_line = self.line_count().saturating_sub(1);
        let l = line.min(max_line);
        let text = self.line_text(l);
        let chars: Vec<char> = text.chars().collect();
        if chars.is_empty() {
            self.set_cursor(l, 0, false);
            return;
        }
        let c = col.min(chars.len().saturating_sub(1));
        let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
        if !is_word(chars[c]) {
            self.selection_anchor = Some(Cursor { line: l, col: c });
            self.cursor = Cursor {
                line: l,
                col: (c + 1).min(chars.len()),
            };
            return;
        }
        let mut start = c;
        while start > 0 && is_word(chars[start - 1]) {
            start -= 1;
        }
        let mut end = c + 1;
        while end < chars.len() && is_word(chars[end]) {
            end += 1;
        }
        self.selection_anchor = Some(Cursor {
            line: l,
            col: start,
        });
        self.cursor = Cursor { line: l, col: end };
    }

    pub fn insert_text_smart(&mut self, s: &str) {
        if s.chars().count() == 1 {
            let ch = s.chars().next().unwrap();
            let line_str = self.line_text(self.cursor.line);
            let next_ch = line_str.chars().nth(self.cursor.col);

            // Skip over already-typed closing delimiter
            if matches!(ch, ')' | ']' | '}' | '"' | '\'') && next_ch == Some(ch) {
                self.move_right(false);
                return;
            }

            let pair = match ch {
                '(' => Some("()"),
                '[' => Some("[]"),
                '{' => Some("{}"),
                '"' => Some("\"\""),
                '\'' if self.language != Language::Rust => Some("''"),
                _ => None,
            };
            if let Some(p) = pair {
                if self.selection_range().is_none() {
                    self.insert_str(p);
                    self.move_left(false);
                    return;
                }
            }
        }
        self.insert_str(s);
    }

    pub fn toggle_line_comment(&mut self) {
        self.push_undo();
        let prefix = self.language.comment_prefix();
        let trimmed_prefix = prefix.trim_end();
        let line_idx = self.cursor.line;
        let line_str = self.line_text(line_idx);
        let leading_ws: usize = line_str
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .count();
        let rest: String = line_str.chars().skip(leading_ws).collect();
        let line_start = self.rope.line_to_char(line_idx);

        if rest.starts_with(prefix) {
            let remove_len = prefix.chars().count();
            self.rope
                .remove(line_start + leading_ws..line_start + leading_ws + remove_len);
            self.cursor.col = self.cursor.col.saturating_sub(remove_len);
        } else if rest.starts_with(trimmed_prefix) {
            let remove_len = trimmed_prefix.chars().count();
            self.rope
                .remove(line_start + leading_ws..line_start + leading_ws + remove_len);
            self.cursor.col = self.cursor.col.saturating_sub(remove_len);
        } else {
            self.rope.insert(line_start + leading_ws, prefix);
            self.cursor.col += prefix.chars().count();
        }
        self.dirty = true;
    }

    pub fn find_all(&self, query: &str) -> Vec<SearchMatch> {
        let q = query.trim();
        if q.is_empty() {
            return Vec::new();
        }
        let q_lower = q.to_lowercase();
        let q_chars = q_lower.chars().count();
        let mut results = Vec::new();

        for line_idx in 0..self.line_count() {
            let line_str = self.line_text(line_idx);
            let lower = line_str.to_lowercase();
            let mut search_from = 0;
            while let Some(pos) = lower[search_from..].find(&q_lower) {
                let byte_idx = search_from + pos;
                let start_col = lower[..byte_idx].chars().count();
                results.push(SearchMatch {
                    line: line_idx,
                    start_col,
                    end_col: start_col + q_chars,
                });
                search_from = byte_idx + q_lower.len();
                if results.len() >= 1000 {
                    return results;
                }
            }
        }
        results
    }
}
