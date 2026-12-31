use crate::types::{
    CodeAction, Diagnostic, DocumentSymbol, Location, LspPosition, LspRange, SymbolKind, TextEdit,
    WorkspaceEdit, WorkspaceSymbol,
};
use ride_core::Language;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn is_ident_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn ident_at(text: &str, line: usize, col: usize) -> Option<String> {
    let line_str = text.lines().nth(line)?;
    let chars: Vec<char> = line_str.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let idx = if col < chars.len() && is_ident_char(chars[col]) {
        col
    } else if col > 0 && col - 1 < chars.len() && is_ident_char(chars[col - 1]) {
        col - 1
    } else {
        return None;
    };
    let mut start = idx;
    while start > 0 && is_ident_char(chars[start - 1]) {
        start -= 1;
    }
    let mut end = idx + 1;
    while end < chars.len() && is_ident_char(chars[end]) {
        end += 1;
    }
    let word: String = chars[start..end].iter().collect();
    (!word.is_empty() && !word.chars().all(|c| c.is_ascii_digit())).then_some(word)
}

/// Local fallback for `textDocument/references`: finds all whole-word occurrences of the
/// identifier at `(line, col)` in `text`.
pub fn local_references(
    path: &Path,
    _lang: Language,
    text: &str,
    line: usize,
    col: usize,
) -> Vec<Location> {
    let Some(target) = ident_at(text, line, col) else {
        return Vec::new();
    };
    let target_chars: Vec<char> = target.chars().collect();
    let tlen = target_chars.len();
    let mut out = Vec::new();

    for (line_idx, l) in text.lines().enumerate() {
        let chars: Vec<char> = l.chars().collect();
        let mut i = 0;
        while i + tlen <= chars.len() {
            if chars[i..i + tlen] == target_chars[..] {
                let left_ok = i == 0 || !is_ident_char(chars[i - 1]);
                let right_ok = i + tlen == chars.len() || !is_ident_char(chars[i + tlen]);
                if left_ok && right_ok {
                    out.push(Location {
                        path: path.to_path_buf(),
                        range: LspRange::new(
                            LspPosition::new(line_idx, i),
                            LspPosition::new(line_idx, i + tlen),
                        ),
                    });
                    i += tlen;
                    continue;
                }
            }
            i += 1;
        }
    }
    out
}

/// Local fallback for `textDocument/rename`: builds a `WorkspaceEdit` renaming all whole-word
/// occurrences of the identifier at `(line, col)` in `text`.
pub fn local_rename(
    path: &Path,
    lang: Language,
    text: &str,
    line: usize,
    col: usize,
    new_name: &str,
) -> Option<WorkspaceEdit> {
    if new_name.trim().is_empty() {
        return None;
    }
    let refs = local_references(path, lang, text, line, col);
    if refs.is_empty() {
        return None;
    }
    let edits: Vec<TextEdit> = refs
        .into_iter()
        .map(|loc| TextEdit {
            range: loc.range,
            new_text: new_name.to_string(),
        })
        .collect();
    let mut changes = HashMap::new();
    changes.insert(path.to_path_buf(), edits);
    Some(WorkspaceEdit { changes })
}

fn ranges_overlap(a: LspRange, b: LspRange) -> bool {
    let a_start = (a.start.line, a.start.character);
    let a_end = (a.end.line, a.end.character);
    let b_start = (b.start.line, b.start.character);
    let b_end = (b.end.line, b.end.character);
    a_start <= b_end && b_start <= a_end
}

/// Local fallback for `textDocument/codeAction`: creates Quick Fix actions from diagnostics that
/// carry a typo suggestion overlapping `range`.
pub fn local_code_actions(
    path: &Path,
    diagnostics: &[Diagnostic],
    range: LspRange,
) -> Vec<CodeAction> {
    let mut actions = Vec::new();
    for d in diagnostics {
        let diag_range = LspRange::new(
            LspPosition::new(d.line, d.start_col),
            LspPosition::new(d.line, d.end_col),
        );
        if !ranges_overlap(diag_range, range) {
            continue;
        }
        if let Some(ref sug) = d.suggestion {
            let mut changes = HashMap::new();
            changes.insert(
                path.to_path_buf(),
                vec![TextEdit {
                    range: diag_range,
                    new_text: sug.clone(),
                }],
            );
            actions.push(CodeAction {
                title: format!("Replace with '{sug}'"),
                kind: Some("quickfix".to_string()),
                is_preferred: true,
                edit: Some(WorkspaceEdit { changes }),
                command: None,
            });
        }
    }
    actions
}

fn extract_ident_after(line: &str, keyword: &str) -> Option<(String, usize)> {
    let trimmed_start = line.len() - line.trim_start().len();
    let rest = &line[trimmed_start..];
    let after_kw = rest.strip_prefix(keyword)?;
    let first = after_kw.chars().next()?;
    if !first.is_whitespace() {
        return None;
    }
    let trimmed_after = after_kw.trim_start();
    let name: String = trimmed_after
        .chars()
        .take_while(|c| is_ident_char(*c))
        .collect();
    if name.is_empty() {
        return None;
    }
    let name_byte_offset =
        trimmed_start + keyword.len() + (after_kw.len() - trimmed_after.len());
    let name_col = line[..name_byte_offset].chars().count();
    Some((name, name_col))
}

fn strip_leading_modifiers(s: &str, modifiers: &[&str]) -> String {
    let mut cur = s.trim_start();
    loop {
        let mut matched = false;
        for m in modifiers {
            if let Some(rest) = cur.strip_prefix(m) {
                if rest.starts_with(char::is_whitespace) || rest.starts_with('(') {
                    // Handle Rust `pub(crate)` style visibility
                    if *m == "pub" && rest.starts_with('(') {
                        if let Some(close) = rest.find(')') {
                            cur = rest[close + 1..].trim_start();
                            matched = true;
                            break;
                        }
                    } else {
                        cur = rest.trim_start();
                        matched = true;
                        break;
                    }
                }
            }
        }
        if !matched {
            break;
        }
    }
    cur.to_string()
}

/// Local fallback for `textDocument/documentSymbol`: extracts top-level & nested declarations
/// across common languages.
pub fn local_document_symbols(lang: Language, text: &str) -> Vec<DocumentSymbol> {
    let mut symbols = Vec::new();
    for (line_idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("//")
            || trimmed.starts_with('#') && lang != Language::Markdown
            || trimmed.starts_with("/*")
            || trimmed.starts_with('*')
        {
            continue;
        }
        let line_chars = line.chars().count();
        let make_sym = |name: String, kind: SymbolKind, col: usize| -> DocumentSymbol {
            let name_len = name.chars().count();
            DocumentSymbol {
                name,
                detail: None,
                kind,
                range: LspRange::new(
                    LspPosition::new(line_idx, 0),
                    LspPosition::new(line_idx, line_chars),
                ),
                selection_range: LspRange::new(
                    LspPosition::new(line_idx, col),
                    LspPosition::new(line_idx, col + name_len),
                ),
                children: Vec::new(),
            }
        };

        match lang {
            Language::Rust => {
                let norm = strip_leading_modifiers(
                    trimmed,
                    &["pub", "async", "unsafe", "const", "extern"],
                );
                let pairs = [
                    ("fn", SymbolKind::Function),
                    ("struct", SymbolKind::Struct),
                    ("enum", SymbolKind::Enum),
                    ("trait", SymbolKind::Interface),
                    ("mod", SymbolKind::Module),
                    ("type", SymbolKind::TypeParameter),
                    ("const", SymbolKind::Constant),
                    ("static", SymbolKind::Variable),
                ];
                for (kw, kind) in pairs {
                    if let Some((name, _)) = extract_ident_after(&norm, kw) {
                        let col = line.find(&name).map(|b| line[..b].chars().count()).unwrap_or(0);
                        symbols.push(make_sym(name, kind, col));
                        break;
                    }
                }
            }
            Language::Python => {
                let norm = strip_leading_modifiers(trimmed, &["async"]);
                if let Some((name, _)) = extract_ident_after(&norm, "def") {
                    let col = line.find(&name).map(|b| line[..b].chars().count()).unwrap_or(0);
                    symbols.push(make_sym(name, SymbolKind::Function, col));
                } else if let Some((name, _)) = extract_ident_after(&norm, "class") {
                    let col = line.find(&name).map(|b| line[..b].chars().count()).unwrap_or(0);
                    symbols.push(make_sym(name, SymbolKind::Class, col));
                }
            }
            Language::JavaScript | Language::TypeScript => {
                let norm = strip_leading_modifiers(
                    trimmed,
                    &["export", "default", "async", "declare", "abstract"],
                );
                let pairs = [
                    ("function", SymbolKind::Function),
                    ("class", SymbolKind::Class),
                    ("interface", SymbolKind::Interface),
                    ("type", SymbolKind::TypeParameter),
                    ("enum", SymbolKind::Enum),
                ];
                for (kw, kind) in pairs {
                    if let Some((name, _)) = extract_ident_after(&norm, kw) {
                        let col = line.find(&name).map(|b| line[..b].chars().count()).unwrap_or(0);
                        symbols.push(make_sym(name, kind, col));
                        break;
                    }
                }
            }
            Language::Go => {
                if let Some((name, col)) = extract_ident_after(line, "func") {
                    symbols.push(make_sym(name, SymbolKind::Function, col));
                } else if let Some((name, col)) = extract_ident_after(line, "type") {
                    let kind = if trimmed.contains("struct") {
                        SymbolKind::Struct
                    } else if trimmed.contains("interface") {
                        SymbolKind::Interface
                    } else {
                        SymbolKind::TypeParameter
                    };
                    symbols.push(make_sym(name, kind, col));
                }
            }
            Language::Java => {
                let norm = strip_leading_modifiers(
                    trimmed,
                    &["public", "private", "protected", "static", "final", "abstract"],
                );
                let pairs = [
                    ("class", SymbolKind::Class),
                    ("interface", SymbolKind::Interface),
                    ("enum", SymbolKind::Enum),
                    ("record", SymbolKind::Struct),
                ];
                for (kw, kind) in pairs {
                    if let Some((name, _)) = extract_ident_after(&norm, kw) {
                        let col = line.find(&name).map(|b| line[..b].chars().count()).unwrap_or(0);
                        symbols.push(make_sym(name, kind, col));
                        break;
                    }
                }
            }
            Language::C | Language::Cpp => {
                let pairs = [
                    ("struct", SymbolKind::Struct),
                    ("class", SymbolKind::Class),
                    ("enum", SymbolKind::Enum),
                    ("namespace", SymbolKind::Namespace),
                ];
                for (kw, kind) in pairs {
                    if let Some((name, col)) = extract_ident_after(line, kw) {
                        symbols.push(make_sym(name, kind, col));
                        break;
                    }
                }
            }
            Language::Markdown => {
                if trimmed.starts_with('#') {
                    let title = trimmed.trim_start_matches('#').trim();
                    if !title.is_empty() {
                        let col = line.find(title).map(|b| line[..b].chars().count()).unwrap_or(0);
                        symbols.push(make_sym(title.to_string(), SymbolKind::String, col));
                    }
                }
            }
            Language::Toml => {
                if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() > 2 {
                    let name = trimmed.trim_matches(|c| c == '[' || c == ']').trim();
                    if !name.is_empty() {
                        symbols.push(make_sym(name.to_string(), SymbolKind::Namespace, 1));
                    }
                }
            }
            _ => {}
        }
    }
    symbols
}

/// Local fallback for `workspace/symbol`: searches symbols across open documents matching `query`.
pub fn local_workspace_symbols(
    query: &str,
    open_docs: &HashMap<PathBuf, (Language, String)>,
) -> Vec<WorkspaceSymbol> {
    let q = query.trim().to_lowercase();
    let mut out = Vec::new();
    for (path, (lang, text)) in open_docs {
        for sym in local_document_symbols(*lang, text) {
            if q.is_empty() || sym.name.to_lowercase().contains(&q) {
                out.push(WorkspaceSymbol {
                    name: sym.name,
                    kind: sym.kind,
                    container_name: path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|s| s.to_string()),
                    location: Location {
                        path: path.clone(),
                        range: sym.selection_range,
                    },
                });
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}
