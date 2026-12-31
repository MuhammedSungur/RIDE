use portable_pty::{CommandBuilder, MasterPty, NativePtySystem, PtySize, PtySystem};
use ride_core::Color;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

const DEFAULT_ROWS: u16 = 12;
const DEFAULT_COLS: u16 = 100;
const DEFAULT_SCROLLBACK_LEN: usize = 1000;
const MAX_HISTORY_LINES: usize = 10_000;

#[derive(Debug, Clone)]
pub struct TermSpan {
    pub start_col: usize,
    pub char_len: usize,
    pub text: String,
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    pub bold: bool,
}

#[derive(Debug, Clone)]
pub struct TermSnapshot {
    pub rows: Vec<Vec<TermSpan>>,
    pub cursor_row: usize,
    pub cursor_col: usize,
    pub hide_cursor: bool,
}

/// Configuration profile for spawning a terminal session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalProfile {
    pub name: String,
    pub shell: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
}

#[allow(dead_code)]
impl TerminalProfile {
    /// Creates a profile using the user's default `$SHELL` (falling back to `/bin/bash`).
    pub fn default_shell(cwd: impl Into<PathBuf>) -> Self {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".to_string());
        let name = Path::new(&shell)
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Terminal")
            .to_string();
        Self {
            name,
            shell,
            args: Vec::new(),
            env: vec![
                ("TERM".to_string(), "xterm-256color".to_string()),
                ("COLORTERM".to_string(), "truecolor".to_string()),
            ],
            cwd: cwd.into(),
        }
    }

    pub fn new(
        name: impl Into<String>,
        shell: impl Into<String>,
        cwd: impl Into<PathBuf>,
    ) -> Self {
        Self {
            name: name.into(),
            shell: shell.into(),
            args: Vec::new(),
            env: vec![
                ("TERM".to_string(), "xterm-256color".to_string()),
                ("COLORTERM".to_string(), "truecolor".to_string()),
            ],
            cwd: cwd.into(),
        }
    }

    pub fn with_args(mut self, args: Vec<String>) -> Self {
        self.args = args;
        self
    }

    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        let key = key.into();
        let value = value.into();
        if let Some(existing) = self.env.iter_mut().find(|(k, _)| k == &key) {
            existing.1 = value;
        } else {
            self.env.push((key, value));
        }
        self
    }
}

/// A search match within the terminal scrollback and visible buffer.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSearchMatch {
    /// 0-based line index from the oldest scrollback line.
    pub row: usize,
    /// 0-based character column where the match starts.
    pub col: usize,
    /// Length of the matched query in characters.
    pub len: usize,
    /// Full trimmed text of the matching line.
    pub line_text: String,
}

struct TerminalState {
    parser: vt100::Parser,
    history: VecDeque<String>,
    max_vt_scrollback: usize,
    max_history: usize,
}

impl TerminalState {
    fn new(rows: u16, cols: u16, scrollback_len: usize) -> Self {
        Self {
            parser: vt100::Parser::new(rows, cols, scrollback_len),
            history: VecDeque::new(),
            max_vt_scrollback: scrollback_len,
            max_history: MAX_HISTORY_LINES.max(scrollback_len),
        }
    }

    fn process_bytes(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let (rows_n, cols_n) = self.parser.screen().size();
        let rows_usize = rows_n as usize;
        let saved_sb = self.parser.screen().scrollback();

        for chunk in bytes.split_inclusive(|&b| b == b'\n') {
            self.parser.set_scrollback(usize::MAX);
            let prev_sb = self.parser.screen().scrollback();
            self.parser.set_scrollback(0);
            let prev_cursor_row = self.parser.screen().cursor_position().0;

            self.parser.process(chunk);

            self.parser.set_scrollback(usize::MAX);
            let new_sb = self.parser.screen().scrollback();

            let delta = if new_sb > prev_sb {
                new_sb - prev_sb
            } else if self.max_vt_scrollback > 0
                && prev_sb == self.max_vt_scrollback
                && prev_cursor_row.saturating_add(1) == rows_n
                && chunk.ends_with(b"\n")
            {
                1
            } else {
                0
            };

            if delta > 0 && rows_usize > 0 {
                // Clamp to `rows_usize` to avoid vt100 0.15's `rows_len - scrollback_offset` underflow.
                let readable = delta.min(rows_usize);
                self.parser.set_scrollback(readable);
                let screen = self.parser.screen();
                for r in 0..readable {
                    let line = extract_row_text(screen, r as u16, 0, cols_n);
                    self.history.push_back(line);
                    while self.history.len() > self.max_history {
                        self.history.pop_front();
                    }
                }
            }
            self.parser.set_scrollback(0);
        }

        // Restore caller's scrollback offset, clamped to viewport height for vt100 0.15 safety.
        self.parser.set_scrollback(saved_sb.min(rows_usize));
    }
}

pub struct EmbeddedTerminal {
    master: Option<Box<dyn MasterPty + Send>>,
    writer: Option<Box<dyn Write + Send>>,
    state: Arc<Mutex<TerminalState>>,
    #[allow(dead_code)]
    exited: Arc<AtomicBool>,
    rows: u16,
    cols: u16,
}

impl EmbeddedTerminal {
    #[allow(dead_code)]
    pub fn spawn<F>(cwd: &Path, on_output: F) -> Result<Self, String>
    where
        F: Fn() + Send + 'static,
    {
        let profile = TerminalProfile::default_shell(cwd);
        Self::spawn_with_profile(&profile, on_output)
    }

    #[allow(dead_code)]
    pub fn spawn_with_profile<F>(profile: &TerminalProfile, on_output: F) -> Result<Self, String>
    where
        F: Fn() + Send + 'static,
    {
        Self::spawn_with_profile_and_size(profile, DEFAULT_ROWS, DEFAULT_COLS, on_output)
    }

    pub fn spawn_with_profile_and_size<F>(
        profile: &TerminalProfile,
        rows: u16,
        cols: u16,
        on_output: F,
    ) -> Result<Self, String>
    where
        F: Fn() + Send + 'static,
    {
        let initial_rows = rows.max(2);
        let initial_cols = cols.max(10);
        let pty_system = NativePtySystem::default();
        let pair = pty_system
            .openpty(PtySize {
                rows: initial_rows,
                cols: initial_cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("Failed to open PTY: {e}"))?;

        let mut cmd = CommandBuilder::new(&profile.shell);
        for arg in &profile.args {
            cmd.arg(arg);
        }
        cmd.cwd(&profile.cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        for (k, v) in &profile.env {
            cmd.env(k, v);
        }

        let _child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("Failed to spawn shell: {e}"))?;

        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("Failed to clone PTY reader: {e}"))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("Failed to take PTY writer: {e}"))?;

        let state = Arc::new(Mutex::new(TerminalState::new(
            initial_rows,
            initial_cols,
            DEFAULT_SCROLLBACK_LEN,
        )));
        let state_bg = Arc::clone(&state);
        let exited = Arc::new(AtomicBool::new(false));
        let exited_bg = Arc::clone(&exited);

        thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Ok(mut guard) = state_bg.lock() {
                            guard.process_bytes(&buf[..n]);
                        }
                        on_output();
                    }
                    Err(_) => break,
                }
            }
            exited_bg.store(true, Ordering::SeqCst);
            on_output();
        });

        Ok(Self {
            master: Some(pair.master),
            writer: Some(writer),
            state,
            exited,
            rows: initial_rows,
            cols: initial_cols,
        })
    }

    #[allow(dead_code)]
    pub fn is_exited(&self) -> bool {
        self.exited.load(Ordering::SeqCst)
    }

    #[allow(dead_code)]
    pub fn exited_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.exited)
    }

    #[allow(dead_code)]
    pub fn size(&self) -> (u16, u16) {
        (self.rows, self.cols)
    }

    #[allow(dead_code)]
    pub fn scrollback_offset(&self) -> usize {
        self.state
            .lock()
            .map(|guard| guard.parser.screen().scrollback())
            .unwrap_or(0)
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        let rows = rows.max(2);
        let cols = cols.max(10);
        if rows == self.rows && cols == self.cols {
            return;
        }
        self.rows = rows;
        self.cols = cols;
        if let Some(master) = self.master.as_ref() {
            let _ = master.resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
        if let Ok(mut guard) = self.state.lock() {
            guard.parser.set_size(rows, cols);
            let cur = guard.parser.screen().scrollback();
            guard.parser.set_scrollback(cur.min(rows as usize));
        }
    }

    pub fn scroll_lines(&self, delta: isize) {
        if let Ok(mut guard) = self.state.lock() {
            let (rows_n, _) = guard.parser.screen().size();
            let cur = guard.parser.screen().scrollback();
            let next = if delta > 0 {
                cur.saturating_add(delta as usize).min(rows_n as usize)
            } else {
                cur.saturating_sub((-delta) as usize)
            };
            guard.parser.set_scrollback(next);
        }
    }

    pub fn reset_scrollback(&self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.parser.set_scrollback(0);
        }
    }

    pub fn send_bytes(&mut self, bytes: &[u8]) {
        self.reset_scrollback();
        if let Some(writer) = self.writer.as_mut() {
            let _ = writer.write_all(bytes);
            let _ = writer.flush();
        }
    }

    /// Returns the plain text currently visible in the terminal viewport.
    #[allow(dead_code)]
    pub fn visible_text(&self) -> String {
        let Ok(guard) = self.state.lock() else {
            return String::new();
        };
        let screen = guard.parser.screen();
        let (rows_n, cols_n) = screen.size();
        let mut lines: Vec<String> = (0..rows_n)
            .map(|r| extract_row_text(screen, r, 0, cols_n))
            .collect();
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    }

    /// Extracts plain text for a rectangular/linear selection in the current viewport.
    /// Coordinates are 0-based `(row, col)` inclusive of `end_col`. Reversed selections are
    /// normalized automatically.
    #[allow(dead_code)]
    pub fn extract_text_selection(
        &self,
        start_row: usize,
        start_col: usize,
        end_row: usize,
        end_col: usize,
    ) -> String {
        let Ok(guard) = self.state.lock() else {
            return String::new();
        };
        let screen = guard.parser.screen();
        let (rows_n, cols_n) = screen.size();
        let rows_usize = rows_n as usize;
        let cols_usize = cols_n as usize;
        if rows_usize == 0 || cols_usize == 0 {
            return String::new();
        }

        let ((r0, c0), (r1, c1)) = if (start_row, start_col) <= (end_row, end_col) {
            ((start_row, start_col), (end_row, end_col))
        } else {
            ((end_row, end_col), (start_row, start_col))
        };

        if r0 >= rows_usize {
            return String::new();
        }

        let r1 = r1.min(rows_usize - 1);
        let c0 = c0.min(cols_usize);
        let c1_excl = c1.saturating_add(1).min(cols_usize);

        if r0 == r1 {
            if c0 >= c1_excl {
                return String::new();
            }
            return extract_row_text(screen, r0 as u16, c0 as u16, c1_excl as u16);
        }

        let mut out = Vec::with_capacity(r1 - r0 + 1);
        out.push(extract_row_text(screen, r0 as u16, c0 as u16, cols_n));
        for r in (r0 + 1)..r1 {
            out.push(extract_row_text(screen, r as u16, 0, cols_n));
        }
        out.push(extract_row_text(screen, r1 as u16, 0, c1_excl as u16));
        out.join("\n")
    }

    /// Searches the entire scrollback history and visible screen (case-insensitively) for `query`.
    /// Preserves the terminal's current scrollback offset.
    #[allow(dead_code)]
    pub fn search_scrollback(&self, query: &str) -> Vec<TerminalSearchMatch> {
        if query.is_empty() {
            return Vec::new();
        }
        let Ok(mut guard) = self.state.lock() else {
            return Vec::new();
        };

        let saved_sb = guard.parser.screen().scrollback();
        let (rows_n, cols_n) = guard.parser.screen().size();
        if rows_n == 0 || cols_n == 0 {
            return Vec::new();
        }

        let query_lower = query.to_lowercase();
        let query_char_len = query.chars().count();
        let mut matches = Vec::new();
        let mut logical_row: usize = 0;

        for line in &guard.history {
            collect_line_matches(line, &query_lower, query_char_len, logical_row, &mut matches);
            logical_row += 1;
        }

        // Walk the live viewport (scrollback == 0).
        guard.parser.set_scrollback(0);
        {
            let screen = guard.parser.screen();
            for r in 0..rows_n {
                let line = extract_row_text(screen, r, 0, cols_n);
                collect_line_matches(&line, &query_lower, query_char_len, logical_row, &mut matches);
                logical_row += 1;
            }
        }

        // Restore caller's scroll position.
        guard.parser.set_scrollback(saved_sb);
        matches
    }

    pub fn snapshot(&self) -> TermSnapshot {
        let Ok(guard) = self.state.lock() else {
            return TermSnapshot {
                rows: vec![],
                cursor_row: 0,
                cursor_col: 0,
                hide_cursor: true,
            };
        };
        let screen = guard.parser.screen();
        let (rows_n, cols_n) = screen.size();
        let (crow, ccol) = screen.cursor_position();
        let hide_cursor = screen.hide_cursor() || screen.scrollback() > 0;

        let mut rows = Vec::with_capacity(rows_n as usize);
        for r in 0..rows_n {
            let mut spans: Vec<TermSpan> = Vec::new();
            let mut cur_start_col: usize = 0;
            let mut cur_char_len: usize = 0;
            let mut cur_fg: Option<Color> = None;
            let mut cur_bg: Option<Color> = None;
            let mut cur_bold = false;
            let mut cur_text = String::new();

            for c in 0..cols_n {
                let Some(cell) = screen.cell(r, c) else {
                    continue;
                };
                if cell.is_wide_continuation() {
                    continue;
                }
                let fg = vt_color_to_ride(cell.fgcolor());
                let bg = vt_color_to_ride(cell.bgcolor());
                let bold = cell.bold();
                let ch = if cell.has_contents() {
                    cell.contents()
                } else {
                    " ".to_string()
                };

                if !cur_text.is_empty() && (fg != cur_fg || bg != cur_bg || bold != cur_bold) {
                    spans.push(TermSpan {
                        start_col: cur_start_col,
                        char_len: cur_char_len,
                        text: std::mem::take(&mut cur_text),
                        fg: cur_fg,
                        bg: cur_bg,
                        bold: cur_bold,
                    });
                    cur_start_col = c as usize;
                    cur_char_len = 0;
                } else if cur_text.is_empty() {
                    cur_start_col = c as usize;
                    cur_char_len = 0;
                }
                cur_fg = fg;
                cur_bg = bg;
                cur_bold = bold;
                cur_text.push_str(&ch);
                cur_char_len += if cell.is_wide() { 2 } else { 1 };
            }

            if !cur_text.is_empty() {
                if cur_bg.is_some() {
                    spans.push(TermSpan {
                        start_col: cur_start_col,
                        char_len: cur_char_len,
                        text: cur_text,
                        fg: cur_fg,
                        bg: cur_bg,
                        bold: cur_bold,
                    });
                } else {
                    let trimmed = cur_text.trim_end().to_string();
                    if !trimmed.is_empty() {
                        spans.push(TermSpan {
                            start_col: cur_start_col,
                            char_len: trimmed.chars().count(),
                            text: trimmed,
                            fg: cur_fg,
                            bg: None,
                            bold: cur_bold,
                        });
                    }
                }
            }
            rows.push(spans);
        }

        TermSnapshot {
            rows,
            cursor_row: crow as usize,
            cursor_col: ccol as usize,
            hide_cursor,
        }
    }

    #[cfg(test)]
    fn from_parser_for_test(rows: u16, cols: u16, scrollback: usize, input: &[u8]) -> Self {
        let mut state = TerminalState::new(rows, cols, scrollback);
        state.process_bytes(input);
        Self {
            master: None,
            writer: None,
            state: Arc::new(Mutex::new(state)),
            exited: Arc::new(AtomicBool::new(false)),
            rows,
            cols,
        }
    }
}

/// A single tab inside `TerminalManager`.
#[allow(dead_code)]
pub struct TerminalTab {
    pub id: usize,
    pub title: String,
    pub profile: TerminalProfile,
    pub terminal: EmbeddedTerminal,
    pub exited: Arc<AtomicBool>,
}

#[allow(dead_code)]
impl TerminalTab {
    pub fn is_exited(&self) -> bool {
        self.exited.load(Ordering::SeqCst)
    }

    pub fn rename(&mut self, title: impl Into<String>) {
        self.title = title.into();
    }
}

/// Manages multiple terminal tabs, active tab selection, resizing, and scrollback queries.
#[allow(dead_code)]
pub struct TerminalManager {
    tabs: Vec<TerminalTab>,
    active_index: usize,
    next_id: usize,
    default_cwd: PathBuf,
    rows: u16,
    cols: u16,
}

#[allow(dead_code)]
impl TerminalManager {
    pub fn new(default_cwd: impl Into<PathBuf>) -> Self {
        Self {
            tabs: Vec::new(),
            active_index: 0,
            next_id: 1,
            default_cwd: default_cwd.into(),
            rows: DEFAULT_ROWS,
            cols: DEFAULT_COLS,
        }
    }

    pub fn default_cwd(&self) -> &Path {
        &self.default_cwd
    }

    pub fn set_default_cwd(&mut self, cwd: impl Into<PathBuf>) {
        self.default_cwd = cwd.into();
    }

    pub fn new_tab<F>(&mut self, on_output: F) -> Result<usize, String>
    where
        F: Fn() + Send + 'static,
    {
        let profile = TerminalProfile::default_shell(&self.default_cwd);
        self.new_tab_with_profile(profile, on_output)
    }

    pub fn new_tab_with_profile<F>(
        &mut self,
        profile: TerminalProfile,
        on_output: F,
    ) -> Result<usize, String>
    where
        F: Fn() + Send + 'static,
    {
        let terminal = EmbeddedTerminal::spawn_with_profile_and_size(
            &profile,
            self.rows,
            self.cols,
            on_output,
        )?;
        let id = self.next_id;
        self.next_id += 1;
        let title = if profile.name.is_empty() {
            format!("Terminal {id}")
        } else {
            profile.name.clone()
        };
        let exited = terminal.exited_flag();
        self.tabs.push(TerminalTab {
            id,
            title,
            profile,
            terminal,
            exited,
        });
        self.active_index = self.tabs.len() - 1;
        Ok(id)
    }

    pub fn close_tab(&mut self, id: usize) -> bool {
        let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
            return false;
        };
        self.tabs.remove(pos);
        if self.tabs.is_empty() {
            self.active_index = 0;
        } else if pos < self.active_index || self.active_index >= self.tabs.len() {
            self.active_index = self.active_index.saturating_sub(1).min(self.tabs.len() - 1);
        }
        true
    }

    pub fn switch_tab(&mut self, id: usize) -> bool {
        if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
            self.active_index = pos;
            true
        } else {
            false
        }
    }

    pub fn next_tab(&mut self) {
        if !self.tabs.is_empty() {
            self.active_index = (self.active_index + 1) % self.tabs.len();
        }
    }

    pub fn prev_tab(&mut self) {
        if !self.tabs.is_empty() {
            self.active_index = (self.active_index + self.tabs.len() - 1) % self.tabs.len();
        }
    }

    pub fn rename_tab(&mut self, id: usize, title: impl Into<String>) -> bool {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            tab.rename(title);
            true
        } else {
            false
        }
    }

    pub fn active_tab(&self) -> Option<&TerminalTab> {
        self.tabs.get(self.active_index)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut TerminalTab> {
        self.tabs.get_mut(self.active_index)
    }

    pub fn tabs(&self) -> &[TerminalTab] {
        &self.tabs
    }

    pub fn active_index(&self) -> usize {
        self.active_index
    }

    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// Resizes all open tabs and records the dimensions for future tabs.
    pub fn resize_all(&mut self, rows: u16, cols: u16) {
        let rows = rows.max(2);
        let cols = cols.max(10);
        self.rows = rows;
        self.cols = cols;
        for tab in &mut self.tabs {
            tab.terminal.resize(rows, cols);
        }
    }

    /// Returns the visible text of the active terminal tab.
    pub fn visible_text(&self) -> String {
        self.active_tab()
            .map(|t| t.terminal.visible_text())
            .unwrap_or_default()
    }

    /// Extracts selected text from the active terminal tab.
    pub fn extract_text_selection(
        &self,
        start_row: usize,
        start_col: usize,
        end_row: usize,
        end_col: usize,
    ) -> String {
        self.active_tab()
            .map(|t| {
                t.terminal
                    .extract_text_selection(start_row, start_col, end_row, end_col)
            })
            .unwrap_or_default()
    }

    /// Searches scrollback and visible text of the active terminal tab.
    pub fn search_scrollback(&self, query: &str) -> Vec<TerminalSearchMatch> {
        self.active_tab()
            .map(|t| t.terminal.search_scrollback(query))
            .unwrap_or_default()
    }

    #[cfg(test)]
    fn push_test_tab(&mut self, title: impl Into<String>, terminal: EmbeddedTerminal) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        let title = title.into();
        let profile = TerminalProfile::new(title.clone(), "/bin/sh", &self.default_cwd);
        let exited = terminal.exited_flag();
        self.tabs.push(TerminalTab {
            id,
            title,
            profile,
            terminal,
            exited,
        });
        self.active_index = self.tabs.len() - 1;
        id
    }
}

fn extract_row_text(screen: &vt100::Screen, row: u16, start_col: u16, end_col_excl: u16) -> String {
    let mut line = String::new();
    for c in start_col..end_col_excl {
        let Some(cell) = screen.cell(row, c) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        if cell.has_contents() {
            line.push_str(&cell.contents());
        } else {
            line.push(' ');
        }
    }
    line.trim_end().to_string()
}

#[allow(dead_code)]
fn collect_line_matches(
    line: &str,
    query_lower: &str,
    query_char_len: usize,
    logical_row: usize,
    out: &mut Vec<TerminalSearchMatch>,
) {
    if line.is_empty() || query_lower.is_empty() {
        return;
    }
    let line_lower = line.to_lowercase();
    let mut search_start = 0;
    while let Some(rel_idx) = line_lower[search_start..].find(query_lower) {
        let byte_idx = search_start + rel_idx;
        let col = line_lower[..byte_idx].chars().count();
        out.push(TerminalSearchMatch {
            row: logical_row,
            col,
            len: query_char_len,
            line_text: line.to_string(),
        });
        search_start = byte_idx + query_lower.len();
    }
}

fn vt_color_to_ride(c: vt100::Color) -> Option<Color> {
    match c {
        vt100::Color::Default => None,
        vt100::Color::Rgb(r, g, b) => Some(Color::rgba(r, g, b, 255)),
        vt100::Color::Idx(idx) => Some(ansi_256_color(idx)),
    }
}

fn ansi_256_color(idx: u8) -> Color {
    match idx {
        0 => Color::rgba(35, 40, 54, 255),
        1 => Color::rgba(242, 95, 92, 255),
        2 => Color::rgba(152, 195, 121, 255),
        3 => Color::rgba(229, 192, 123, 255),
        4 => Color::rgba(104, 181, 255, 255),
        5 => Color::rgba(198, 120, 221, 255),
        6 => Color::rgba(86, 182, 194, 255),
        7 => Color::rgba(210, 215, 226, 255),
        8 => Color::rgba(99, 109, 131, 255),
        9 => Color::rgba(255, 118, 115, 255),
        10 => Color::rgba(174, 219, 143, 255),
        11 => Color::rgba(245, 210, 140, 255),
        12 => Color::rgba(130, 198, 255, 255),
        13 => Color::rgba(218, 148, 240, 255),
        14 => Color::rgba(110, 206, 218, 255),
        15 => Color::rgba(245, 247, 252, 255),
        16..=231 => {
            let n = idx - 16;
            let r = (n / 36) % 6;
            let g = (n / 6) % 6;
            let b = n % 6;
            let map = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Color::rgba(map(r), map(g), map(b), 255)
        }
        232..=255 => {
            let v = 8 + (idx - 232) * 10;
            Color::rgba(v, v, v, 255)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn color_mapping_standard_cube_and_grayscale() {
        assert_eq!(vt_color_to_ride(vt100::Color::Default), None);
        assert_eq!(
            vt_color_to_ride(vt100::Color::Rgb(12, 34, 56)),
            Some(Color::rgba(12, 34, 56, 255))
        );
        // Standard palette
        assert_eq!(
            vt_color_to_ride(vt100::Color::Idx(0)),
            Some(Color::rgba(35, 40, 54, 255))
        );
        assert_eq!(
            vt_color_to_ride(vt100::Color::Idx(15)),
            Some(Color::rgba(245, 247, 252, 255))
        );
        // 6x6x6 color cube: idx 16 => (0, 0, 0), idx 196 => (5, 0, 0) => (255, 0, 0)
        assert_eq!(ansi_256_color(16), Color::rgba(0, 0, 0, 255));
        assert_eq!(ansi_256_color(196), Color::rgba(255, 0, 0, 255));
        assert_eq!(ansi_256_color(231), Color::rgba(255, 255, 255, 255));
        // Grayscale ramp: 232 => 8, 255 => 238
        assert_eq!(ansi_256_color(232), Color::rgba(8, 8, 8, 255));
        assert_eq!(ansi_256_color(255), Color::rgba(238, 238, 238, 255));
    }

    #[test]
    fn profile_builder_defaults_and_overrides() {
        let profile = TerminalProfile::new("zsh", "/bin/zsh", "/tmp")
            .with_args(vec!["-l".to_string()])
            .with_env("FOO", "bar")
            .with_env("TERM", "xterm-kitty");

        assert_eq!(profile.name, "zsh");
        assert_eq!(profile.shell, "/bin/zsh");
        assert_eq!(profile.args, vec!["-l"]);
        assert_eq!(profile.cwd, PathBuf::from("/tmp"));
        assert!(profile.env.contains(&("FOO".to_string(), "bar".to_string())));
        assert!(profile
            .env
            .contains(&("TERM".to_string(), "xterm-kitty".to_string())));
        assert_eq!(
            profile.env.iter().filter(|(k, _)| k == "TERM").count(),
            1
        );
    }

    #[test]
    fn visible_text_and_selection_extraction() {
        let term = EmbeddedTerminal::from_parser_for_test(
            4,
            20,
            100,
            b"hello world\r\nsecond line\r\nthird line",
        );

        assert_eq!(term.visible_text(), "hello world\nsecond line\nthird line");
        // Single-line selection
        assert_eq!(term.extract_text_selection(0, 6, 0, 10), "world");
        // Reversed single-line selection
        assert_eq!(term.extract_text_selection(0, 10, 0, 6), "world");
        // Multi-line selection
        assert_eq!(
            term.extract_text_selection(0, 6, 2, 4),
            "world\nsecond line\nthird"
        );
        // Reversed multi-line selection
        assert_eq!(
            term.extract_text_selection(2, 4, 0, 6),
            "world\nsecond line\nthird"
        );
    }

    #[test]
    fn scrollback_search_finds_history_and_preserves_offset() {
        // 3-row viewport with 50 lines of scrollback; write 8 lines so 5 scroll into history.
        let input = b"line0 alpha\r\nline1 beta\r\nline2 ALPHA alpha\r\nline3 gamma\r\nline4 delta\r\nline5 epsilon\r\nline6 Alpha\r\nline7 omega";
        let term = EmbeddedTerminal::from_parser_for_test(3, 30, 50, input);

        // Scroll up 2 lines first and ensure search restores this exact offset.
        term.scroll_lines(2);
        assert_eq!(term.scrollback_offset(), 2);

        let matches = term.search_scrollback("alpha");
        assert_eq!(term.scrollback_offset(), 2);
        assert_eq!(matches.len(), 4);

        assert_eq!(matches[0].row, 0);
        assert_eq!(matches[0].col, 6);
        assert_eq!(matches[0].len, 5);
        assert_eq!(matches[0].line_text, "line0 alpha");

        assert_eq!(matches[1].row, 2);
        assert_eq!(matches[1].col, 6);
        assert_eq!(matches[2].row, 2);
        assert_eq!(matches[2].col, 12);

        assert_eq!(matches[3].row, 6);
        assert_eq!(matches[3].col, 6);
        assert_eq!(matches[3].line_text, "line6 Alpha");

        // Empty query returns no matches.
        assert!(term.search_scrollback("").is_empty());
    }

    #[test]
    fn manager_tab_lifecycle_navigation_rename_and_resize() {
        let mut mgr = TerminalManager::new("/tmp");
        assert!(mgr.is_empty());
        assert_eq!(mgr.tab_count(), 0);
        assert!(mgr.active_tab().is_none());

        let t1 = mgr.push_test_tab(
            "bash",
            EmbeddedTerminal::from_parser_for_test(4, 20, 50, b"tab one"),
        );
        let t2 = mgr.push_test_tab(
            "zsh",
            EmbeddedTerminal::from_parser_for_test(4, 20, 50, b"tab two"),
        );
        let t3 = mgr.push_test_tab(
            "fish",
            EmbeddedTerminal::from_parser_for_test(4, 20, 50, b"tab three"),
        );

        assert_eq!(mgr.tab_count(), 3);
        assert_eq!(mgr.active_tab().unwrap().id, t3);
        assert_eq!(mgr.visible_text(), "tab three");

        // Next wraps around from last to first
        mgr.next_tab();
        assert_eq!(mgr.active_tab().unwrap().id, t1);
        assert_eq!(mgr.visible_text(), "tab one");

        // Prev wraps around from first to last
        mgr.prev_tab();
        assert_eq!(mgr.active_tab().unwrap().id, t3);

        // Switch by id
        assert!(mgr.switch_tab(t2));
        assert_eq!(mgr.active_tab().unwrap().id, t2);
        assert!(!mgr.switch_tab(999));

        // Rename
        assert!(mgr.rename_tab(t2, "Build"));
        assert_eq!(mgr.active_tab().unwrap().title, "Build");
        assert!(!mgr.rename_tab(999, "Missing"));

        // Resize all propagates to every tab
        mgr.resize_all(24, 80);
        for tab in mgr.tabs() {
            assert_eq!(tab.terminal.size(), (24, 80));
        }

        // Close active tab (t2 at index 1) -> active adjusts cleanly
        assert!(mgr.close_tab(t2));
        assert_eq!(mgr.tab_count(), 2);
        assert!(!mgr.close_tab(t2));
        assert_eq!(mgr.active_tab().unwrap().id, t3);

        // Close remaining tabs
        assert!(mgr.close_tab(t3));
        assert_eq!(mgr.active_tab().unwrap().id, t1);
        assert!(mgr.close_tab(t1));
        assert!(mgr.is_empty());
        assert!(mgr.active_tab().is_none());
    }

    #[test]
    fn pty_process_exit_sets_exited_flag() {
        let mut mgr = TerminalManager::new("/tmp");
        let profile = TerminalProfile::new("short-lived", "/bin/sh", "/tmp")
            .with_args(vec!["-c".to_string(), "echo bye; exit 0".to_string()]);
        let id = mgr
            .new_tab_with_profile(profile, || {})
            .expect("spawn short-lived sh");

        assert_eq!(mgr.active_tab().unwrap().id, id);

        let deadline = Instant::now() + Duration::from_secs(5);
        while !mgr.active_tab().unwrap().is_exited() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }

        assert!(
            mgr.active_tab().unwrap().is_exited(),
            "expected short-lived PTY process to mark tab exited"
        );
        assert!(mgr.active_tab().unwrap().terminal.is_exited());
    }
}
