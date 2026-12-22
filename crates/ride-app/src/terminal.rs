use portable_pty::{CommandBuilder, MasterPty, NativePtySystem, PtySize, PtySystem};
use ride_core::Color;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;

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

pub struct EmbeddedTerminal {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    parser: Arc<Mutex<vt100::Parser>>,
    rows: u16,
    cols: u16,
}

impl EmbeddedTerminal {
    pub fn spawn<F>(cwd: &Path, on_output: F) -> Result<Self, String>
    where
        F: Fn() + Send + 'static,
    {
        let initial_rows = 12;
        let initial_cols = 100;
        let pty_system = NativePtySystem::default();
        let pair = pty_system
            .openpty(PtySize {
                rows: initial_rows,
                cols: initial_cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("Failed to open PTY: {e}"))?;

        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".to_string());
        let mut cmd = CommandBuilder::new(shell);
        cmd.cwd(cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");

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

        let parser = Arc::new(Mutex::new(vt100::Parser::new(
            initial_rows,
            initial_cols,
            1000,
        )));
        let parser_bg = Arc::clone(&parser);

        thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if let Ok(mut guard) = parser_bg.lock() {
                    guard.process(&buf[..n]);
                }
                on_output();
            }
        });

        Ok(Self {
            master: pair.master,
            writer,
            parser,
            rows: initial_rows,
            cols: initial_cols,
        })
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        let rows = rows.max(2);
        let cols = cols.max(10);
        if rows == self.rows && cols == self.cols {
            return;
        }
        self.rows = rows;
        self.cols = cols;
        let _ = self.master.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        });
        if let Ok(mut guard) = self.parser.lock() {
            guard.set_size(rows, cols);
        }
    }

    pub fn scroll_lines(&self, delta: isize) {
        if let Ok(mut guard) = self.parser.lock() {
            let cur = guard.screen().scrollback();
            let next = if delta > 0 {
                cur.saturating_add(delta as usize)
            } else {
                cur.saturating_sub((-delta) as usize)
            };
            guard.set_scrollback(next);
        }
    }

    pub fn reset_scrollback(&self) {
        if let Ok(mut guard) = self.parser.lock() {
            guard.set_scrollback(0);
        }
    }

    pub fn send_bytes(&mut self, bytes: &[u8]) {
        self.reset_scrollback();
        let _ = self.writer.write_all(bytes);
        let _ = self.writer.flush();
    }

    pub fn snapshot(&self) -> TermSnapshot {
        let Ok(guard) = self.parser.lock() else {
            return TermSnapshot {
                rows: vec![],
                cursor_row: 0,
                cursor_col: 0,
                hide_cursor: true,
            };
        };
        let screen = guard.screen();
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
