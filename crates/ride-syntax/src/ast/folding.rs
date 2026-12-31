use std::collections::BTreeMap;

use ride_core::Language;
use tree_sitter::{Node, Tree};

use super::{SyntaxTree, split_lines_preserving_empty};

/// Semantic category of a foldable code region.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FoldKind {
    Block,
    Function,
    Class,
    Comment,
    Imports,
    Region,
    Element,
}

/// A 0-indexed inclusive line range (`start_line..=end_line`) that can be folded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FoldRange {
    pub start_line: usize,
    pub end_line: usize,
    pub kind: FoldKind,
}

/// Computes code folding ranges for `source` in `lang`.
///
/// Uses Tree-sitter AST nodes when a grammar is available, and falls back to
/// brace/heading/indentation-based folding otherwise.
pub fn compute_fold_ranges(source: &str, lang: Language) -> Vec<FoldRange> {
    if source.is_empty() {
        return Vec::new();
    }
    let st = SyntaxTree::parse(source, lang);
    st.fold_ranges()
}

pub(crate) fn compute_fold_ranges_from_tree(
    tree: &Tree,
    _source: &str,
    lang: Language,
) -> Vec<FoldRange> {
    let mut by_start: BTreeMap<usize, FoldRange> = BTreeMap::new();
    collect_ast_folds(tree.root_node(), lang, &mut by_start);
    collect_consecutive_groups(tree.root_node(), lang, &mut by_start);

    let mut ranges: Vec<FoldRange> = by_start.into_values().collect();
    ranges.sort_by_key(|r| (r.start_line, r.end_line));
    ranges
}

fn record_fold(by_start: &mut BTreeMap<usize, FoldRange>, start_line: usize, end_line: usize, kind: FoldKind) {
    if end_line <= start_line {
        return;
    }
    by_start
        .entry(start_line)
        .and_modify(|existing| {
            // Prefer wider range if same start line; if equal, prefer more specific semantic kind.
            if end_line > existing.end_line
                || (end_line == existing.end_line && existing.kind == FoldKind::Block)
            {
                *existing = FoldRange {
                    start_line,
                    end_line,
                    kind,
                };
            }
        })
        .or_insert(FoldRange {
            start_line,
            end_line,
            kind,
        });
}

fn classify_fold_node(node: Node<'_>, lang: Language) -> Option<FoldKind> {
    let kind = node.kind();
    match kind {
        // Functions / methods
        "function_item"
        | "function_definition"
        | "function_declaration"
        | "method_definition"
        | "arrow_function"
        | "closure_expression" => Some(FoldKind::Function),

        // Types / classes / modules / impls
        "struct_item"
        | "enum_item"
        | "trait_item"
        | "impl_item"
        | "mod_item"
        | "class_definition"
        | "class_declaration"
        | "interface_declaration"
        | "enum_declaration"
        | "struct_specifier"
        | "enum_specifier"
        | "union_specifier" => Some(FoldKind::Class),

        // Comments
        "block_comment" | "comment" => Some(FoldKind::Comment),

        // HTML / CSS / JSON
        "element" | "script_element" | "style_element" => Some(FoldKind::Element),
        "rule_set" | "media_statement" | "keyframes_statement" | "supports_statement" => {
            Some(FoldKind::Block)
        }
        "object" | "array" => Some(FoldKind::Block),

        // Control flow & general blocks
        "block"
        | "compound_statement"
        | "statement_block"
        | "match_expression"
        | "match_block"
        | "if_expression"
        | "if_statement"
        | "for_expression"
        | "for_statement"
        | "while_expression"
        | "while_statement"
        | "loop_expression"
        | "switch_statement"
        | "try_statement"
        | "with_statement"
        | "macro_definition"
        | "preproc_ifdef"
        | "preproc_if" => {
            // Avoid redundant block fold on the exact same start line as a function/class
            if lang == Language::Python && kind == "block" {
                return None;
            }
            Some(FoldKind::Block)
        }
        _ => None,
    }
}

fn collect_ast_folds(node: Node<'_>, lang: Language, out: &mut BTreeMap<usize, FoldRange>) {
    let start_line = node.start_position().row;
    let end_line = node.end_position().row;

    if end_line > start_line {
        if let Some(fold_kind) = classify_fold_node(node, lang) {
            record_fold(out, start_line, end_line, fold_kind);
        }
    }

    let mut cursor = node.walk();
    if cursor.goto_first_child() {
        loop {
            collect_ast_folds(cursor.node(), lang, out);
            if !cursor.goto_next_sibling() {
                break;
            }
        }
    }
}

/// Groups consecutive single-line imports (`use`, `import`, `#include`) and consecutive line comments.
fn collect_consecutive_groups(
    root: Node<'_>,
    _lang: Language,
    out: &mut BTreeMap<usize, FoldRange>,
) {
    let mut cursor = root.walk();
    if !cursor.goto_first_child() {
        return;
    }

    let mut run_kind: Option<FoldKind> = None;
    let mut run_start = 0usize;
    let mut run_end = 0usize;
    let mut run_count = 0usize;

    let flush = |by_start: &mut BTreeMap<usize, FoldRange>,
                 rk: &mut Option<FoldKind>,
                 rs: usize,
                 re: usize,
                 rc: usize| {
        if let Some(k) = *rk {
            if rc >= 2 && re > rs {
                record_fold(by_start, rs, re, k);
            }
        }
        *rk = None;
    };

    loop {
        let child = cursor.node();
        let ck = match child.kind() {
            "use_declaration" | "import_statement" | "import_from_statement"
            | "preproc_include" => Some(FoldKind::Imports),
            "line_comment" | "comment" => Some(FoldKind::Comment),
            _ => None,
        };
        let s = child.start_position().row;
        let e = child.end_position().row;

        match (run_kind, ck) {
            (Some(prev_k), Some(curr_k)) if prev_k == curr_k && s <= run_end + 1 => {
                run_end = run_end.max(e);
                run_count += 1;
            }
            (_, Some(curr_k)) => {
                flush(out, &mut run_kind, run_start, run_end, run_count);
                run_kind = Some(curr_k);
                run_start = s;
                run_end = e;
                run_count = 1;
            }
            _ => {
                flush(out, &mut run_kind, run_start, run_end, run_count);
                run_count = 0;
            }
        }

        if !cursor.goto_next_sibling() {
            break;
        }
    }
    flush(out, &mut run_kind, run_start, run_end, run_count);
}

/// Fallback folding for languages without a Tree-sitter grammar.
pub(crate) fn compute_fold_ranges_fallback(source: &str, lang: Language) -> Vec<FoldRange> {
    let lines = split_lines_preserving_empty(source);
    if lines.len() < 2 {
        return Vec::new();
    }

    let mut by_start = BTreeMap::new();

    match lang {
        Language::Cpp | Language::Go | Language::Java => {
            collect_brace_folds(&lines, &mut by_start);
        }
        Language::Markdown => {
            collect_markdown_folds(&lines, &mut by_start);
        }
        _ => {
            collect_brace_folds(&lines, &mut by_start);
            if by_start.is_empty() {
                collect_indent_folds(&lines, &mut by_start);
            }
        }
    }

    by_start.into_values().collect()
}

fn collect_brace_folds(lines: &[&str], out: &mut BTreeMap<usize, FoldRange>) {
    let mut stack: Vec<usize> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let mut in_str: Option<u8> = None;
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if let Some(q) = in_str {
                if b == b'\\' {
                    i += 2;
                    continue;
                }
                if b == q {
                    in_str = None;
                }
                i += 1;
                continue;
            }
            if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                break;
            }
            if b == b'"' || b == b'\'' {
                in_str = Some(b);
            } else if b == b'{' {
                stack.push(idx);
            } else if b == b'}' {
                if let Some(start_line) = stack.pop() {
                    if idx > start_line {
                        record_fold(out, start_line, idx, FoldKind::Block);
                    }
                }
            }
            i += 1;
        }
    }
}

fn collect_markdown_folds(lines: &[&str], out: &mut BTreeMap<usize, FoldRange>) {
    // Fenced code blocks + ATX headings
    let mut fence_start: Option<(usize, u8)> = None;
    let mut headings: Vec<(usize, usize)> = Vec::new(); // (line, level)

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if let Some((start, ch)) = fence_start {
            let pat = if ch == b'~' { "~~~" } else { "```" };
            if trimmed.starts_with(pat) {
                record_fold(out, start, idx, FoldKind::Block);
                fence_start = None;
            }
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence_start = Some((idx, trimmed.as_bytes()[0]));
            continue;
        }
        let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&hashes)
            && trimmed
                .as_bytes()
                .get(hashes)
                .is_none_or(|&b| b == b' ' || b == b'\t')
        {
            headings.push((idx, hashes));
        }
    }

    for (i, &(start, level)) in headings.iter().enumerate() {
        let end = headings[i + 1..]
            .iter()
            .find(|&&(_, next_lvl)| next_lvl <= level)
            .map_or(lines.len().saturating_sub(1), |&(next_line, _)| {
                next_line.saturating_sub(1)
            });
        if end > start {
            record_fold(out, start, end, FoldKind::Region);
        }
    }
}

fn collect_indent_folds(lines: &[&str], out: &mut BTreeMap<usize, FoldRange>) {
    let indents: Vec<Option<usize>> = lines
        .iter()
        .map(|l| {
            if l.trim().is_empty() {
                None
            } else {
                Some(l.bytes().take_while(|&b| b == b' ' || b == b'\t').count())
            }
        })
        .collect();

    for i in 0..lines.len() {
        let Some(base) = indents[i] else {
            continue;
        };
        let mut last_child = None;
        for (j, ind) in indents.iter().enumerate().skip(i + 1) {
            match ind {
                Some(indent) if *indent > base => last_child = Some(j),
                Some(_) => break,
                None => {}
            }
        }
        if let Some(end) = last_child {
            if end > i {
                record_fold(out, i, end, FoldKind::Block);
            }
        }
    }
}
