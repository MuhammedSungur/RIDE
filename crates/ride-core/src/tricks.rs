use crate::language::Language;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetExpansion {
    /// How many characters immediately before the cursor to replace.
    pub replace_chars: usize,
    /// Full replacement text to insert.
    pub text: String,
    /// Cursor position relative to the start of the replacement (lines down, col on that line).
    pub cursor_line_offset: usize,
    pub cursor_col: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLink {
    pub path: PathBuf,
    pub line: Option<usize>,
    pub exists: bool,
    pub raw_target: String,
}

/// HTML5 boilerplate triggered by `!` + Enter (or `!` + Tab) in HTML files.
pub fn html5_boilerplate(indent_unit: &str) -> SnippetExpansion {
    let i1 = indent_unit;
    let text = format!(
        "<!DOCTYPE html>\n\
<html lang=\"en\">\n\
<head>\n\
{i1}<meta charset=\"UTF-8\">\n\
{i1}<meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">\n\
{i1}<title>Document</title>\n\
</head>\n\
<body>\n\
{i1}\n\
</body>\n\
</html>"
    );
    SnippetExpansion {
        replace_chars: 1,
        text,
        cursor_line_offset: 8,
        cursor_col: i1.chars().count(),
    }
}

/// Checks whether pressing Enter on `line_before_cursor` should expand a template (e.g. HTML `!` + Enter).
pub fn try_expand_on_enter(
    lang: Language,
    line_before_cursor: &str,
    line_after_cursor: &str,
    tab_size: usize,
) -> Option<SnippetExpansion> {
    if lang == Language::Html && line_after_cursor.trim().is_empty() {
        let trimmed = line_before_cursor.trim();
        if matches!(trimmed, "!" | "html:5" | "html5" | "doc") {
            let indent = " ".repeat(tab_size.min(4).max(2));
            let mut exp = html5_boilerplate(&indent);
            exp.replace_chars = trimmed.chars().count();
            return Some(exp);
        }
    }
    None
}

/// Checks whether pressing Tab at the cursor should expand an Emmet abbreviation or language snippet.
pub fn try_expand_on_tab(
    lang: Language,
    line_before_cursor: &str,
    line_after_cursor: &str,
    tab_size: usize,
) -> Option<SnippetExpansion> {
    let base_indent: String = line_before_cursor
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let unit = if lang.uses_tabs() {
        "\t".to_string()
    } else {
        " ".repeat(tab_size.max(2))
    };

    // 1. HTML Emmet (`!`, `html:5`, `div.card`, `#app`, `ul>li*3`, `link:css`, `script:src`, bare tags)
    if lang == Language::Html {
        let trimmed = line_before_cursor.trim();
        if matches!(trimmed, "!" | "html:5" | "html5" | "doc") && line_after_cursor.trim().is_empty()
        {
            let indent = " ".repeat(tab_size.min(4).max(2));
            let mut exp = html5_boilerplate(&indent);
            exp.replace_chars = trimmed.chars().count();
            return Some(exp);
        }
        // Extract contiguous Emmet token immediately before cursor (keep `>` for `ul>li*3` unless closing an HTML tag `<...>`)
        let token_start = line_before_cursor
            .rfind(|c: char| c.is_whitespace() || matches!(c, '<' | '"' | '\'' | '='))
            .map(|idx| idx + 1)
            .unwrap_or(0);
        let mut token = &line_before_cursor[token_start..];
        if token_start > 0 && line_before_cursor.as_bytes()[token_start - 1] == b'<' {
            if let Some(gt) = token.find('>') {
                token = &token[gt + 1..];
            } else {
                token = "";
            }
        }
        if !token.is_empty() {
            if let Some(exp) = expand_html_emmet(token, &base_indent, &unit) {
                return Some(exp);
            }
        }
        return None;
    }

    // 2. Multi-language keyword snippets (only when cursor is at end of a clean word)
    let trimmed = line_before_cursor.trim_end();
    if trimmed.len() != line_before_cursor.len() || !line_after_cursor.trim().is_empty() {
        return None;
    }
    let word_start = trimmed
        .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .map(|i| i + 1)
        .unwrap_or(0);
    let word = &trimmed[word_start..];
    if word.is_empty() {
        return None;
    }

    let bi = &base_indent;
    let u = &unit;
    match (lang, word) {
        (Language::Rust, "fnm") => Some(SnippetExpansion {
            replace_chars: word.len(),
            text: format!("fn main() {{\n{bi}{u}\n{bi}}}"),
            cursor_line_offset: 1,
            cursor_col: bi.chars().count() + u.chars().count(),
        }),
        (Language::Rust, "tmod") => Some(SnippetExpansion {
            replace_chars: word.len(),
            text: format!(
                "#[cfg(test)]\n{bi}mod tests {{\n{bi}{u}use super::*;\n\n{bi}{u}#[test]\n{bi}{u}fn it_works() {{\n{bi}{u}{u}\n{bi}{u}}}\n{bi}}}"
            ),
            cursor_line_offset: 6,
            cursor_col: bi.chars().count() + u.chars().count() * 2,
        }),
        (Language::Python, "ifmain") => Some(SnippetExpansion {
            replace_chars: word.len(),
            text: format!("if __name__ == \"__main__\":\n{bi}{u}"),
            cursor_line_offset: 1,
            cursor_col: bi.chars().count() + u.chars().count(),
        }),
        (Language::JavaScript | Language::TypeScript, "clg") => Some(SnippetExpansion {
            replace_chars: word.len(),
            text: "console.log();".to_string(),
            cursor_line_offset: 0,
            cursor_col: word_start_char_col(line_before_cursor, word.len()) + 12,
        }),
        (Language::JavaScript | Language::TypeScript, "afn") => Some(SnippetExpansion {
            replace_chars: word.len(),
            text: format!("const fn = () => {{\n{bi}{u}\n{bi}}};"),
            cursor_line_offset: 1,
            cursor_col: bi.chars().count() + u.chars().count(),
        }),
        (Language::Go, "iferr") => Some(SnippetExpansion {
            replace_chars: word.len(),
            text: format!("if err != nil {{\n{bi}\treturn err\n{bi}}}"),
            cursor_line_offset: 1,
            cursor_col: bi.chars().count() + 11,
        }),
        (Language::C, "mainc") => Some(SnippetExpansion {
            replace_chars: word.len(),
            text: format!("#include <stdio.h>\n\nint main(void) {{\n{bi}{u}\n{bi}{u}return 0;\n{bi}}}"),
            cursor_line_offset: 3,
            cursor_col: bi.chars().count() + u.chars().count(),
        }),
        (Language::Cpp, "maincpp") => Some(SnippetExpansion {
            replace_chars: word.len(),
            text: format!("#include <iostream>\n\nint main() {{\n{bi}{u}\n{bi}{u}return 0;\n{bi}}}"),
            cursor_line_offset: 3,
            cursor_col: bi.chars().count() + u.chars().count(),
        }),
        (Language::Java, "psvm") => Some(SnippetExpansion {
            replace_chars: word.len(),
            text: format!("public static void main(String[] args) {{\n{bi}{u}\n{bi}}}"),
            cursor_line_offset: 1,
            cursor_col: bi.chars().count() + u.chars().count(),
        }),
        (Language::Java, "sout") => Some(SnippetExpansion {
            replace_chars: word.len(),
            text: "System.out.println();".to_string(),
            cursor_line_offset: 0,
            cursor_col: word_start_char_col(line_before_cursor, word.len()) + 19,
        }),
        (Language::Shell, "shebang") => Some(SnippetExpansion {
            replace_chars: word.len(),
            text: "#!/usr/bin/env bash\nset -euo pipefail\n\n".to_string(),
            cursor_line_offset: 3,
            cursor_col: 0,
        }),
        _ => None,
    }
}

fn word_start_char_col(line_before_cursor: &str, replace_chars: usize) -> usize {
    line_before_cursor.chars().count().saturating_sub(replace_chars)
}

fn expand_html_emmet(token: &str, base_indent: &str, unit: &str) -> Option<SnippetExpansion> {
    let replace_chars = token.chars().count();
    let start_col = base_indent.chars().count();

    // Named Emmet shortcuts
    match token {
        "link" | "link:css" => {
            return Some(SnippetExpansion {
                replace_chars,
                text: "<link rel=\"stylesheet\" href=\"\">".to_string(),
                cursor_line_offset: 0,
                cursor_col: start_col + 29,
            });
        }
        "script:src" => {
            return Some(SnippetExpansion {
                replace_chars,
                text: "<script src=\"\"></script>".to_string(),
                cursor_line_offset: 0,
                cursor_col: start_col + 13,
            });
        }
        "meta:vp" => {
            let text = "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">".to_string();
            let len = text.len();
            return Some(SnippetExpansion {
                replace_chars,
                text,
                cursor_line_offset: 0,
                cursor_col: start_col + len,
            });
        }
        "img" => {
            return Some(SnippetExpansion {
                replace_chars,
                text: "<img src=\"\" alt=\"\">".to_string(),
                cursor_line_offset: 0,
                cursor_col: start_col + 10,
            });
        }
        "a" => {
            return Some(SnippetExpansion {
                replace_chars,
                text: "<a href=\"\"></a>".to_string(),
                cursor_line_offset: 0,
                cursor_col: start_col + 9,
            });
        }
        "a:blank" => {
            return Some(SnippetExpansion {
                replace_chars,
                text: "<a href=\"\" target=\"_blank\" rel=\"noopener noreferrer\"></a>".to_string(),
                cursor_line_offset: 0,
                cursor_col: start_col + 9,
            });
        }
        "form:post" => {
            return Some(SnippetExpansion {
                replace_chars,
                text: format!("<form action=\"\" method=\"post\">\n{base_indent}{unit}\n{base_indent}</form>"),
                cursor_line_offset: 0,
                cursor_col: start_col + 14,
            });
        }
        "input" => {
            return Some(SnippetExpansion {
                replace_chars,
                text: "<input type=\"text\">".to_string(),
                cursor_line_offset: 0,
                cursor_col: start_col + 18,
            });
        }
        "btn" => {
            return Some(SnippetExpansion {
                replace_chars,
                text: "<button type=\"button\"></button>".to_string(),
                cursor_line_offset: 0,
                cursor_col: start_col + 22,
            });
        }
        "br" | "hr" => {
            let text = format!("<{token}>");
            let len = text.len();
            return Some(SnippetExpansion {
                replace_chars,
                text,
                cursor_line_offset: 0,
                cursor_col: start_col + len,
            });
        }
        _ => {}
    }

    // Parent > Child (*N) Emmet: e.g. `ul>li*3`, `div.list>p.item*2`
    if let Some((parent_raw, child_raw)) = token.split_once('>') {
        if !parent_raw.is_empty() && !child_raw.is_empty() && !child_raw.contains('>') {
            let (parent_open, parent_close) = parse_emmet_element(parent_raw, true)?;
            let (child_elem_raw, count) = if let Some((c, n_str)) = child_raw.split_once('*') {
                let n = n_str.parse::<usize>().ok()?.clamp(1, 50);
                (c, n)
            } else {
                (child_raw, 1)
            };
            let (child_open, child_close) = parse_emmet_element(child_elem_raw, true)?;
            let mut lines = Vec::with_capacity(count + 2);
            lines.push(parent_open);
            for _ in 0..count {
                lines.push(format!("{base_indent}{unit}{child_open}{child_close}"));
            }
            lines.push(format!("{base_indent}{parent_close}"));
            return Some(SnippetExpansion {
                replace_chars,
                text: lines.join("\n"),
                cursor_line_offset: 1,
                cursor_col: base_indent.chars().count()
                    + unit.chars().count()
                    + child_open.chars().count(),
            });
        }
    }

    // Repeated single element: e.g. `li*3`, `div.item*2`
    if let Some((elem_raw, n_str)) = token.split_once('*') {
        if let Ok(count) = n_str.parse::<usize>() {
            let count = count.clamp(1, 50);
            let (open, close) = parse_emmet_element(elem_raw, true)?;
            let mut lines = Vec::with_capacity(count);
            for idx in 0..count {
                if idx == 0 {
                    lines.push(format!("{open}{close}"));
                } else {
                    lines.push(format!("{base_indent}{open}{close}"));
                }
            }
            return Some(SnippetExpansion {
                replace_chars,
                text: lines.join("\n"),
                cursor_line_offset: 0,
                cursor_col: start_col + open.chars().count(),
            });
        }
    }

    // Single element with class/id (`div.container`, `.card`, `#app`, `button.btn#go`) or known HTML tag (`div`, `section`, etc.)
    let has_emmet_selector = token.contains('.') || token.contains('#');
    let (open, close) = parse_emmet_element(token, has_emmet_selector)?;
    Some(SnippetExpansion {
        replace_chars,
        text: format!("{open}{close}"),
        cursor_line_offset: 0,
        cursor_col: start_col + open.chars().count(),
    })
}

fn parse_emmet_element(raw: &str, allow_any_tag: bool) -> Option<(String, String)> {
    if raw.is_empty() {
        return None;
    }
    let mut tag = String::new();
    let mut id = String::new();
    let mut classes: Vec<String> = Vec::new();

    let mut mode = 0u8; // 0 = tag, 1 = class, 2 = id
    let mut cur = String::new();

    let flush = |mode: u8, cur: &mut String, tag: &mut String, id: &mut String, classes: &mut Vec<String>| {
        if cur.is_empty() {
            return;
        }
        match mode {
            0 => *tag = std::mem::take(cur),
            1 => classes.push(std::mem::take(cur)),
            2 => *id = std::mem::take(cur),
            _ => {}
        }
    };

    for ch in raw.chars() {
        match ch {
            '.' => {
                flush(mode, &mut cur, &mut tag, &mut id, &mut classes);
                mode = 1;
            }
            '#' => {
                flush(mode, &mut cur, &mut tag, &mut id, &mut classes);
                mode = 2;
            }
            c if c.is_ascii_alphanumeric() || c == '-' || c == '_' => cur.push(c),
            _ => return None,
        }
    }
    flush(mode, &mut cur, &mut tag, &mut id, &mut classes);

    if tag.is_empty() {
        if id.is_empty() && classes.is_empty() {
            return None;
        }
        tag = "div".to_string();
    } else if !allow_any_tag && !is_known_html_tag(&tag) {
        return None;
    }

    if !tag.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return None;
    }

    let mut open = format!("<{tag}");
    if !id.is_empty() {
        open.push_str(&format!(" id=\"{id}\""));
    }
    if !classes.is_empty() {
        open.push_str(&format!(" class=\"{}\"", classes.join(" ")));
    }
    open.push('>');

    let close = if is_void_html_tag(&tag) {
        String::new()
    } else {
        format!("</{tag}>")
    };
    Some((open, close))
}

/// Expands an HTML autocomplete item into a smart snippet, full `<tag></tag>`, or `attr=""` with cursor offset.
/// Returns `(text_to_insert, cursor_line_offset, cursor_col_from_insert_start)`.
pub fn expand_html_completion(
    label: &str,
    detail: &str,
    preceded_by_lt: bool,
    followed_by_eq: bool,
    base_indent: &str,
    tab_size: usize,
) -> Option<(String, usize, usize)> {
    let indent = " ".repeat(tab_size.min(4).max(2));
    if matches!(label, "!" | "html:5" | "html5" | "doc") {
        let exp = html5_boilerplate(&indent);
        return Some((exp.text, exp.cursor_line_offset, exp.cursor_col));
    }
    if detail == "snip" {
        if let Some(exp) = expand_html_emmet(label, base_indent, &indent) {
            let rel_col = if exp.cursor_line_offset == 0 {
                exp.cursor_col.saturating_sub(base_indent.chars().count())
            } else {
                exp.cursor_col
            };
            return Some((exp.text, exp.cursor_line_offset, rel_col));
        }
    }
    if detail == "attr" {
        let is_bool_attr = matches!(
            label,
            "disabled"
                | "required"
                | "readonly"
                | "checked"
                | "selected"
                | "multiple"
                | "hidden"
                | "defer"
                | "async"
                | "autofocus"
                | "novalidate"
                | "controls"
                | "autoplay"
                | "loop"
                | "muted"
                | "open"
        );
        if is_bool_attr || followed_by_eq {
            return Some((label.to_string(), 0, label.chars().count()));
        }
        let text = format!("{label}=\"\"");
        return Some((text, 0, label.chars().count() + 2));
    }
    if detail == "tag" {
        if preceded_by_lt {
            if is_void_html_tag(label) {
                let (text, col) = match label {
                    "img" => ("img src=\"\" alt=\"\">".to_string(), 9),
                    "link" => ("link rel=\"stylesheet\" href=\"\">".to_string(), 28),
                    "input" => ("input type=\"text\">".to_string(), 17),
                    "meta" => ("meta name=\"\" content=\"\">".to_string(), 11),
                    _ => (format!("{label}>"), label.chars().count() + 1),
                };
                return Some((text, 0, col));
            }
            let text = format!("{label}></{label}>");
            return Some((text, 0, label.chars().count() + 1));
        } else if let Some(exp) = expand_html_emmet(label, base_indent, &indent) {
            let rel_col = if exp.cursor_line_offset == 0 {
                exp.cursor_col.saturating_sub(base_indent.chars().count())
            } else {
                exp.cursor_col
            };
            return Some((exp.text, exp.cursor_line_offset, rel_col));
        }
    }
    None
}

pub fn is_void_html_tag(tag: &str) -> bool {
    matches!(
        tag.to_ascii_lowercase().as_str(),
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn is_known_html_tag(tag: &str) -> bool {
    matches!(
        tag,
        "html"
            | "head"
            | "body"
            | "title"
            | "meta"
            | "link"
            | "script"
            | "style"
            | "div"
            | "span"
            | "p"
            | "a"
            | "img"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "nav"
            | "main"
            | "aside"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "ul"
            | "ol"
            | "li"
            | "table"
            | "thead"
            | "tbody"
            | "tr"
            | "th"
            | "td"
            | "form"
            | "input"
            | "button"
            | "label"
            | "select"
            | "option"
            | "textarea"
            | "canvas"
            | "svg"
            | "dialog"
            | "details"
            | "summary"
            | "template"
            | "iframe"
            | "video"
            | "audio"
            | "pre"
            | "code"
            | "blockquote"
            | "strong"
            | "em"
            | "small"
            | "br"
            | "hr"
    )
}

/// Resolves a clickable file path, HTML `href`/`src`, CSS `@import`/`url()`, JS/TS `import`/`require`,
/// C/C++ `#include`, Rust `mod`, Python `import`/`from`, or Markdown `[link](path)` at `(line, col)`.
pub fn resolve_file_link(
    line_text: &str,
    col: usize,
    lang: Language,
    current_file: Option<&Path>,
    workspace_root: &Path,
) -> Option<ResolvedLink> {
    let base_dir = current_file
        .and_then(|p| p.parent())
        .unwrap_or(workspace_root);

    // 1. Try quoted string under cursor: "...", '...', `...`
    if let Some(raw) = extract_delimited_at(line_text, col, '"', '"')
        .or_else(|| extract_delimited_at(line_text, col, '\'', '\''))
        .or_else(|| extract_delimited_at(line_text, col, '`', '`'))
    {
        if let Some(link) = resolve_path_candidate(&raw, lang, base_dir, workspace_root, true) {
            return Some(link);
        }
    }

    // 2. Try C/C++ `#include <header.h>`
    if matches!(lang, Language::C | Language::Cpp) && line_text.trim_start().starts_with("#include")
    {
        if let Some(raw) = extract_delimited_at(line_text, col, '<', '>') {
            if let Some(link) = resolve_path_candidate(&raw, lang, base_dir, workspace_root, true) {
                return Some(link);
            }
        }
    }

    // 3. Try Markdown `[label](path)` or CSS `url(path)`
    if matches!(lang, Language::Markdown | Language::Css) {
        if let Some(raw) = extract_delimited_at(line_text, col, '(', ')') {
            let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
            if let Some(link) =
                resolve_path_candidate(trimmed, lang, base_dir, workspace_root, true)
            {
                return Some(link);
            }
        }
    }

    // 4. Rust `mod foo;` -> `foo.rs` or `foo/mod.rs`
    if lang == Language::Rust {
        let trimmed = line_text.trim();
        if let Some(rest) = trimmed
            .strip_prefix("mod ")
            .or_else(|| trimmed.strip_prefix("pub mod "))
            .or_else(|| trimmed.strip_prefix("pub(crate) mod "))
        {
            let mod_name = rest.trim_end_matches(';').trim();
            if !mod_name.is_empty() && mod_name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                for cand in [
                    base_dir.join(format!("{mod_name}.rs")),
                    base_dir.join(mod_name).join("mod.rs"),
                ] {
                    if cand.is_file() {
                        return Some(ResolvedLink {
                            path: cand,
                            line: None,
                            exists: true,
                            raw_target: mod_name.to_string(),
                        });
                    }
                }
            }
        }
    }

    // 5. Python `from pkg.mod import ...` / `import pkg.mod`
    if lang == Language::Python {
        let trimmed = line_text.trim();
        let mod_spec = trimmed
            .strip_prefix("from ")
            .and_then(|r| r.split_whitespace().next())
            .or_else(|| {
                trimmed
                    .strip_prefix("import ")
                    .and_then(|r| r.split_whitespace().next())
            });
        if let Some(spec) = mod_spec {
            let rel = spec.trim_start_matches('.').replace('.', "/");
            if !rel.is_empty() {
                for root in [base_dir, workspace_root] {
                    for cand in [
                        root.join(format!("{rel}.py")),
                        root.join(&rel).join("__init__.py"),
                    ] {
                        if cand.is_file() {
                            return Some(ResolvedLink {
                                path: cand,
                                line: None,
                                exists: true,
                                raw_target: spec.to_string(),
                            });
                        }
                    }
                }
            }
        }
    }

    // 6. Unquoted path token under cursor (e.g. `src/main.rs:42` or `app.css`)
    if let Some(tok) = extract_path_token_at(line_text, col) {
        if let Some(link) = resolve_path_candidate(&tok, lang, base_dir, workspace_root, false) {
            if link.exists {
                return Some(link);
            }
        }
    }

    None
}

fn extract_delimited_at(line: &str, col: usize, open: char, close: char) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let c = col.min(chars.len().saturating_sub(1));
    let mut left = c;
    let mut found_left = None;
    loop {
        if chars[left] == open && left < c {
            found_left = Some(left);
            break;
        }
        if left == 0 {
            break;
        }
        left -= 1;
    }
    let l = found_left?;
    let mut right = l + 1;
    while right < chars.len() {
        if chars[right] == close {
            if c <= right {
                let inner: String = chars[l + 1..right].iter().collect();
                return Some(inner);
            }
            return None;
        }
        right += 1;
    }
    None
}

fn extract_path_token_at(line: &str, col: usize) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let c = col.min(chars.len().saturating_sub(1));
    let is_path_ch = |ch: char| {
        ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/' | ':' | '\\')
    };
    if !is_path_ch(chars[c]) {
        return None;
    }
    let mut s = c;
    while s > 0 && is_path_ch(chars[s - 1]) {
        s -= 1;
    }
    let mut e = c + 1;
    while e < chars.len() && is_path_ch(chars[e]) {
        e += 1;
    }
    let tok: String = chars[s..e].iter().collect();
    if tok.contains('/') || tok.contains('.') {
        Some(tok)
    } else {
        None
    }
}

fn resolve_path_candidate(
    raw: &str,
    lang: Language,
    base_dir: &Path,
    workspace_root: &Path,
    explicit_quoted: bool,
) -> Option<ResolvedLink> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("mailto:")
        || trimmed.starts_with("data:")
        || trimmed.starts_with("javascript:")
        || trimmed.starts_with('#')
    {
        return None;
    }

    // Strip `?query` and `#fragment`
    let no_query = trimmed
        .split('?')
        .next()
        .unwrap_or(trimmed)
        .split('#')
        .next()
        .unwrap_or(trimmed);

    // Optional `:line` suffix (e.g. `src/main.rs:42`)
    let (path_part, line_num) = if let Some((p, l_str)) = no_query.rsplit_once(':') {
        if let Ok(n) = l_str.parse::<usize>() {
            (p, Some(n.saturating_sub(1)))
        } else {
            (no_query, None)
        }
    } else {
        (no_query, None)
    };

    if path_part.is_empty() {
        return None;
    }

    let mut search_paths: Vec<PathBuf> = Vec::new();
    let p_obj = Path::new(path_part);
    if p_obj.is_absolute() {
        // For web files (`/css/app.css`), check workspace_root first, then filesystem root
        if let Some(stripped) = path_part.strip_prefix('/') {
            search_paths.push(workspace_root.join(stripped));
        }
        search_paths.push(p_obj.to_path_buf());
    } else {
        search_paths.push(base_dir.join(path_part));
        if workspace_root != base_dir {
            search_paths.push(workspace_root.join(path_part));
        }
    }

    // Exact file match
    for cand in &search_paths {
        if cand.is_file() {
            return Some(ResolvedLink {
                path: cand.clone(),
                line: line_num,
                exists: true,
                raw_target: trimmed.to_string(),
            });
        }
    }

    // Extensionless JS/TS/CSS/Python imports (`./utils` -> `./utils.ts`, `./utils/index.ts`, etc.)
    if p_obj.extension().is_none()
        && matches!(
            lang,
            Language::JavaScript | Language::TypeScript | Language::Css | Language::Python
        )
    {
        let exts: &[&str] = match lang {
            Language::JavaScript | Language::TypeScript => &[
                ".ts",
                ".tsx",
                ".js",
                ".jsx",
                ".mjs",
                ".cjs",
                "/index.ts",
                "/index.tsx",
                "/index.js",
                "/index.jsx",
            ],
            Language::Css => &[".css", ".scss", ".less"],
            Language::Python => &[".py", "/__init__.py"],
            _ => &[],
        };
        for base in &search_paths {
            let base_str = base.to_string_lossy();
            for ext in exts {
                let cand = PathBuf::from(format!("{base_str}{ext}"));
                if cand.is_file() {
                    return Some(ResolvedLink {
                        path: cand,
                        line: line_num,
                        exists: true,
                        raw_target: trimmed.to_string(),
                    });
                }
            }
        }
    }

    // If explicitly quoted and looks like a file path with extension (e.g. `href="app.css"`),
    // report the unresolved target so the IDE can show a helpful message instead of failing silently.
    if explicit_quoted
        && (path_part.contains('/') || p_obj.extension().is_some())
        && !path_part.contains(' ')
    {
        return Some(ResolvedLink {
            path: search_paths.into_iter().next().unwrap_or_else(|| PathBuf::from(path_part)),
            line: line_num,
            exists: false,
            raw_target: trimmed.to_string(),
        });
    }

    None
}
