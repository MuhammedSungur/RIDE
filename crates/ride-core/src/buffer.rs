use crate::language::Language;
use ropey::Rope;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cursor {
    pub line: usize,
    pub col: usize,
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
}
