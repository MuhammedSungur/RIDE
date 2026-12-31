use ride_core::Language;
use tree_sitter::{Node, Tree};

use super::{SyntaxTree, split_lines_preserving_empty};

/// Semantic kind of a document outline symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymbolKind {
    Function,
    Method,
    Struct,
    Enum,
    Trait,
    Impl,
    Class,
    Interface,
    TypeAlias,
    Module,
    Constant,
    Variable,
    Key,
    Rule,
    Element,
}

/// A symbol extracted from a source buffer for document outline / breadcrumbs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxSymbol {
    pub name: String,
    pub kind: SymbolKind,
    pub start_line: usize,
    pub end_line: usize,
}

/// Extracts document outline symbols from `source` in `lang`.
///
/// Uses Tree-sitter AST traversal when a grammar is available, and falls back to
/// lightweight structural heuristics otherwise.
pub fn extract_symbols(source: &str, lang: Language) -> Vec<SyntaxSymbol> {
    if source.is_empty() {
        return Vec::new();
    }
    let st = SyntaxTree::parse(source, lang);
    st.extract_symbols()
}

pub(crate) fn extract_symbols_from_tree(
    tree: &Tree,
    source: &str,
    lang: Language,
) -> Vec<SyntaxSymbol> {
    let mut out = Vec::new();
    collect_symbols(tree.root_node(), source, lang, false, &mut out);
    out
}

fn node_text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    let s = node.start_byte().min(source.len());
    let e = node.end_byte().min(source.len());
    if s <= e && source.is_char_boundary(s) && source.is_char_boundary(e) {
        &source[s..e]
    } else {
        ""
    }
}

fn collect_symbols(
    node: Node<'_>,
    source: &str,
    lang: Language,
    in_container: bool,
    out: &mut Vec<SyntaxSymbol>,
) {
    let kind = node.kind();
    let start_line = node.start_position().row;
    let end_line = node.end_position().row;

    let mut enters_container = in_container;

    match lang {
        Language::Rust => match kind {
            "function_item" | "function_signature_item" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: if in_container {
                            SymbolKind::Method
                        } else {
                            SymbolKind::Function
                        },
                        start_line,
                        end_line,
                    });
                }
            }
            "struct_item" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: SymbolKind::Struct,
                        start_line,
                        end_line,
                    });
                }
            }
            "enum_item" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: SymbolKind::Enum,
                        start_line,
                        end_line,
                    });
                }
            }
            "trait_item" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: SymbolKind::Trait,
                        start_line,
                        end_line,
                    });
                    enters_container = true;
                }
            }
            "impl_item" => {
                let target = field_text(node, "type", source).unwrap_or_else(|| "impl".to_string());
                let name = if let Some(tr) = field_text(node, "trait", source) {
                    format!("{tr} for {target}")
                } else {
                    target
                };
                out.push(SyntaxSymbol {
                    name,
                    kind: SymbolKind::Impl,
                    start_line,
                    end_line,
                });
                enters_container = true;
            }
            "mod_item" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: SymbolKind::Module,
                        start_line,
                        end_line,
                    });
                }
            }
            "type_item" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: SymbolKind::TypeAlias,
                        start_line,
                        end_line,
                    });
                }
            }
            "const_item" | "static_item" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: SymbolKind::Constant,
                        start_line,
                        end_line,
                    });
                }
            }
            "macro_definition" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: SymbolKind::Function,
                        start_line,
                        end_line,
                    });
                }
            }
            _ => {}
        },

        Language::Python => match kind {
            "function_definition" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: if in_container {
                            SymbolKind::Method
                        } else {
                            SymbolKind::Function
                        },
                        start_line,
                        end_line,
                    });
                }
            }
            "class_definition" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: SymbolKind::Class,
                        start_line,
                        end_line,
                    });
                    enters_container = true;
                }
            }
            _ => {}
        },

        Language::JavaScript | Language::TypeScript => match kind {
            "function_declaration" | "generator_function_declaration" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: SymbolKind::Function,
                        start_line,
                        end_line,
                    });
                }
            }
            "method_definition" | "method_signature" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: SymbolKind::Method,
                        start_line,
                        end_line,
                    });
                }
            }
            "class_declaration" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: SymbolKind::Class,
                        start_line,
                        end_line,
                    });
                    enters_container = true;
                }
            }
            "interface_declaration" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: SymbolKind::Interface,
                        start_line,
                        end_line,
                    });
                    enters_container = true;
                }
            }
            "type_alias_declaration" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: SymbolKind::TypeAlias,
                        start_line,
                        end_line,
                    });
                }
            }
            "enum_declaration" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: SymbolKind::Enum,
                        start_line,
                        end_line,
                    });
                }
            }
            "variable_declarator" => {
                // Capture `const foo = (...) => ...` or `const foo = function(...) {}`
                if let (Some(name), Some(val)) = (
                    field_text(node, "name", source),
                    node.child_by_field_name("value"),
                ) {
                    if matches!(val.kind(), "arrow_function" | "function_expression" | "function") {
                        out.push(SyntaxSymbol {
                            name,
                            kind: SymbolKind::Function,
                            start_line,
                            end_line,
                        });
                    }
                }
            }
            _ => {}
        },

        Language::C => match kind {
            "function_definition" => {
                if let Some(decl) = node.child_by_field_name("declarator") {
                    if let Some(name) = find_c_declarator_name(decl, source) {
                        out.push(SyntaxSymbol {
                            name,
                            kind: SymbolKind::Function,
                            start_line,
                            end_line,
                        });
                    }
                }
            }
            "struct_specifier" => {
                if node.child_by_field_name("body").is_some() {
                    if let Some(name) = field_text(node, "name", source) {
                        out.push(SyntaxSymbol {
                            name,
                            kind: SymbolKind::Struct,
                            start_line,
                            end_line,
                        });
                    }
                }
            }
            "enum_specifier" => {
                if node.child_by_field_name("body").is_some() {
                    if let Some(name) = field_text(node, "name", source) {
                        out.push(SyntaxSymbol {
                            name,
                            kind: SymbolKind::Enum,
                            start_line,
                            end_line,
                        });
                    }
                }
            }
            "type_definition" => {
                if let Some(decl) = node.child_by_field_name("declarator") {
                    let name = node_text(decl, source).trim().to_string();
                    if !name.is_empty() {
                        out.push(SyntaxSymbol {
                            name,
                            kind: SymbolKind::TypeAlias,
                            start_line,
                            end_line,
                        });
                    }
                }
            }
            "preproc_def" | "preproc_function_def" => {
                if let Some(name) = field_text(node, "name", source) {
                    out.push(SyntaxSymbol {
                        name,
                        kind: SymbolKind::Constant,
                        start_line,
                        end_line,
                    });
                }
            }
            _ => {}
        },

        Language::Json => {
            if kind == "pair" {
                if let Some(key) = node.child_by_field_name("key") {
                    let raw = node_text(key, source);
                    let unquoted = raw.trim_matches('"').to_string();
                    if !unquoted.is_empty() {
                        out.push(SyntaxSymbol {
                            name: unquoted,
                            kind: SymbolKind::Key,
                            start_line,
                            end_line,
                        });
                    }
                }
            }
        }

        Language::Css => match kind {
            "rule_set" => {
                let mut cursor = node.walk();
                if cursor.goto_first_child() {
                    let sel = cursor.node();
                    if sel.kind() == "selectors" {
                        let name = node_text(sel, source).trim().to_string();
                        if !name.is_empty() {
                            out.push(SyntaxSymbol {
                                name,
                                kind: SymbolKind::Rule,
                                start_line,
                                end_line,
                            });
                        }
                    }
                }
            }
            "media_statement" | "keyframes_statement" => {
                let first_line = node_text(node, source)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .trim_end_matches('{')
                    .trim()
                    .to_string();
                if !first_line.is_empty() {
                    out.push(SyntaxSymbol {
                        name: first_line,
                        kind: SymbolKind::Rule,
                        start_line,
                        end_line,
                    });
                }
            }
            _ => {}
        },

        Language::Html => {
            if matches!(kind, "element" | "script_element" | "style_element") {
                if let Some(tag) = extract_html_symbol_name(node, source) {
                    out.push(SyntaxSymbol {
                        name: tag,
                        kind: SymbolKind::Element,
                        start_line,
                        end_line,
                    });
                }
            }
        }

        _ => {}
    }

    let mut cursor = node.walk();
    if cursor.goto_first_child() {
        loop {
            collect_symbols(cursor.node(), source, lang, enters_container, out);
            if !cursor.goto_next_sibling() {
                break;
            }
        }
    }
}

fn field_text(node: Node<'_>, field: &str, source: &str) -> Option<String> {
    let child = node.child_by_field_name(field)?;
    let text = node_text(child, source).trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

fn find_c_declarator_name(node: Node<'_>, source: &str) -> Option<String> {
    if node.kind() == "identifier" {
        let t = node_text(node, source).trim();
        return if t.is_empty() {
            None
        } else {
            Some(t.to_string())
        };
    }
    if let Some(inner) = node.child_by_field_name("declarator") {
        if let Some(found) = find_c_declarator_name(inner, source) {
            return Some(found);
        }
    }
    let mut cursor = node.walk();
    if cursor.goto_first_child() {
        loop {
            if let Some(found) = find_c_declarator_name(cursor.node(), source) {
                return Some(found);
            }
            if !cursor.goto_next_sibling() {
                break;
            }
        }
    }
    None
}

fn extract_html_symbol_name(node: Node<'_>, source: &str) -> Option<String> {
    let mut cursor = node.walk();
    if !cursor.goto_first_child() {
        return None;
    }
    let start_tag = cursor.node();
    if !matches!(start_tag.kind(), "start_tag" | "self_closing_tag") {
        return None;
    }

    let mut tag_name = None;
    let mut id_attr = None;

    let mut tc = start_tag.walk();
    if tc.goto_first_child() {
        loop {
            let ch = tc.node();
            if ch.kind() == "tag_name" {
                tag_name = Some(node_text(ch, source).to_ascii_lowercase());
            } else if ch.kind() == "attribute" {
                let mut ac = ch.walk();
                let mut attr_key = None;
                let mut attr_val = None;
                if ac.goto_first_child() {
                    loop {
                        let ach = ac.node();
                        match ach.kind() {
                            "attribute_name" => {
                                attr_key = Some(node_text(ach, source).to_ascii_lowercase());
                            }
                            "quoted_attribute_value" | "attribute_value" => {
                                attr_val = Some(
                                    node_text(ach, source)
                                        .trim_matches(|c| c == '"' || c == '\'')
                                        .to_string(),
                                );
                            }
                            _ => {}
                        }
                        if !ac.goto_next_sibling() {
                            break;
                        }
                    }
                }
                if attr_key.as_deref() == Some("id") {
                    id_attr = attr_val;
                }
            }
            if !tc.goto_next_sibling() {
                break;
            }
        }
    }

    let tag = tag_name?;
    if let Some(id) = id_attr {
        return Some(format!("{tag}#{id}"));
    }
    if matches!(
        tag.as_str(),
        "html"
            | "head"
            | "body"
            | "header"
            | "nav"
            | "main"
            | "section"
            | "article"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "script"
            | "style"
    ) {
        return Some(tag);
    }
    None
}

/// Fallback symbol extraction for languages without a Tree-sitter grammar.
pub(crate) fn extract_symbols_fallback(source: &str, lang: Language) -> Vec<SyntaxSymbol> {
    let lines = split_lines_preserving_empty(source);
    let mut out = Vec::new();

    match lang {
        Language::Markdown => {
            for (i, line) in lines.iter().enumerate() {
                let trimmed = line.trim_start();
                let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
                if (1..=6).contains(&hashes)
                    && trimmed
                        .as_bytes()
                        .get(hashes)
                        .is_some_and(|&b| b == b' ' || b == b'\t')
                {
                    let title = trimmed[hashes..].trim().to_string();
                    if !title.is_empty() {
                        out.push(SyntaxSymbol {
                            name: title,
                            kind: SymbolKind::Module,
                            start_line: i,
                            end_line: i,
                        });
                    }
                }
            }
        }
        Language::Toml => {
            for (i, line) in lines.iter().enumerate() {
                let trimmed = line.trim();
                if trimmed.starts_with('[') && trimmed.ends_with(']') {
                    let name = trimmed.trim_matches(|c| c == '[' || c == ']').trim().to_string();
                    if !name.is_empty() {
                        out.push(SyntaxSymbol {
                            name,
                            kind: SymbolKind::Module,
                            start_line: i,
                            end_line: i,
                        });
                    }
                }
            }
        }
        Language::Go => {
            for (i, line) in lines.iter().enumerate() {
                let trimmed = line.trim_start();
                if let Some(rest) = trimmed.strip_prefix("func ") {
                    let rest = if rest.starts_with('(') {
                        rest.find(')').map_or(rest, |idx| rest[idx + 1..].trim_start())
                    } else {
                        rest
                    };
                    let name: String = rest
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    if !name.is_empty() {
                        out.push(SyntaxSymbol {
                            name,
                            kind: SymbolKind::Function,
                            start_line: i,
                            end_line: i,
                        });
                    }
                } else if let Some(rest) = trimmed.strip_prefix("type ") {
                    let name: String = rest
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    if !name.is_empty() {
                        let kind = if rest.contains("interface") {
                            SymbolKind::Interface
                        } else if rest.contains("struct") {
                            SymbolKind::Struct
                        } else {
                            SymbolKind::TypeAlias
                        };
                        out.push(SyntaxSymbol {
                            name,
                            kind,
                            start_line: i,
                            end_line: i,
                        });
                    }
                }
            }
        }
        Language::Shell => {
            for (i, line) in lines.iter().enumerate() {
                let trimmed = line.trim_start();
                let candidate = trimmed.strip_prefix("function ").unwrap_or(trimmed);
                if let Some(paren_idx) = candidate.find("()") {
                    let name = candidate[..paren_idx].trim();
                    if !name.is_empty()
                        && name
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                    {
                        out.push(SyntaxSymbol {
                            name: name.to_string(),
                            kind: SymbolKind::Function,
                            start_line: i,
                            end_line: i,
                        });
                    }
                }
            }
        }
        _ => {}
    }

    out
}
