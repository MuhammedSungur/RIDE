use ride_core::Language;
use tree_sitter::{Node, Tree};

use crate::{HighlightSpan, TokenKind, coalesce};

use super::{SyntaxTree, split_lines_preserving_empty};

#[derive(Debug, Clone, Copy)]
struct ByteSpan {
    start: usize,
    end: usize,
    kind: TokenKind,
}

/// Highlights an entire source string into per-line `HighlightSpan` vectors.
///
/// Uses Tree-sitter AST highlighting when a grammar is available for `lang`,
/// and falls back to the stateful lexer otherwise.
pub fn highlight_document_ast(source: &str, lang: Language) -> Vec<Vec<HighlightSpan>> {
    if source.is_empty() {
        return Vec::new();
    }
    let st = SyntaxTree::parse(source, lang);
    st.highlight_lines()
}

/// Highlights a slice of lines using Tree-sitter when supported, falling back to the stateful lexer.
pub(crate) fn highlight_lines_with_ast(lines: &[&str], lang: Language) -> Vec<Vec<HighlightSpan>> {
    if lines.is_empty() {
        return Vec::new();
    }
    let joined = lines.join("\n");
    let st = SyntaxTree::parse(&joined, lang);
    let mut result = st.highlight_lines();
    result.resize_with(lines.len(), Vec::new);
    result
}

/// Highlights every line of `source` using a pre-parsed Tree-sitter `Tree`.
pub(crate) fn highlight_tree_lines(
    tree: &Tree,
    source: &str,
    lang: Language,
) -> Vec<Vec<HighlightSpan>> {
    if source.is_empty() {
        return Vec::new();
    }
    let mut raw_spans = Vec::new();
    collect_node_spans(tree.root_node(), source, lang, 0, &mut raw_spans);

    // Sort by start byte (preserve emission order for ties) and slice per line.
    raw_spans.sort_by_key(|s| (s.start, s.end));
    slice_spans_into_lines(source, &raw_spans)
}

fn collect_node_spans(
    node: Node<'_>,
    source: &str,
    lang: Language,
    base_offset: usize,
    out: &mut Vec<ByteSpan>,
) {
    let start = node.start_byte();
    let end = node.end_byte();
    if start >= end || end > source.len() {
        return;
    }

    let kind = node.kind();

    // 1. Atomic / whole-node tokens that should not be descended into.
    match kind {
        "line_comment" | "block_comment" | "comment" => {
            out.push(ByteSpan {
                start: base_offset + start,
                end: base_offset + end,
                kind: TokenKind::Comment,
            });
            return;
        }
        "char_literal"
        | "raw_string_literal"
        | "system_lib_string"
        | "regex"
        | "string_value"
        | "quoted_attribute_value"
        | "attribute_value" => {
            out.push(ByteSpan {
                start: base_offset + start,
                end: base_offset + end,
                kind: TokenKind::String,
            });
            return;
        }
        "string_literal" => {
            out.push(ByteSpan {
                start: base_offset + start,
                end: base_offset + end,
                kind: TokenKind::String,
            });
            return;
        }
        "string" => {
            // JSON object keys vs values
            if lang == Language::Json {
                if let Some(parent) = node.parent() {
                    if parent.kind() == "pair"
                        && parent.child_by_field_name("key").is_some_and(|k| k.id() == node.id())
                    {
                        out.push(ByteSpan {
                            start: base_offset + start,
                            end: base_offset + end,
                            kind: TokenKind::Attribute,
                        });
                        return;
                    }
                }
            }
            // Python f-strings contain `interpolation` children; descend so expressions inside `{...}` highlight.
            if lang == Language::Python && has_child_of_kind(node, "interpolation") {
                descend_children(node, source, lang, base_offset, out);
                return;
            }
            out.push(ByteSpan {
                start: base_offset + start,
                end: base_offset + end,
                kind: TokenKind::String,
            });
            return;
        }
        "template_string" => {
            // JS/TS template literals may contain `${...}` (`template_substitution`).
            if has_child_of_kind(node, "template_substitution") {
                descend_children(node, source, lang, base_offset, out);
                return;
            }
            out.push(ByteSpan {
                start: base_offset + start,
                end: base_offset + end,
                kind: TokenKind::String,
            });
            return;
        }
        "string_fragment" | "string_start" | "string_content" | "string_end"
        | "escape_sequence" => {
            out.push(ByteSpan {
                start: base_offset + start,
                end: base_offset + end,
                kind: TokenKind::String,
            });
            return;
        }
        "integer_literal"
        | "float_literal"
        | "number_literal"
        | "number"
        | "integer"
        | "float"
        | "integer_value"
        | "float_value"
        | "color_value" => {
            out.push(ByteSpan {
                start: base_offset + start,
                end: base_offset + end,
                kind: TokenKind::Number,
            });
            return;
        }
        "attribute_item" | "inner_attribute_item" | "lifetime" | "decorator" | "doctype"
        | "entity" => {
            out.push(ByteSpan {
                start: base_offset + start,
                end: base_offset + end,
                kind: TokenKind::Attribute,
            });
            return;
        }
        "raw_text" if lang == Language::Html => {
            // Embedded <script> (JS) or <style> (CSS) inside HTML!
            if let Some(parent) = node.parent() {
                let embedded_lang = match parent.kind() {
                    "script_element" => Some(Language::JavaScript),
                    "style_element" => Some(Language::Css),
                    _ => None,
                };
                if let Some(emb) = embedded_lang {
                    let sub_src = &source[start..end];
                    let sub_tree = SyntaxTree::parse(sub_src, emb);
                    if let Some(raw) = sub_tree.raw_tree() {
                        collect_node_spans(raw.root_node(), sub_src, emb, base_offset + start, out);
                        return;
                    }
                }
            }
            out.push(ByteSpan {
                start: base_offset + start,
                end: base_offset + end,
                kind: TokenKind::Plain,
            });
            return;
        }
        _ => {}
    }

    // 2. If node has children, descend into them.
    if node.child_count() > 0 {
        descend_children(node, source, lang, base_offset, out);
        return;
    }

    // 3. Leaf node classification.
    let token_kind = classify_leaf(node, source, lang);
    out.push(ByteSpan {
        start: base_offset + start,
        end: base_offset + end,
        kind: token_kind,
    });
}

fn descend_children(
    node: Node<'_>,
    source: &str,
    lang: Language,
    base_offset: usize,
    out: &mut Vec<ByteSpan>,
) {
    let mut cursor = node.walk();
    if cursor.goto_first_child() {
        loop {
            collect_node_spans(cursor.node(), source, lang, base_offset, out);
            if !cursor.goto_next_sibling() {
                break;
            }
        }
    }
}

fn has_child_of_kind(node: Node<'_>, target: &str) -> bool {
    let mut cursor = node.walk();
    if cursor.goto_first_child() {
        loop {
            if cursor.node().kind() == target {
                return true;
            }
            if !cursor.goto_next_sibling() {
                break;
            }
        }
    }
    false
}

fn classify_leaf(node: Node<'_>, source: &str, lang: Language) -> TokenKind {
    let kind = node.kind();
    let text = &source[node.start_byte()..node.end_byte()];

    // Language-specific named leaf kinds
    match kind {
        "true" | "false" | "none" | "null" | "undefined" | "boolean_literal" | "self" | "super"
        | "crate" | "this" | "mutable_specifier" | "storage_class_specifier" | "type_qualifier" => {
            return TokenKind::Keyword;
        }
        "type_identifier"
        | "primitive_type"
        | "predefined_type"
        | "sized_type_specifier"
        | "builtin_type"
        | "self_type" => {
            return TokenKind::TypeName;
        }
        "tag_name" => return TokenKind::Keyword,
        "attribute_name" | "at_keyword" | "property_name" => return TokenKind::Attribute,
        "class_name" | "id_name" | "namespace_name" => return TokenKind::TypeName,
        "function_name" => return TokenKind::Function,
        "unit" => return TokenKind::Number,
        "preproc_directive" | "#include" | "#define" | "#ifdef" | "#ifndef" | "#if" | "#else"
        | "#elif" | "#endif" | "#undef" | "#pragma" => return TokenKind::Attribute,
        _ => {}
    }

    // Anonymous (unnamed) leaves: keywords vs punctuation vs operators
    if !node.is_named() {
        if text == "`" {
            return TokenKind::String;
        }
        if text.starts_with('#') && text.len() > 1 {
            return TokenKind::Attribute;
        }
        if let Some(first) = text.chars().next() {
            if first.is_ascii_alphabetic() || first == '_' {
                return TokenKind::Keyword;
            }
            if matches!(
                text,
                "(" | ")"
                    | "["
                    | "]"
                    | "{"
                    | "}"
                    | ","
                    | ";"
                    | "."
                    | ":"
                    | "::"
                    | "</"
                    | "/>"
                    | "${"
            ) {
                return TokenKind::Punctuation;
            }
            if lang == Language::Html && matches!(text, "<" | ">") {
                return TokenKind::Punctuation;
            }
            if is_operator_text(text) {
                return TokenKind::Operator;
            }
            return TokenKind::Punctuation;
        }
    }

    // Contextual identifier classification using parent node
    if matches!(
        kind,
        "identifier" | "field_identifier" | "property_identifier" | "shorthand_property_identifier"
    ) {
        if let Some(parent) = node.parent() {
            let pkind = parent.kind();
            match pkind {
                // Function / method definitions
                "function_item"
                | "function_signature_item"
                | "function_definition"
                | "function_declaration"
                | "method_definition"
                | "method_signature" => {
                    if parent
                        .child_by_field_name("name")
                        .is_some_and(|n| n.id() == node.id())
                    {
                        return TokenKind::Function;
                    }
                }
                "function_declarator" => {
                    if parent
                        .child_by_field_name("declarator")
                        .is_some_and(|n| n.id() == node.id())
                    {
                        return TokenKind::Function;
                    }
                }
                // Function / method calls
                "call_expression" | "call" => {
                    if parent
                        .child_by_field_name("function")
                        .is_some_and(|n| n.id() == node.id())
                    {
                        return TokenKind::Function;
                    }
                }
                "field_expression" | "member_expression" | "attribute" => {
                    // Check if this member access is the callee of a call expression
                    if let Some(gp) = parent.parent() {
                        if matches!(gp.kind(), "call_expression" | "call")
                            && gp
                                .child_by_field_name("function")
                                .is_some_and(|f| f.id() == parent.id())
                        {
                            // Highlight the rightmost property/field as Function
                            if parent
                                .child_by_field_name("field")
                                .or_else(|| parent.child_by_field_name("property"))
                                .or_else(|| parent.child_by_field_name("attribute"))
                                .is_some_and(|f| f.id() == node.id())
                            {
                                return TokenKind::Function;
                            }
                        }
                    }
                }
                // Rust macros
                "macro_invocation" | "macro_definition" => {
                    if parent
                        .child_by_field_name("macro")
                        .or_else(|| parent.child_by_field_name("name"))
                        .is_some_and(|n| n.id() == node.id())
                    {
                        return TokenKind::Function;
                    }
                }
                // Type / class / struct / enum / trait / interface definitions
                "class_definition"
                | "class_declaration"
                | "interface_declaration"
                | "type_alias_declaration"
                | "struct_item"
                | "enum_item"
                | "trait_item"
                | "type_item"
                | "struct_specifier"
                | "enum_specifier" => {
                    if parent
                        .child_by_field_name("name")
                        .is_some_and(|n| n.id() == node.id())
                    {
                        return TokenKind::TypeName;
                    }
                }
                // Python type annotations: `x: str`
                "type" => return TokenKind::TypeName,
                // Preprocessor macro name
                "preproc_def" | "preproc_function_def" => {
                    if parent
                        .child_by_field_name("name")
                        .is_some_and(|n| n.id() == node.id())
                    {
                        return TokenKind::Attribute;
                    }
                }
                _ => {}
            }
        }

        // Builtin type / PascalCase heuristic for identifiers
        if is_builtin_type_name(lang, text) {
            return TokenKind::TypeName;
        }
        if matches!(
            lang,
            Language::Rust | Language::Python | Language::JavaScript | Language::TypeScript
        ) && text.chars().next().is_some_and(|c| c.is_ascii_uppercase())
            && text.chars().any(|c| c.is_ascii_lowercase())
        {
            return TokenKind::TypeName;
        }
    }

    TokenKind::Plain
}

fn is_operator_text(text: &str) -> bool {
    text.bytes().all(|b| {
        matches!(
            b,
            b'+' | b'-'
                | b'*'
                | b'/'
                | b'%'
                | b'='
                | b'!'
                | b'<'
                | b'>'
                | b'&'
                | b'|'
                | b'^'
                | b'~'
                | b'?'
                | b'@'
        )
    })
}

fn is_builtin_type_name(lang: Language, text: &str) -> bool {
    match lang {
        Language::Python => matches!(
            text,
            "int"
                | "float"
                | "str"
                | "bool"
                | "list"
                | "dict"
                | "set"
                | "tuple"
                | "bytes"
                | "object"
                | "Any"
                | "Optional"
                | "List"
                | "Dict"
        ),
        Language::Rust => matches!(
            text,
            "String" | "Vec" | "Option" | "Result" | "Box" | "Arc" | "Rc" | "HashMap" | "HashSet"
        ),
        Language::JavaScript | Language::TypeScript => matches!(
            text,
            "Promise" | "Array" | "Object" | "Map" | "Set" | "RegExp" | "Date" | "Error" | "Symbol"
        ),
        _ => false,
    }
}

/// Maps sorted document-wide `ByteSpan`s into per-line `HighlightSpan` vectors,
/// filling gaps with `TokenKind::Plain` and coalescing adjacent equal kinds.
fn slice_spans_into_lines(source: &str, spans: &[ByteSpan]) -> Vec<Vec<HighlightSpan>> {
    let lines = split_lines_preserving_empty(source);
    let mut result = Vec::with_capacity(lines.len());

    // Compute exact byte start/end of each line in `source` (excluding `\r` and `\n`).
    let mut line_ranges = Vec::with_capacity(lines.len());
    let mut offset = 0usize;
    for raw_line in source.split('\n') {
        let content = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        line_ranges.push((offset, offset + content.len()));
        offset += raw_line.len() + 1;
    }

    let mut span_idx = 0usize;
    for &(line_start, line_end) in &line_ranges {
        let line_len = line_end - line_start;
        if line_len == 0 {
            result.push(Vec::new());
            continue;
        }

        // Advance past spans that end at or before this line starts.
        while span_idx < spans.len() && spans[span_idx].end <= line_start {
            span_idx += 1;
        }

        let mut line_spans = Vec::new();
        let mut cursor = line_start;
        let mut j = span_idx;

        while j < spans.len() && spans[j].start < line_end {
            let sp = spans[j];
            let s = sp.start.max(cursor);
            let e = sp.end.min(line_end);

            if s > cursor {
                line_spans.push(HighlightSpan {
                    start: cursor - line_start,
                    end: s - line_start,
                    kind: TokenKind::Plain,
                });
            }
            if e > s {
                line_spans.push(HighlightSpan {
                    start: s - line_start,
                    end: e - line_start,
                    kind: sp.kind,
                });
                cursor = e;
            }
            j += 1;
        }

        if cursor < line_end {
            line_spans.push(HighlightSpan {
                start: cursor - line_start,
                end: line_end - line_start,
                kind: TokenKind::Plain,
            });
        }

        result.push(coalesce(line_spans));
    }

    result
}
