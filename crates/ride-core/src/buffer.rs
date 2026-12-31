use crate::language::Language;
use ropey::Rope;
use std::fs;
use std::path::{Path, PathBuf};

use std::time::Instant;

pub const LARGE_FILE_BYTES: usize = 2 * 1024 * 1024;
pub const LARGE_FILE_LINES: usize = 50_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cursor {
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorDirection {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    WordLeft,
    WordRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LastEditKind {
    None,
    InsertWord,
    Delete,
    Other,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

impl FileEncoding {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    Crlf,
}

impl LineEnding {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::Crlf => "CRLF",
        }
    }
}

#[derive(Debug, Clone)]
pub struct TextBuffer {
    pub rope: Rope,
    pub path: Option<PathBuf>,
    pub language: Language,
    pub encoding: FileEncoding,
    pub line_ending: LineEnding,
    pub cursor: Cursor,
    pub selection_anchor: Option<Cursor>,
    pub secondary_cursors: Vec<(Cursor, Option<Cursor>)>,
    pub folded_ranges: Vec<(usize, usize)>,
    pub dirty: bool,
    pub scroll_y: f32,
    pub scroll_x: f32,
    undo_stack: Vec<UndoState>,
    redo_stack: Vec<UndoState>,
    last_edit_kind: LastEditKind,
    last_edit_time: Option<Instant>,
}

impl TextBuffer {
    pub fn empty() -> Self {
        Self {
            rope: Rope::new(),
            path: None,
            language: Language::PlainText,
            encoding: FileEncoding::Utf8,
            line_ending: LineEnding::Lf,
            cursor: Cursor::default(),
            selection_anchor: None,
            secondary_cursors: Vec::new(),
            folded_ranges: Vec::new(),
            dirty: false,
            scroll_y: 0.0,
            scroll_x: 0.0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            last_edit_kind: LastEditKind::None,
            last_edit_time: None,
        }
    }

    pub fn from_text(text: &str, language: Language) -> Self {
        let line_ending = if text.contains("\r\n") {
            LineEnding::Crlf
        } else {
            LineEnding::Lf
        };
        Self {
            rope: Rope::from_str(text),
            path: None,
            language,
            encoding: FileEncoding::Utf8,
            line_ending,
            cursor: Cursor::default(),
            selection_anchor: None,
            secondary_cursors: Vec::new(),
            folded_ranges: Vec::new(),
            dirty: false,
            scroll_y: 0.0,
            scroll_x: 0.0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            last_edit_kind: LastEditKind::None,
            last_edit_time: None,
        }
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        let raw = fs::read(path).map_err(|e| e.to_string())?;
        let (encoding, content) = decode_file_bytes(&raw);
        let line_ending = if content.contains("\r\n") {
            LineEnding::Crlf
        } else {
            LineEnding::Lf
        };
        let language = Language::from_path_and_content(path, &content);
        Ok(Self {
            rope: Rope::from_str(&content),
            path: Some(path.to_path_buf()),
            language,
            encoding,
            line_ending,
            cursor: Cursor::default(),
            selection_anchor: None,
            secondary_cursors: Vec::new(),
            folded_ranges: Vec::new(),
            dirty: false,
            scroll_y: 0.0,
            scroll_x: 0.0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            last_edit_kind: LastEditKind::None,
            last_edit_time: None,
        })
    }

    pub fn save(&mut self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Err("No file path assigned to buffer".to_string());
        };
        let text = self.rope.to_string();
        let bytes = encode_file_bytes(&text, self.encoding);
        fs::write(path, bytes).map_err(|e| e.to_string())?;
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

    pub fn byte_len(&self) -> usize {
        self.rope.len_bytes()
    }

    pub fn is_large_file(&self) -> bool {
        self.rope.len_bytes() >= LARGE_FILE_BYTES || self.line_count() >= LARGE_FILE_LINES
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
        self.push_undo_grouped(LastEditKind::Other);
    }

    /// Groups rapid consecutive typing/deleting within 650ms into a single Undo step.
    fn push_undo_grouped(&mut self, kind: LastEditKind) {
        let now = Instant::now();
        let should_merge = matches!(kind, LastEditKind::InsertWord | LastEditKind::Delete)
            && self.last_edit_kind == kind
            && self
                .last_edit_time
                .is_some_and(|t| now.duration_since(t).as_millis() < 650)
            && !self.undo_stack.is_empty();

        self.last_edit_kind = kind;
        self.last_edit_time = Some(now);
        if should_merge {
            return;
        }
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
            self.secondary_cursors.clear();
            self.last_edit_kind = LastEditKind::None;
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
            self.secondary_cursors.clear();
            self.last_edit_kind = LastEditKind::None;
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
        let is_single_word_char = s.chars().count() == 1
            && s.chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
        let kind = if is_single_word_char && self.selection_range().is_none() {
            LastEditKind::InsertWord
        } else {
            LastEditKind::Other
        };
        self.push_undo_grouped(kind);
        self.delete_selection_no_undo();
        let idx = self.cursor_to_char_idx(self.cursor);
        self.rope.insert(idx, s);
        let new_idx = idx + s.chars().count();
        self.cursor = self.char_idx_to_cursor(new_idx);
        self.dirty = true;
    }

    /// Applies a snippet/Emmet expansion in a single undo step and places the cursor cleanly.
    pub fn apply_snippet(&mut self, exp: &crate::tricks::SnippetExpansion) {
        self.push_undo();
        self.delete_selection_no_undo();
        let start_line = self.cursor.line;
        let idx = self.cursor_to_char_idx(self.cursor);
        let remove_start = idx.saturating_sub(exp.replace_chars);
        if remove_start < idx {
            self.rope.remove(remove_start..idx);
        }
        self.rope.insert(remove_start, &exp.text);
        self.cursor = Cursor {
            line: (start_line + exp.cursor_line_offset).min(self.line_count().saturating_sub(1)),
            col: exp.cursor_col,
        };
        let max_col = self.line_len_chars(self.cursor.line);
        self.cursor.col = self.cursor.col.min(max_col);
        self.selection_anchor = None;
        self.dirty = true;
    }

    /// Tries to expand a template on Enter (e.g. HTML `!` / `html:5` on an empty page). Returns true if expanded.
    pub fn try_expand_on_enter(&mut self, tab_size: usize) -> bool {
        if self.selection_range().is_some() {
            return false;
        }
        let line_str = self.line_text(self.cursor.line);
        let chars: Vec<char> = line_str.chars().collect();
        let col = self.cursor.col.min(chars.len());
        let before: String = chars[..col].iter().collect();
        let after: String = chars[col..].iter().collect();
        // Only trigger `!` boilerplate when the entire page is otherwise empty
        if before.trim() == "!" && self.rope.to_string().trim() != "!" {
            return false;
        }
        if let Some(exp) =
            crate::tricks::try_expand_on_enter(self.language, &before, &after, tab_size)
        {
            self.apply_snippet(&exp);
            return true;
        }
        false
    }

    /// Tries to expand an Emmet abbreviation or language snippet on Tab. Returns true if expanded.
    pub fn try_expand_on_tab(&mut self, tab_size: usize) -> bool {
        if self.selection_range().is_some() {
            return false;
        }
        let line_str = self.line_text(self.cursor.line);
        let chars: Vec<char> = line_str.chars().collect();
        let col = self.cursor.col.min(chars.len());
        let before: String = chars[..col].iter().collect();
        let after: String = chars[col..].iter().collect();
        if let Some(exp) = crate::tricks::try_expand_on_tab(self.language, &before, &after, tab_size)
        {
            self.apply_snippet(&exp);
            return true;
        }
        false
    }

    /// Smart auto-indent on Enter: HTML `!` boilerplate, Markdown lists, doc comments, and `{|}` / `<div>|</div>` splitting.
    pub fn insert_newline_smart(&mut self, tab_size: usize) {
        let line_str = self.line_text(self.cursor.line);
        let indent: String = line_str
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let chars: Vec<char> = line_str.chars().collect();
        let col = self.cursor.col.min(chars.len());
        let before: String = chars[..col].iter().collect();
        let after: String = chars[col..].iter().collect();

        // 1. Template expansion on Enter (e.g. HTML `!` + Enter on an empty page -> HTML5 boilerplate)
        if self.selection_range().is_none()
            && !(before.trim() == "!" && self.rope.to_string().trim() != "!")
        {
            if let Some(exp) =
                crate::tricks::try_expand_on_enter(self.language, &before, &after, tab_size)
            {
                self.apply_snippet(&exp);
                return;
            }
        }

        // 2. Markdown smart list / task / blockquote continuation (and empty-marker exit)
        if self.language == Language::Markdown && after.trim().is_empty() {
            let rest = &before[indent.len()..];
            if let Some(cont) = markdown_list_continuation(rest) {
                if cont.is_empty() {
                    // Empty bullet (e.g. `- ` or `> `) -> clear the marker instead of repeating
                    let line_idx = self.cursor.line;
                    let line_start = self.rope.line_to_char(line_idx);
                    let line_end = line_start + self.line_len_chars(line_idx);
                    self.push_undo();
                    self.rope.remove(line_start..line_end);
                    self.cursor = Cursor {
                        line: line_idx,
                        col: 0,
                    };
                    self.dirty = true;
                    return;
                }
                self.insert_str(&format!("\n{indent}{cont}"));
                return;
            }
        }

        // 3. Doc comment continuation (`/// ` / `//! ` in Rust, ` * ` in JSDoc/Javadoc)
        if after.trim().is_empty() {
            let rest = &before[indent.len()..];
            if self.language == Language::Rust {
                for prefix in ["/// ", "//! "] {
                    if rest.starts_with(prefix) && rest.len() > prefix.len() {
                        self.insert_str(&format!("\n{indent}{prefix}"));
                        return;
                    }
                }
            } else if matches!(
                self.language,
                Language::JavaScript | Language::TypeScript | Language::Java | Language::C | Language::Cpp
            ) && rest.starts_with("* ")
                && rest.len() > 2
                && !rest.ends_with("*/")
            {
                self.insert_str(&format!("\n{indent}* "));
                return;
            }
        }

        let before_trimmed = before.trim_end();
        let after_trimmed = after.trim_start();
        let extra = if self.language.uses_tabs() {
            "\t".to_string()
        } else {
            " ".repeat(tab_size.max(2))
        };

        let before_code = strip_line_comment(&before, self.language).trim_end();
        let colon_opens = self.language == Language::Python && before_code.ends_with(':');
        let shell_opens = self.language == Language::Shell
            && (before_code == "then"
                || before_code.ends_with(" then")
                || before_code.ends_with("; then")
                || before_code == "do"
                || before_code.ends_with(" do")
                || before_code.ends_with("; do")
                || before_code == "else"
                || before_code.ends_with(" in"));

        let opens_block = if matches!(self.language, Language::PlainText | Language::Markdown) {
            false
        } else {
            before_trimmed.ends_with('{')
                || before_trimmed.ends_with('(')
                || before_trimmed.ends_with('[')
                || colon_opens
                || shell_opens
        };
        let between_html_tags = self.language == Language::Html
            && before_trimmed.ends_with('>')
            && !before_trimmed.ends_with("/>")
            && after_trimmed.starts_with("</");
        let between_braces = (before_trimmed.ends_with('{') && after_trimmed.starts_with('}'))
            || (before_trimmed.ends_with('[') && after_trimmed.starts_with(']'))
            || (before_trimmed.ends_with('(') && after_trimmed.starts_with(')'))
            || between_html_tags;

        if between_braces {
            let block = format!("\n{indent}{extra}\n{indent}");
            self.insert_str(&block);
            self.cursor.line = self.cursor.line.saturating_sub(1);
            self.cursor.col = indent.chars().count() + extra.chars().count();
        } else if opens_block {
            let to_insert = format!("\n{indent}{extra}");
            self.insert_str(&to_insert);
        } else {
            let to_insert = format!("\n{indent}");
            self.insert_str(&to_insert);
        }
    }

    pub fn insert_newline(&mut self) {
        self.insert_newline_smart(4);
    }

    /// Inserts a new line directly below the current line without splitting it (Ctrl+Enter / Shift+Enter).
    pub fn insert_line_below(&mut self) {
        self.push_undo();
        self.selection_anchor = None;
        let line_idx = self.cursor.line;
        let indent: String = self
            .line_text(line_idx)
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let end_col = self.line_len_chars(line_idx);
        let idx = self.cursor_to_char_idx(Cursor {
            line: line_idx,
            col: end_col,
        });
        let mut to_insert = String::from("\n");
        to_insert.push_str(&indent);
        self.rope.insert(idx, &to_insert);
        self.cursor = Cursor {
            line: line_idx + 1,
            col: indent.chars().count(),
        };
        self.dirty = true;
    }

    /// Inserts a new line directly above the current line (Ctrl+Shift+Enter).
    pub fn insert_line_above(&mut self) {
        self.push_undo();
        self.selection_anchor = None;
        let line_idx = self.cursor.line;
        let indent: String = self
            .line_text(line_idx)
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let line_start = self.rope.line_to_char(line_idx);
        let mut to_insert = indent.clone();
        to_insert.push('\n');
        self.rope.insert(line_start, &to_insert);
        self.cursor = Cursor {
            line: line_idx,
            col: indent.chars().count(),
        };
        self.dirty = true;
    }

    pub fn insert_tab(&mut self) {
        self.insert_tab_with_size(4);
    }

    pub fn insert_tab_with_size(&mut self, tab_size: usize) {
        if self.language.uses_tabs() {
            self.insert_str("\t");
        } else {
            let spaces = " ".repeat(tab_size.max(1));
            self.insert_str(&spaces);
        }
    }

    /// Converts a character column on `line_idx` into a visual column accounting for `\t` tab stops.
    pub fn visual_col(&self, line_idx: usize, char_col: usize, tab_size: usize) -> usize {
        let ts = tab_size.max(1);
        let line = self.line_text(line_idx);
        let mut vis = 0usize;
        for (idx, ch) in line.chars().enumerate() {
            if idx >= char_col {
                break;
            }
            if ch == '\t' {
                vis += ts - (vis % ts);
            } else {
                vis += 1;
            }
        }
        vis
    }

    /// Converts a visual column (accounting for `\t` tab stops) back into a character column on `line_idx`.
    pub fn char_col_from_visual(&self, line_idx: usize, target_vis: usize, tab_size: usize) -> usize {
        let ts = tab_size.max(1);
        let line = self.line_text(line_idx);
        let mut vis = 0usize;
        for (idx, ch) in line.chars().enumerate() {
            let w = if ch == '\t' { ts - (vis % ts) } else { 1 };
            if target_vis < vis + (w + 1) / 2 {
                return idx;
            }
            vis += w;
        }
        line.chars().count()
    }

    pub fn backspace(&mut self) {
        let kind = if self.selection_range().is_some() {
            LastEditKind::Other
        } else {
            LastEditKind::Delete
        };
        self.push_undo_grouped(kind);
        if self.delete_selection_no_undo() {
            return;
        }
        let idx = self.cursor_to_char_idx(self.cursor);
        if idx > 0 {
            // Smart Pair Backspace: delete both characters when inside an empty pair `(|)`, `"|"`, etc.
            let prev = self.rope.char(idx - 1);
            let next = if idx < self.rope.len_chars() {
                Some(self.rope.char(idx))
            } else {
                None
            };
            let is_empty_pair = matches!(
                (prev, next),
                ('(', Some(')'))
                    | ('[', Some(']'))
                    | ('{', Some('}'))
                    | ('"', Some('"'))
                    | ('\'', Some('\''))
                    | ('`', Some('`'))
            );
            if is_empty_pair {
                self.rope.remove(idx - 1..idx + 1);
            } else {
                self.rope.remove(idx - 1..idx);
            }
            self.cursor = self.char_idx_to_cursor(idx - 1);
            self.dirty = true;
        }
    }

    pub fn delete(&mut self) {
        let kind = if self.selection_range().is_some() {
            LastEditKind::Other
        } else {
            LastEditKind::Delete
        };
        self.push_undo_grouped(kind);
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

    /// Smart Home: toggles between first non-whitespace column and column 0.
    pub fn move_home(&mut self, extend: bool) {
        self.update_selection(extend);
        let line = self.line_text(self.cursor.line);
        let first_non_ws = line
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .count();
        if self.cursor.col == first_non_ws || first_non_ws == line.chars().count() {
            self.cursor.col = 0;
        } else {
            self.cursor.col = first_non_ws;
        }
    }

    pub fn move_end(&mut self, extend: bool) {
        self.update_selection(extend);
        self.cursor.col = self.line_len_chars(self.cursor.line);
    }

    pub fn move_word_left(&mut self, extend: bool) {
        self.update_selection(extend);
        if self.cursor.col == 0 {
            if self.cursor.line > 0 {
                self.cursor.line -= 1;
                self.cursor.col = self.line_len_chars(self.cursor.line);
            }
            return;
        }
        let chars: Vec<char> = self.line_text(self.cursor.line).chars().collect();
        let mut c = self.cursor.col.min(chars.len());
        while c > 0 && chars[c - 1].is_whitespace() {
            c -= 1;
        }
        if c > 0 {
            let is_word = chars[c - 1].is_alphanumeric() || chars[c - 1] == '_';
            while c > 0 {
                let ch = chars[c - 1];
                let ch_word = ch.is_alphanumeric() || ch == '_';
                if ch.is_whitespace() || ch_word != is_word {
                    break;
                }
                c -= 1;
            }
        }
        self.cursor.col = c;
    }

    pub fn move_word_right(&mut self, extend: bool) {
        self.update_selection(extend);
        let chars: Vec<char> = self.line_text(self.cursor.line).chars().collect();
        let len = chars.len();
        if self.cursor.col >= len {
            if self.cursor.line + 1 < self.line_count() {
                self.cursor.line += 1;
                self.cursor.col = 0;
            }
            return;
        }
        let mut c = self.cursor.col;
        let is_word = chars[c].is_alphanumeric() || chars[c] == '_';
        if chars[c].is_whitespace() {
            while c < len && chars[c].is_whitespace() {
                c += 1;
            }
        } else {
            while c < len {
                let ch = chars[c];
                let ch_word = ch.is_alphanumeric() || ch == '_';
                if ch.is_whitespace() || ch_word != is_word {
                    break;
                }
                c += 1;
            }
            while c < len && chars[c].is_whitespace() {
                c += 1;
            }
        }
        self.cursor.col = c;
    }

    pub fn move_doc_start(&mut self, extend: bool) {
        self.update_selection(extend);
        self.cursor = Cursor { line: 0, col: 0 };
    }

    pub fn move_doc_end(&mut self, extend: bool) {
        self.update_selection(extend);
        let last = self.line_count().saturating_sub(1);
        self.cursor = Cursor {
            line: last,
            col: self.line_len_chars(last),
        };
    }

    pub fn move_page_up(&mut self, page_lines: usize, extend: bool) {
        self.update_selection(extend);
        self.cursor.line = self.cursor.line.saturating_sub(page_lines.max(1));
        self.cursor.col = self.cursor.col.min(self.line_len_chars(self.cursor.line));
    }

    pub fn move_page_down(&mut self, page_lines: usize, extend: bool) {
        self.update_selection(extend);
        let max_line = self.line_count().saturating_sub(1);
        self.cursor.line = (self.cursor.line + page_lines.max(1)).min(max_line);
        self.cursor.col = self.cursor.col.min(self.line_len_chars(self.cursor.line));
    }

    pub fn delete_word_backward(&mut self) {
        if self.selection_range().is_some() {
            self.backspace();
            return;
        }
        self.push_undo();
        let end = self.cursor;
        self.move_word_left(false);
        let start = self.cursor;
        let a = self.cursor_to_char_idx(start);
        let b = self.cursor_to_char_idx(end);
        if a < b {
            self.rope.remove(a..b);
            self.cursor = start;
            self.dirty = true;
        }
    }

    pub fn delete_word_forward(&mut self) {
        if self.selection_range().is_some() {
            self.delete();
            return;
        }
        self.push_undo();
        let start = self.cursor;
        self.move_word_right(false);
        let end = self.cursor;
        let a = self.cursor_to_char_idx(start);
        let b = self.cursor_to_char_idx(end);
        if a < b {
            self.rope.remove(a..b);
            self.cursor = start;
            self.dirty = true;
        }
    }

    pub fn copy_selection_or_line(&self) -> String {
        if let Some(sel) = self.selected_text() {
            sel
        } else {
            format!("{}\n", self.line_text(self.cursor.line))
        }
    }

    pub fn cut_selection_or_line(&mut self) -> String {
        self.push_undo();
        if let Some(sel) = self.selected_text() {
            self.delete_selection_no_undo();
            return sel;
        }
        let line_idx = self.cursor.line;
        let copied = format!("{}\n", self.line_text(line_idx));
        let start = self.rope.line_to_char(line_idx);
        let end = if line_idx + 1 < self.rope.len_lines() {
            self.rope.line_to_char(line_idx + 1)
        } else {
            self.rope.len_chars()
        };
        if start < end {
            self.rope.remove(start..end);
        }
        let max_line = self.line_count().saturating_sub(1);
        self.cursor.line = line_idx.min(max_line);
        self.cursor.col = 0;
        self.selection_anchor = None;
        self.dirty = true;
        copied
    }

    pub fn duplicate_line(&mut self) {
        self.push_undo();
        let line_idx = self.cursor.line;
        let text = self.line_text(line_idx);
        let end_col = self.line_len_chars(line_idx);
        let idx = self.cursor_to_char_idx(Cursor {
            line: line_idx,
            col: end_col,
        });
        let insert = format!("\n{text}");
        self.rope.insert(idx, &insert);
        self.cursor.line += 1;
        self.dirty = true;
    }

    pub fn move_line_up(&mut self) {
        if self.cursor.line == 0 {
            return;
        }
        self.push_undo();
        let cur = self.cursor.line;
        let prev_text = self.line_text(cur - 1);
        let cur_text = self.line_text(cur);
        let start = self.rope.line_to_char(cur - 1);
        let end = self.rope.line_to_char(cur) + self.line_len_chars(cur);
        let replacement = format!("{cur_text}\n{prev_text}");
        self.rope.remove(start..end);
        self.rope.insert(start, &replacement);
        self.cursor.line -= 1;
        self.dirty = true;
    }

    pub fn move_line_down(&mut self) {
        if self.cursor.line + 1 >= self.line_count() {
            return;
        }
        self.push_undo();
        let cur = self.cursor.line;
        let cur_text = self.line_text(cur);
        let next_text = self.line_text(cur + 1);
        let start = self.rope.line_to_char(cur);
        let end = self.rope.line_to_char(cur + 1) + self.line_len_chars(cur + 1);
        let replacement = format!("{next_text}\n{cur_text}");
        self.rope.remove(start..end);
        self.rope.insert(start, &replacement);
        self.cursor.line += 1;
        self.dirty = true;
    }

    pub fn unindent_line(&mut self, tab_size: usize) {
        let line_idx = self.cursor.line;
        let text = self.line_text(line_idx);
        let removable = text
            .chars()
            .take(tab_size.max(1))
            .take_while(|c| *c == ' ')
            .count();
        let removable = if removable == 0 && text.starts_with('\t') {
            1
        } else {
            removable
        };
        if removable > 0 {
            self.push_undo();
            let start = self.rope.line_to_char(line_idx);
            self.rope.remove(start..start + removable);
            self.cursor.col = self.cursor.col.saturating_sub(removable);
            self.dirty = true;
        }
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
        let lang = self.language;
        let is_word = |ch: char| lang.is_word_char(ch);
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
            let chars: Vec<char> = line_str.chars().collect();
            let col = self.cursor.col.min(chars.len());
            let prev_ch = col.checked_sub(1).and_then(|i| chars.get(i)).copied();
            let next_ch = chars.get(col).copied();

            // Handle triple quotes (`"""` / `'''`): when typing the 3rd quote after `""`, insert `""""` -> `"""|"""` or just `"`
            if ch == '"'
                && col >= 2
                && chars[col - 1] == '"'
                && chars[col - 2] == '"'
                && next_ch != Some('"')
            {
                self.insert_str("\"");
                return;
            }

            // Skip over already-typed closing delimiter
            if matches!(ch, ')' | ']' | '}' | '"' | '\'' | '`') && next_ch == Some(ch) {
                self.move_right(false);
                return;
            }

            let in_c_digit_sep = matches!(self.language, Language::C | Language::Cpp)
                && prev_ch.is_some_and(|c| c.is_ascii_hexdigit());
            let allow_single_quote_pair = !matches!(
                self.language,
                Language::Rust
                    | Language::PlainText
                    | Language::Markdown
                    | Language::Html
                    | Language::Json
            ) && !in_c_digit_sep
                && !is_inside_line_comment(&line_str, col, self.language);
            let allow_backtick_pair = matches!(
                self.language,
                Language::JavaScript | Language::TypeScript | Language::Go | Language::Markdown
            );

            // HTML auto-close tag when typing `>` after `<tagname ...`
            if ch == '>' && self.language == Language::Html && self.selection_range().is_none() {
                let before: String = chars[..col].iter().collect();
                if let Some(tag_name) = extract_unclosed_html_open_tag(&before) {
                    if !crate::tricks::is_void_html_tag(&tag_name) {
                        let close = format!("></{tag_name}>");
                        self.insert_str(&close);
                        let back = close.chars().count() - 1;
                        for _ in 0..back {
                            self.move_left(false);
                        }
                        return;
                    }
                }
            }

            let pair = match ch {
                '(' => Some(("(", ")")),
                '[' => Some(("[", "]")),
                '{' => Some(("{", "}")),
                '"' => Some(("\"", "\"")),
                '\'' if allow_single_quote_pair => Some(("'", "'")),
                '`' if allow_backtick_pair => Some(("`", "`")),
                _ => None,
            };
            if let Some((open_s, close_s)) = pair {
                if let Some((sel_start, sel_end)) = self.selection_range() {
                    // Auto-Surround Selection: wrap selected text in matching pair!
                    if let Some(selected) = self.selected_text() {
                        let wrapped = format!("{open_s}{selected}{close_s}");
                        self.insert_str(&wrapped);
                        if sel_start.line == sel_end.line {
                            self.selection_anchor = Some(Cursor {
                                line: sel_start.line,
                                col: sel_start.col + 1,
                            });
                            self.cursor = Cursor {
                                line: sel_end.line,
                                col: sel_end.col + 1,
                            };
                        }
                        return;
                    }
                } else {
                    let combined = format!("{open_s}{close_s}");
                    self.insert_str(&combined);
                    self.move_left(false);
                    return;
                }
            }
        }
        self.insert_str(s);
    }

    pub fn toggle_line_comment(&mut self) {
        let (prefix, suffix) = self
            .language
            .comment_delimiters_for_path(self.path.as_deref());
        if prefix.is_empty() {
            return;
        }
        self.push_undo();
        let trimmed_prefix = prefix.trim_end();
        let trimmed_suffix = suffix.trim_start();
        let line_idx = self.cursor.line;
        let line_str = self.line_text(line_idx);
        let leading_ws: usize = line_str
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .count();
        let rest: String = line_str.chars().skip(leading_ws).collect();
        let line_start = self.rope.line_to_char(line_idx);
        let line_char_len = line_str.chars().count();

        // Protect shell shebangs (`#!/usr/bin/env bash`) from being corrupted
        if self.language == Language::Shell && rest.starts_with("#!") {
            return;
        }

        if !suffix.is_empty() {
            // Block-comment languages (HTML/Markdown: <!-- ... -->, CSS: /* ... */)
            // Only uncomment if the opening comment's FIRST matching closing delimiter is at the very end.
            let is_single_wrapped_comment = rest.starts_with(trimmed_prefix)
                && rest.ends_with(trimmed_suffix)
                && rest.len() >= trimmed_prefix.len() + trimmed_suffix.len()
                && rest[trimmed_prefix.len()..]
                    .find(trimmed_suffix)
                    .is_some_and(|pos| {
                        trimmed_prefix.len() + pos + trimmed_suffix.len() == rest.len()
                    });

            if is_single_wrapped_comment {
                let rem_pre = if rest.starts_with(prefix) {
                    prefix.chars().count()
                } else {
                    trimmed_prefix.chars().count()
                };
                let rem_suf = if rest.ends_with(suffix) {
                    suffix.chars().count()
                } else {
                    trimmed_suffix.chars().count()
                };
                if line_char_len >= leading_ws + rem_pre + rem_suf {
                    let suf_start = line_start + line_char_len - rem_suf;
                    self.rope.remove(suf_start..line_start + line_char_len);
                    self.rope
                        .remove(line_start + leading_ws..line_start + leading_ws + rem_pre);
                    self.cursor.col = self.cursor.col.saturating_sub(rem_pre);
                }
            } else {
                self.rope.insert(line_start + line_char_len, suffix);
                self.rope.insert(line_start + leading_ws, prefix);
                self.cursor.col += prefix.chars().count();
            }
            self.dirty = true;
            return;
        }

        // Protect Rust doc comments (`///` and `//!`) from stripping `//` into invalid `/ `
        let is_rust_doc_comment = self.language == Language::Rust
            && (rest.starts_with("///") || rest.starts_with("//!"));

        if !is_rust_doc_comment && rest.starts_with(prefix) {
            let remove_len = prefix.chars().count();
            self.rope
                .remove(line_start + leading_ws..line_start + leading_ws + remove_len);
            self.cursor.col = self.cursor.col.saturating_sub(remove_len);
        } else if !is_rust_doc_comment && rest.starts_with(trimmed_prefix) {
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
        self.find_all_options(query, false, false)
    }

    pub fn find_all_options(
        &self,
        query: &str,
        case_sensitive: bool,
        whole_word: bool,
    ) -> Vec<SearchMatch> {
        if query.is_empty() {
            return Vec::new();
        }
        let q_chars: Vec<char> = if case_sensitive {
            query.chars().collect()
        } else {
            query.chars().flat_map(|c| c.to_lowercase()).collect()
        };
        if q_chars.is_empty() {
            return Vec::new();
        }
        let mut results = Vec::new();
        let lang = self.language;

        for line_idx in 0..self.line_count() {
            let line_str = self.line_text(line_idx);
            let orig_chars: Vec<char> = line_str.chars().collect();
            if orig_chars.is_empty() {
                continue;
            }

            // Build folded char array + mapping back to original char index (fixes Turkish İ -> i + combining dot)
            let mut folded: Vec<char> = Vec::with_capacity(orig_chars.len());
            let mut orig_idx_map: Vec<usize> = Vec::with_capacity(orig_chars.len());
            for (idx, &ch) in orig_chars.iter().enumerate() {
                if case_sensitive {
                    folded.push(ch);
                    orig_idx_map.push(idx);
                } else {
                    for lc in ch.to_lowercase() {
                        folded.push(lc);
                        orig_idx_map.push(idx);
                    }
                }
            }

            let mut i = 0usize;
            while i + q_chars.len() <= folded.len() {
                if folded[i..i + q_chars.len()] == q_chars[..] {
                    let start_col = orig_idx_map[i];
                    let end_col = orig_idx_map[i + q_chars.len() - 1] + 1;
                    let word_ok = if whole_word {
                        let left_ok = start_col == 0 || !lang.is_word_char(orig_chars[start_col - 1]);
                        let right_ok =
                            end_col >= orig_chars.len() || !lang.is_word_char(orig_chars[end_col]);
                        left_ok && right_ok
                    } else {
                        true
                    };
                    if word_ok {
                        results.push(SearchMatch {
                            line: line_idx,
                            start_col,
                            end_col,
                        });
                        if results.len() >= 50_000 {
                            return results;
                        }
                    }
                    i += q_chars.len();
                } else {
                    i += 1;
                }
            }
        }
        results
    }

    pub fn replace_match(&mut self, m: SearchMatch, replacement: &str) {
        self.push_undo();
        let a = self.cursor_to_char_idx(Cursor {
            line: m.line,
            col: m.start_col,
        });
        let b = self.cursor_to_char_idx(Cursor {
            line: m.line,
            col: m.end_col,
        });
        if a <= b && b <= self.rope.len_chars() {
            self.rope.remove(a..b);
            self.rope.insert(a, replacement);
            self.cursor = self.char_idx_to_cursor(a + replacement.chars().count());
            self.selection_anchor = None;
            self.dirty = true;
        }
    }

    pub fn replace_all(&mut self, query: &str, replacement: &str) -> usize {
        let matches = self.find_all(query);
        if matches.is_empty() {
            return 0;
        }
        self.push_undo();
        let count = matches.len();
        // Replace from bottom to top so earlier indices remain valid
        for m in matches.into_iter().rev() {
            let a = self.cursor_to_char_idx(Cursor {
                line: m.line,
                col: m.start_col,
            });
            let b = self.cursor_to_char_idx(Cursor {
                line: m.line,
                col: m.end_col,
            });
            if a <= b && b <= self.rope.len_chars() {
                self.rope.remove(a..b);
                self.rope.insert(a, replacement);
            }
        }
        self.selection_anchor = None;
        self.dirty = true;
        count
    }

    pub fn max_line_chars(&self) -> usize {
        let mut max_len = 0;
        let check_lines = self.line_count().min(2000);
        for i in 0..check_lines {
            max_len = max_len.max(self.line_len_chars(i));
        }
        max_len
    }

    /// Finds the matching bracket pair when the cursor is adjacent to (), [], or {},
    /// skipping brackets inside strings and comments.
    pub fn matching_bracket(&self) -> Option<(Cursor, Cursor)> {
        let idx = self.cursor_to_char_idx(self.cursor);
        let len = self.rope.len_chars();
        if len == 0 {
            return None;
        }
        let mut check_positions = Vec::with_capacity(2);
        if idx < len {
            check_positions.push(idx);
        }
        if idx > 0 {
            check_positions.push(idx - 1);
        }

        let max_scan = 4000usize;
        let uses_c_comments = matches!(
            self.language,
            Language::Rust
                | Language::JavaScript
                | Language::TypeScript
                | Language::C
                | Language::Cpp
                | Language::Go
                | Language::Java
                | Language::Css
        );
        let uses_hash_comments = matches!(
            self.language,
            Language::Python | Language::Shell | Language::Toml
        );
        let allow_single_quote = !matches!(
            self.language,
            Language::Rust | Language::PlainText | Language::Markdown | Language::Html | Language::Json
        );

        for pos in check_positions {
            let ch = self.rope.char(pos);
            let (target, forward) = match ch {
                '(' => (')', true),
                '[' => (']', true),
                '{' => ('}', true),
                ')' => ('(', false),
                ']' => ('[', false),
                '}' => ('{', false),
                _ => continue,
            };

            let win_start = pos.saturating_sub(max_scan);
            let win_end = (pos + max_scan).min(len);
            let slice: Vec<char> = self.rope.slice(win_start..win_end).chars().collect();
            let rel_pos = pos - win_start;

            // Build a mask of code (true) vs comment/string (false) across the scan window.
            let mut is_code = vec![true; slice.len()];
            let mut i = 0;
            while i < slice.len() {
                let c = slice[i];
                if uses_c_comments && c == '/' && i + 1 < slice.len() && slice[i + 1] == '/' {
                    while i < slice.len() && slice[i] != '\n' {
                        is_code[i] = false;
                        i += 1;
                    }
                    continue;
                }
                if uses_c_comments && c == '/' && i + 1 < slice.len() && slice[i + 1] == '*' {
                    is_code[i] = false;
                    is_code[i + 1] = false;
                    i += 2;
                    while i < slice.len() {
                        is_code[i] = false;
                        if slice[i] == '*' && i + 1 < slice.len() && slice[i + 1] == '/' {
                            is_code[i + 1] = false;
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                    continue;
                }
                if uses_hash_comments && c == '#' {
                    while i < slice.len() && slice[i] != '\n' {
                        is_code[i] = false;
                        i += 1;
                    }
                    continue;
                }
                if c == '"' || (allow_single_quote && c == '\'') || (matches!(self.language, Language::JavaScript | Language::TypeScript | Language::Go) && c == '`') {
                    let q = c;
                    is_code[i] = false;
                    i += 1;
                    let allow_escape = !(q == '`' && self.language == Language::Go);
                    while i < slice.len() {
                        is_code[i] = false;
                        if allow_escape && slice[i] == '\\' && i + 1 < slice.len() {
                            is_code[i + 1] = false;
                            i += 2;
                            continue;
                        }
                        if slice[i] == q {
                            i += 1;
                            break;
                        }
                        if q != '`' && slice[i] == '\n' {
                            break;
                        }
                        i += 1;
                    }
                    continue;
                }
                i += 1;
            }

            if !is_code[rel_pos] {
                continue;
            }

            let mut depth = 0i32;
            if forward {
                for j in rel_pos..slice.len() {
                    if !is_code[j] {
                        continue;
                    }
                    if slice[j] == ch {
                        depth += 1;
                    } else if slice[j] == target {
                        depth -= 1;
                        if depth == 0 {
                            return Some((
                                self.char_idx_to_cursor(pos),
                                self.char_idx_to_cursor(win_start + j),
                            ));
                        }
                    }
                }
            } else {
                for j in (0..=rel_pos).rev() {
                    if !is_code[j] {
                        continue;
                    }
                    if slice[j] == ch {
                        depth += 1;
                    } else if slice[j] == target {
                        depth -= 1;
                        if depth == 0 {
                            return Some((
                                self.char_idx_to_cursor(pos),
                                self.char_idx_to_cursor(win_start + j),
                            ));
                        }
                    }
                }
            }
        }
        None
    }

    // -------------------------------------------------------------------------
    // Multi-cursor support
    // -------------------------------------------------------------------------

    /// Total number of active cursors (1 primary + secondary cursors).
    pub fn cursor_count(&self) -> usize {
        1 + self.secondary_cursors.len()
    }

    /// Removes all secondary cursors, keeping only the primary cursor.
    pub fn clear_secondary_cursors(&mut self) {
        self.secondary_cursors.clear();
    }

    fn clamp_cursor(&self, cur: Cursor) -> Cursor {
        let max_line = self.line_count().saturating_sub(1);
        let line = cur.line.min(max_line);
        let col = cur.col.min(self.line_len_chars(line));
        Cursor { line, col }
    }

    fn cursor_selection_span(&self, cur: Cursor, anchor: Option<Cursor>) -> (usize, usize) {
        let a = self.cursor_to_char_idx(cur);
        match anchor {
            Some(anc) if anc != cur => {
                let b = self.cursor_to_char_idx(anc);
                if a <= b { (a, b) } else { (b, a) }
            }
            _ => (a, a),
        }
    }

    /// Clamps, sorts, and merges duplicate or overlapping cursors.
    fn normalize_cursors(&mut self) {
        self.cursor = self.clamp_cursor(self.cursor);
        if let Some(anc) = self.selection_anchor {
            let clamped = self.clamp_cursor(anc);
            self.selection_anchor = if clamped == self.cursor {
                None
            } else {
                Some(clamped)
            };
        }

        let primary_span = self.cursor_selection_span(self.cursor, self.selection_anchor);

        let raw_secondary = std::mem::take(&mut self.secondary_cursors);
        let mut cleaned: Vec<(Cursor, Option<Cursor>)> = Vec::with_capacity(raw_secondary.len());
        for (cur, anc) in raw_secondary {
            let c = self.clamp_cursor(cur);
            let a = anc.map(|x| self.clamp_cursor(x)).filter(|&x| x != c);
            let span = self.cursor_selection_span(c, a);
            if c == self.cursor || spans_overlap_or_duplicate(primary_span, span) {
                continue;
            }
            cleaned.push((c, a));
        }

        cleaned.sort_by_key(|(c, a)| {
            let (s, e) = self.cursor_selection_span(*c, *a);
            (s, e, c.line, c.col)
        });

        let mut deduped: Vec<(Cursor, Option<Cursor>)> = Vec::with_capacity(cleaned.len());
        for (c, a) in cleaned {
            let span = self.cursor_selection_span(c, a);
            if let Some(&(prev_c, prev_a)) = deduped.last() {
                let prev_span = self.cursor_selection_span(prev_c, prev_a);
                if c == prev_c || spans_overlap_or_duplicate(prev_span, span) {
                    continue;
                }
            }
            deduped.push((c, a));
        }
        self.secondary_cursors = deduped;
    }

    /// Adds a secondary cursor at `(line, col)`, clamping to buffer bounds and deduplicating.
    pub fn add_cursor_at(&mut self, line: usize, col: usize) {
        let cur = self.clamp_cursor(Cursor { line, col });
        if cur != self.cursor {
            self.secondary_cursors.push((cur, None));
            self.normalize_cursors();
        }
    }

    /// Adds a secondary cursor on the line above the topmost active cursor.
    pub fn add_cursor_above(&mut self) {
        let mut top = self.cursor;
        for &(c, _) in &self.secondary_cursors {
            if c.line < top.line {
                top = c;
            }
        }
        if top.line == 0 {
            return;
        }
        let target_line = top.line - 1;
        let col = top.col.min(self.line_len_chars(target_line));
        self.add_cursor_at(target_line, col);
    }

    /// Adds a secondary cursor on the line below the bottommost active cursor.
    pub fn add_cursor_below(&mut self) {
        let mut bottom = self.cursor;
        for &(c, _) in &self.secondary_cursors {
            if c.line > bottom.line {
                bottom = c;
            }
        }
        if bottom.line + 1 >= self.line_count() {
            return;
        }
        let target_line = bottom.line + 1;
        let col = bottom.col.min(self.line_len_chars(target_line));
        self.add_cursor_at(target_line, col);
    }

    /// VS Code-style `Ctrl+D`: if the primary cursor has no selection, selects the word under it;
    /// otherwise finds the next occurrence of the selected text and adds a secondary cursor+selection.
    pub fn add_next_occurrence(&mut self) -> bool {
        if self.selection_range().is_none() {
            let cur = self.cursor;
            self.select_word_at(cur.line, cur.col);
            return self.selection_range().is_some();
        }
        let Some(needle) = self.selected_text() else {
            return false;
        };
        if needle.is_empty() {
            return false;
        }

        // Gather existing selected spans to avoid duplicating an already-selected occurrence
        let mut existing_spans: Vec<(usize, usize)> = Vec::with_capacity(self.cursor_count());
        let primary_span = self.cursor_selection_span(self.cursor, self.selection_anchor);
        existing_spans.push(primary_span);
        let mut search_from = primary_span.1;
        for &(c, a) in &self.secondary_cursors {
            let sp = self.cursor_selection_span(c, a);
            if sp.1 > search_from {
                search_from = sp.1;
            }
            existing_spans.push(sp);
        }

        let full_text = self.rope.to_string();
        let needle_chars = needle.chars().count();

        // Convert char offset `search_from` to byte offset in `full_text`
        let search_byte = full_text
            .char_indices()
            .nth(search_from)
            .map(|(b, _)| b)
            .unwrap_or(full_text.len());

        // Search from `search_byte` to end, then wrap around from 0..search_byte
        let mut candidates: Vec<usize> = Vec::new();
        let mut pos = search_byte;
        while let Some(rel) = full_text[pos..].find(&needle) {
            candidates.push(pos + rel);
            pos += rel + needle.len();
        }
        let mut pos = 0;
        while pos < search_byte {
            if let Some(rel) = full_text[pos..search_byte].find(&needle) {
                candidates.push(pos + rel);
                pos += rel + needle.len();
            } else {
                break;
            }
        }

        for byte_start in candidates {
            let char_start = full_text[..byte_start].chars().count();
            let char_end = char_start + needle_chars;
            let span = (char_start, char_end);
            if existing_spans
                .iter()
                .any(|&ex| spans_overlap_or_duplicate(ex, span))
            {
                continue;
            }
            let start_cur = self.char_idx_to_cursor(char_start);
            let end_cur = self.char_idx_to_cursor(char_end);
            self.secondary_cursors.push((end_cur, Some(start_cur)));
            self.normalize_cursors();
            return true;
        }
        false
    }

    /// Applies an edit across all active cursors (primary + secondary), merging overlapping spans
    /// and updating all cursor offsets accurately in a single undo step.
    fn apply_multi_edits(&mut self, edits: Vec<(bool, usize, usize, &str)>) {
        if edits.is_empty() {
            return;
        }
        // Sort ascending by (start, end)
        let mut sorted = edits;
        sorted.sort_by_key(|&(_, s, e, _)| (s, e));

        // Merge overlapping spans while tracking whether the merged span owns the primary cursor
        let mut merged: Vec<(bool, usize, usize, &str)> = Vec::with_capacity(sorted.len());
        for (is_primary, s, e, text) in sorted {
            if let Some(last) = merged.last_mut() {
                if s < last.2 || (s == last.1 && e == last.2) {
                    last.0 = last.0 || is_primary;
                    last.2 = last.2.max(e);
                    continue;
                }
            }
            merged.push((is_primary, s, e, text));
        }

        // Compute final char offsets after all edits using ascending cumulative delta
        let mut final_offsets: Vec<(bool, usize)> = Vec::with_capacity(merged.len());
        let mut delta: isize = 0;
        for &(is_primary, s, e, text) in &merged {
            let ins_len = text.chars().count() as isize;
            let del_len = (e - s) as isize;
            let new_off = ((s as isize) + delta + ins_len).max(0) as usize;
            final_offsets.push((is_primary, new_off));
            delta += ins_len - del_len;
        }

        // Mutate rope in descending order so earlier char indices stay valid
        for &(_, s, e, text) in merged.iter().rev() {
            if s < e {
                self.rope.remove(s..e);
            }
            if !text.is_empty() {
                self.rope.insert(s, text);
            }
        }

        // Reconstruct primary and secondary cursors
        self.selection_anchor = None;
        self.secondary_cursors.clear();
        let mut found_primary = false;
        for (is_primary, off) in final_offsets {
            let cur = self.char_idx_to_cursor(off);
            if is_primary && !found_primary {
                self.cursor = cur;
                found_primary = true;
            } else {
                self.secondary_cursors.push((cur, None));
            }
        }
        self.dirty = true;
        self.normalize_cursors();
    }

    /// Inserts `s` at every active cursor (replacing each cursor's selection if present).
    pub fn insert_str_multi(&mut self, s: &str) {
        if self.secondary_cursors.is_empty() {
            self.insert_str(s);
            return;
        }
        self.push_undo();
        let mut edits = Vec::with_capacity(self.cursor_count());
        let (ps, pe) = self.cursor_selection_span(self.cursor, self.selection_anchor);
        edits.push((true, ps, pe, s));
        for &(c, a) in &self.secondary_cursors {
            let (cs, ce) = self.cursor_selection_span(c, a);
            edits.push((false, cs, ce, s));
        }
        self.apply_multi_edits(edits);
    }

    /// Performs backspace at every active cursor.
    pub fn backspace_multi(&mut self) {
        if self.secondary_cursors.is_empty() {
            self.backspace();
            return;
        }
        self.push_undo();
        let mut edits = Vec::with_capacity(self.cursor_count());
        let (ps, pe) = self.cursor_selection_span(self.cursor, self.selection_anchor);
        let (pds, pde) = if ps < pe {
            (ps, pe)
        } else {
            (ps.saturating_sub(1), ps)
        };
        edits.push((true, pds, pde, ""));
        for &(c, a) in &self.secondary_cursors {
            let (cs, ce) = self.cursor_selection_span(c, a);
            let (ds, de) = if cs < ce {
                (cs, ce)
            } else {
                (cs.saturating_sub(1), cs)
            };
            edits.push((false, ds, de, ""));
        }
        self.apply_multi_edits(edits);
    }

    /// Performs forward delete at every active cursor.
    pub fn delete_multi(&mut self) {
        if self.secondary_cursors.is_empty() {
            self.delete();
            return;
        }
        self.push_undo();
        let max_len = self.rope.len_chars();
        let mut edits = Vec::with_capacity(self.cursor_count());
        let (ps, pe) = self.cursor_selection_span(self.cursor, self.selection_anchor);
        let (pds, pde) = if ps < pe {
            (ps, pe)
        } else {
            (ps, (ps + 1).min(max_len))
        };
        edits.push((true, pds, pde, ""));
        for &(c, a) in &self.secondary_cursors {
            let (cs, ce) = self.cursor_selection_span(c, a);
            let (ds, de) = if cs < ce {
                (cs, ce)
            } else {
                (cs, (cs + 1).min(max_len))
            };
            edits.push((false, ds, de, ""));
        }
        self.apply_multi_edits(edits);
    }

    fn move_primary_direction(&mut self, dir: CursorDirection, extend: bool) {
        match dir {
            CursorDirection::Left => self.move_left(extend),
            CursorDirection::Right => self.move_right(extend),
            CursorDirection::Up => self.move_up(extend),
            CursorDirection::Down => self.move_down(extend),
            CursorDirection::Home => self.move_home(extend),
            CursorDirection::End => self.move_end(extend),
            CursorDirection::WordLeft => self.move_word_left(extend),
            CursorDirection::WordRight => self.move_word_right(extend),
        }
    }

    /// Moves primary and all secondary cursors in `dir`, merging any cursors that collide.
    pub fn move_cursors(&mut self, dir: CursorDirection, extend: bool) {
        self.move_primary_direction(dir, extend);
        if self.secondary_cursors.is_empty() {
            return;
        }
        let saved_primary = (self.cursor, self.selection_anchor);
        let old_secondary = std::mem::take(&mut self.secondary_cursors);
        let mut moved = Vec::with_capacity(old_secondary.len());
        for (c, a) in old_secondary {
            self.cursor = c;
            self.selection_anchor = a;
            self.move_primary_direction(dir, extend);
            moved.push((self.cursor, self.selection_anchor));
        }
        self.cursor = saved_primary.0;
        self.selection_anchor = saved_primary.1;
        self.secondary_cursors = moved;
        self.normalize_cursors();
    }

    // -------------------------------------------------------------------------
    // Code folding state
    // -------------------------------------------------------------------------

    /// Toggles folding for `(start_line, end_line)` where lines `start_line + 1..=end_line`
    /// are hidden while `start_line` stays visible. Returns `true` if now folded.
    pub fn toggle_fold(&mut self, start_line: usize, end_line: usize) -> bool {
        if let Some(pos) = self
            .folded_ranges
            .iter()
            .position(|&(s, e)| s == start_line && (e == end_line || end_line <= start_line))
        {
            self.folded_ranges.remove(pos);
            return false;
        }
        if let Some(pos) = self.folded_ranges.iter().position(|&(s, _)| s == start_line) {
            self.folded_ranges.remove(pos);
            return false;
        }
        let max_line = self.line_count().saturating_sub(1);
        let clamped_end = end_line.min(max_line);
        if start_line >= clamped_end {
            return false;
        }
        self.folded_ranges.push((start_line, clamped_end));
        self.folded_ranges.sort_unstable();
        true
    }

    /// Removes all active code folds.
    pub fn unfold_all(&mut self) {
        self.folded_ranges.clear();
    }

    /// Returns `true` if `line` is hidden inside any folded range.
    pub fn is_line_hidden(&self, line: usize) -> bool {
        self.folded_ranges
            .iter()
            .any(|&(start, end)| line > start && line <= end)
    }

    /// Returns the ordered list of all non-hidden 0-based line indices in the buffer.
    pub fn visible_lines(&self) -> Vec<usize> {
        (0..self.line_count())
            .filter(|&line| !self.is_line_hidden(line))
            .collect()
    }
}

fn spans_overlap_or_duplicate(a: (usize, usize), b: (usize, usize)) -> bool {
    if a == b {
        return true;
    }
    // Non-empty overlapping intervals
    if a.0 < a.1 && b.0 < b.1 {
        return a.0 < b.1 && b.0 < a.1;
    }
    false
}

fn decode_file_bytes(raw: &[u8]) -> (FileEncoding, String) {
    if raw.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let rest = &raw[3..];
        let s = match std::str::from_utf8(rest) {
            Ok(s) => s.to_string(),
            Err(_) => rest.iter().map(|&b| b as char).collect(),
        };
        return (FileEncoding::Utf8Bom, s);
    }
    if raw.len() >= 2 && raw[0] == 0xFF && raw[1] == 0xFE {
        let u16s: Vec<u16> = raw[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return (FileEncoding::Utf16Le, String::from_utf16_lossy(&u16s));
    }
    if raw.len() >= 2 && raw[0] == 0xFE && raw[1] == 0xFF {
        let u16s: Vec<u16> = raw[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return (FileEncoding::Utf16Be, String::from_utf16_lossy(&u16s));
    }
    match std::str::from_utf8(raw) {
        Ok(s) => (FileEncoding::Utf8, s.to_string()),
        Err(_) => (FileEncoding::Utf8, raw.iter().map(|&b| b as char).collect()),
    }
}

fn encode_file_bytes(text: &str, encoding: FileEncoding) -> Vec<u8> {
    match encoding {
        FileEncoding::Utf8 => text.as_bytes().to_vec(),
        FileEncoding::Utf8Bom => {
            let mut out = Vec::with_capacity(3 + text.len());
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            out.extend_from_slice(text.as_bytes());
            out
        }
        FileEncoding::Utf16Le => {
            let mut out = vec![0xFF, 0xFE];
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_le_bytes());
            }
            out
        }
        FileEncoding::Utf16Be => {
            let mut out = vec![0xFE, 0xFF];
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_be_bytes());
            }
            out
        }
    }
}

fn strip_line_comment(line: &str, lang: Language) -> &str {
    let prefix = match lang {
        Language::Python | Language::Shell | Language::Toml => "#",
        Language::Rust
        | Language::JavaScript
        | Language::TypeScript
        | Language::C
        | Language::Cpp
        | Language::Go
        | Language::Java => "//",
        _ => return line,
    };
    let mut in_quote: Option<char> = None;
    let mut prev_esc = false;
    let bytes = line.as_bytes();
    let pbytes = prefix.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if let Some(q) = in_quote {
            if !prev_esc && b as char == q {
                in_quote = None;
            }
            prev_esc = !prev_esc && b == b'\\';
            continue;
        }
        if b == b'"' || (b == b'\'' && lang != Language::Rust) {
            in_quote = Some(b as char);
            prev_esc = false;
            continue;
        }
        if bytes[i..].starts_with(pbytes) {
            return &line[..i];
        }
    }
    line
}

fn is_inside_line_comment(line: &str, char_col: usize, lang: Language) -> bool {
    let before: String = line.chars().take(char_col).collect();
    strip_line_comment(&before, lang).len() < before.len()
}

/// Returns the Markdown continuation prefix (`- `, `- [ ] `, `2. `, `> `), or `Some("")` if the line
/// is an empty marker that should be cleared on Enter.
fn markdown_list_continuation(rest: &str) -> Option<String> {
    for task in ["- [ ] ", "- [x] ", "- [X] "] {
        if let Some(after) = rest.strip_prefix(task) {
            return if after.trim().is_empty() {
                Some(String::new())
            } else {
                Some("- [ ] ".to_string())
            };
        }
    }
    for bullet in ["- ", "* ", "+ ", "> "] {
        if let Some(after) = rest.strip_prefix(bullet) {
            return if after.trim().is_empty() {
                Some(String::new())
            } else {
                Some(bullet.to_string())
            };
        }
    }
    // Numbered list: `1. item` -> `2. `
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() {
        if let Some(after_dot) = rest[digits.len()..].strip_prefix(". ") {
            if after_dot.trim().is_empty() {
                return Some(String::new());
            }
            if let Ok(n) = digits.parse::<usize>() {
                return Some(format!("{}. ", n + 1));
            }
        }
    }
    None
}

/// If `before` ends with an open HTML tag (`<div class="box"`), returns `Some("div")`.
fn extract_unclosed_html_open_tag(before: &str) -> Option<String> {
    if before.trim_end().ends_with('/') {
        return None;
    }
    let lt = before.rfind('<')?;
    // Ensure there isn't already a `>` after that `<`
    if before[lt + 1..].contains('>') {
        return None;
    }
    let after_lt = &before[lt + 1..];
    if after_lt.starts_with('/') || after_lt.starts_with('!') || after_lt.starts_with('?') {
        return None;
    }
    let tag: String = after_lt
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ':')
        .collect();
    if tag.is_empty() || !tag.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    Some(tag)
}
