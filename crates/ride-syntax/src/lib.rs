pub mod ast;

pub use ast::{
    AstEngine, FoldKind, FoldRange, SymbolKind, SyntaxSymbol, SyntaxTree, TextEdit, TextPoint,
    byte_to_point, compute_fold_ranges, expand_selection, expand_selection_lines, extract_symbols,
    has_tree_sitter_grammar, highlight_document_ast, point_to_byte, shrink_selection,
    shrink_selection_lines,
};

use ride_core::{Color, Language, SyntaxColors};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Plain,
    Keyword,
    TypeName,
    Function,
    String,
    Number,
    Comment,
    Operator,
    Attribute,
    Punctuation,
}

impl TokenKind {
    pub fn color(self, colors: &SyntaxColors) -> Color {
        match self {
            Self::Plain => colors.plain,
            Self::Keyword => colors.keyword,
            Self::TypeName => colors.type_name,
            Self::Function => colors.function,
            Self::String => colors.string,
            Self::Number => colors.number,
            Self::Comment => colors.comment,
            Self::Operator => colors.operator,
            Self::Attribute => colors.attribute,
            Self::Punctuation => colors.punctuation,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightSpan {
    pub start: usize,
    pub end: usize,
    pub kind: TokenKind,
}

/// Cross-line lexer state for accurate multiline comments, strings, heredocs, and embedded languages.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LexState {
    #[default]
    Normal,
    /// C-style `/* ... */` block comment with nesting depth (Rust supports nested block comments).
    BlockComment(usize),
    /// Triple-quoted multiline string (`"""` or `'''`) in Python, Java, TOML.
    TripleQuote(u8),
    /// Multiline backtick string (JS/TS template literal, Go raw string).
    BacktickString,
    /// Rust raw string `r#"..."#` storing the number of `#` delimiters.
    RustRawString(usize),
    /// C++ raw string `R"delim(...)delim"` storing the closing delimiter `")delim"`.
    CppRawString(String),
    /// HTML multiline comment `<!-- ... -->`.
    HtmlComment,
    /// HTML multiline opening tag `<input\n  type="text">`.
    HtmlTag,
    /// Embedded `<script>` (JS) or `<style>` (CSS) inside HTML.
    HtmlEmbedded(Language),
    /// Markdown fenced code block (` ```lang ` or `~~~lang`) with embedded language.
    MarkdownCodeBlock { fence_char: u8, lang: Language },
    /// Shell heredoc (`<<EOF`, `<<'EOF'`, `<<-EOF`) storing delimiter & strip-tabs flag.
    ShellHeredoc { delimiter: String, strip_tabs: bool },
}

fn keywords_for(lang: Language) -> &'static [&'static str] {
    match lang {
        Language::Rust => &[
            "fn", "let", "mut", "const", "static", "pub", "struct", "enum", "union", "trait",
            "impl", "for", "in", "while", "loop", "if", "else", "match", "return", "break",
            "continue", "use", "mod", "crate", "super", "self", "Self", "where", "async", "await",
            "move", "ref", "type", "as", "unsafe", "extern", "dyn", "true", "false",
        ],
        Language::Python => &[
            "def", "class", "if", "elif", "else", "for", "while", "in", "return", "yield",
            "import", "from", "as", "with", "try", "except", "finally", "raise", "pass", "break",
            "continue", "and", "or", "not", "is", "lambda", "async", "await", "match", "case",
            "global", "nonlocal", "del", "assert", "type", "True", "False", "None", "self",
        ],
        Language::JavaScript => &[
            "function", "const", "let", "var", "return", "if", "else", "for", "while", "do",
            "switch", "case", "break", "continue", "class", "extends", "new", "this", "super",
            "import", "export", "default", "from", "async", "await", "try", "catch", "finally",
            "throw", "typeof", "instanceof", "delete", "yield", "in", "of", "void", "debugger",
            "static", "get", "set", "with", "true", "false", "null", "undefined",
        ],
        Language::TypeScript => &[
            "function", "const", "let", "var", "return", "if", "else", "for", "while", "do",
            "switch", "case", "break", "continue", "class", "extends", "new", "this", "super",
            "import", "export", "default", "from", "async", "await", "try", "catch", "finally",
            "throw", "typeof", "instanceof", "delete", "yield", "in", "of", "debugger", "static",
            "get", "set", "with", "interface", "type", "enum", "implements", "public", "private",
            "protected", "readonly", "keyof", "infer", "satisfies", "declare", "namespace",
            "abstract", "as", "is", "asserts", "override", "unique", "module", "accessor", "using",
            "true", "false", "null", "undefined",
        ],
        Language::C => &[
            "if", "else", "for", "while", "do", "switch", "case", "default", "break", "continue",
            "return", "goto", "struct", "union", "enum", "typedef", "const", "static", "extern",
            "volatile", "register", "restrict", "inline", "signed", "unsigned", "sizeof", "auto",
            "_Bool", "_Atomic", "_Static_assert", "_Alignas", "_Alignof", "_Generic", "_Noreturn",
            "_Thread_local", "_Complex", "_Imaginary", "typeof", "typeof_unqual", "alignas",
            "alignof", "static_assert", "thread_local", "constexpr", "true", "false",
        ],
        Language::Cpp => &[
            "if", "else", "for", "while", "do", "switch", "case", "default", "break", "continue",
            "return", "goto", "struct", "union", "enum", "typedef", "const", "static", "extern",
            "volatile", "sizeof", "class", "public", "private", "protected", "virtual", "override",
            "final", "template", "typename", "namespace", "using", "new", "delete", "auto",
            "nullptr", "true", "false", "inline", "constexpr", "consteval", "constinit",
            "noexcept", "decltype", "explicit", "mutable", "friend", "try", "catch", "throw",
            "static_cast", "dynamic_cast", "reinterpret_cast", "const_cast", "operator", "export",
            "import", "module", "concept", "requires", "co_await", "co_return", "co_yield",
            "alignas", "alignof", "static_assert", "thread_local", "signed", "unsigned",
        ],
        Language::Go => &[
            "package", "import", "func", "var", "const", "type", "struct", "interface", "map",
            "chan", "go", "defer", "select", "case", "default", "if", "else", "for", "range",
            "switch", "return", "break", "continue", "fallthrough", "goto", "true", "false", "nil",
            "iota",
        ],
        Language::Java => &[
            "package", "import", "class", "interface", "enum", "record", "sealed", "permits",
            "extends", "implements", "public", "private", "protected", "static", "final",
            "abstract", "void", "return", "if", "else", "for", "while", "do", "switch", "case",
            "default", "break", "continue", "new", "this", "super", "try", "catch", "finally",
            "throw", "throws", "instanceof", "synchronized", "volatile", "transient", "native",
            "assert", "strictfp", "var", "yield", "goto", "const", "true", "false", "null",
        ],
        Language::Shell => &[
            "if", "then", "else", "elif", "fi", "for", "in", "do", "done", "while", "until",
            "select", "case", "esac", "function", "return", "export", "local", "readonly",
            "declare", "typeset", "unset", "source", "eval", "exec", "trap", "shift", "read",
            "printf", "test", "set", "echo", "exit", "true", "false",
        ],
        Language::Json => &["true", "false", "null"],
        Language::Toml => &["true", "false", "inf", "nan"],
        Language::Html | Language::Css | Language::Markdown | Language::PlainText => &[],
    }
}

fn builtin_types_for(lang: Language) -> &'static [&'static str] {
    match lang {
        Language::Rust => &[
            "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
            "f32", "f64", "bool", "char", "str", "String", "Vec", "Option", "Result", "Box", "Arc",
            "Rc", "HashMap", "HashSet",
        ],
        Language::Python => &[
            "int", "float", "str", "bool", "list", "dict", "set", "tuple", "bytes", "bytearray",
            "memoryview", "complex", "object", "Any", "Optional", "List", "Dict",
        ],
        Language::JavaScript => &[
            "Promise", "Array", "Object", "Map", "Set", "RegExp", "Date", "Error", "Symbol",
            "BigInt",
        ],
        Language::TypeScript => &[
            "string", "number", "boolean", "any", "void", "never", "unknown", "bigint", "symbol",
            "object", "Promise", "Array", "Record", "Map", "Set", "Partial", "Required", "Pick",
            "Omit",
        ],
        Language::C => &[
            "int", "long", "short", "char", "float", "double", "void", "bool", "size_t", "ssize_t",
            "ptrdiff_t", "uint8_t", "uint16_t", "uint32_t", "uint64_t", "int8_t", "int16_t",
            "int32_t", "int64_t", "FILE",
        ],
        Language::Cpp => &[
            "int", "long", "short", "char", "char8_t", "char16_t", "char32_t", "wchar_t", "float",
            "double", "void", "bool", "size_t", "uint8_t", "uint16_t", "uint32_t", "uint64_t",
            "int32_t", "int64_t", "string", "string_view", "vector", "map", "unordered_map",
            "unique_ptr", "shared_ptr", "optional", "variant", "span",
        ],
        Language::Go => &[
            "int", "int8", "int16", "int32", "int64", "uint", "uint8", "uint16", "uint32",
            "uint64", "uintptr", "float32", "float64", "complex64", "complex128", "bool", "string",
            "byte", "rune", "error", "any", "comparable",
        ],
        Language::Java => &[
            "int", "long", "short", "byte", "char", "float", "double", "boolean", "String",
            "Object", "List", "Map", "Set",
        ],
        _ => &[],
    }
}

fn line_comment_prefix(lang: Language) -> Option<&'static str> {
    match lang {
        Language::Python | Language::Toml | Language::Shell => Some("#"),
        Language::Rust
        | Language::JavaScript
        | Language::TypeScript
        | Language::C
        | Language::Cpp
        | Language::Go
        | Language::Java
        | Language::Json => Some("//"),
        _ => None,
    }
}

fn supports_c_block_comments(lang: Language) -> bool {
    matches!(
        lang,
        Language::Rust
            | Language::JavaScript
            | Language::TypeScript
            | Language::C
            | Language::Cpp
            | Language::Go
            | Language::Java
            | Language::Css
            | Language::Json
    )
}

pub(crate) fn coalesce(spans: Vec<HighlightSpan>) -> Vec<HighlightSpan> {
    let mut merged: Vec<HighlightSpan> = Vec::with_capacity(spans.len());
    for sp in spans {
        if sp.start >= sp.end {
            continue;
        }
        if let Some(last) = merged.last_mut() {
            if last.kind == sp.kind && last.end == sp.start {
                last.end = sp.end;
                continue;
            }
        }
        merged.push(sp);
    }
    merged
}

fn lang_from_fence_tag(tag: &str) -> Language {
    match tag.trim().to_ascii_lowercase().as_str() {
        "rs" | "rust" => Language::Rust,
        "py" | "python" | "python3" => Language::Python,
        "js" | "javascript" | "jsx" => Language::JavaScript,
        "ts" | "typescript" | "tsx" => Language::TypeScript,
        "c" => Language::C,
        "cpp" | "c++" | "cxx" | "cc" => Language::Cpp,
        "go" | "golang" => Language::Go,
        "java" => Language::Java,
        "html" | "xml" | "svg" => Language::Html,
        "css" | "scss" => Language::Css,
        "json" | "jsonc" => Language::Json,
        "toml" => Language::Toml,
        "sh" | "bash" | "zsh" | "shell" => Language::Shell,
        _ => Language::PlainText,
    }
}

fn highlight_markdown_stateful(line: &str, state: LexState) -> (Vec<HighlightSpan>, LexState) {
    let trimmed = line.trim_start();
    if let LexState::MarkdownCodeBlock { fence_char, lang } = state {
        let fence_pat = if fence_char == b'~' { "~~~" } else { "```" };
        if trimmed.starts_with(fence_pat) {
            return (
                vec![HighlightSpan {
                    start: 0,
                    end: line.len(),
                    kind: TokenKind::Attribute,
                }],
                LexState::Normal,
            );
        }
        let spans = if lang == Language::PlainText {
            vec![HighlightSpan {
                start: 0,
                end: line.len(),
                kind: TokenKind::String,
            }]
        } else {
            highlight_line(line, lang)
        };
        return (spans, LexState::MarkdownCodeBlock { fence_char, lang });
    }

    if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
        let fence_char = trimmed.as_bytes()[0];
        let tag = trimmed.trim_start_matches(fence_char as char).trim();
        let lang = lang_from_fence_tag(tag);
        return (
            vec![HighlightSpan {
                start: 0,
                end: line.len(),
                kind: TokenKind::Attribute,
            }],
            LexState::MarkdownCodeBlock { fence_char, lang },
        );
    }

    // ATX heading: 1..=6 `#` followed by whitespace or end-of-line
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes)
        && trimmed
            .as_bytes()
            .get(hashes)
            .is_none_or(|&b| b == b' ' || b == b'\t')
    {
        return (
            vec![HighlightSpan {
                start: 0,
                end: line.len(),
                kind: TokenKind::Keyword,
            }],
            LexState::Normal,
        );
    }

    // Blockquote
    if trimmed.starts_with('>') {
        return (
            vec![HighlightSpan {
                start: 0,
                end: line.len(),
                kind: TokenKind::Comment,
            }],
            LexState::Normal,
        );
    }

    // Horizontal rule
    if matches!(trimmed.trim_end(), "---" | "***" | "___") {
        return (
            vec![HighlightSpan {
                start: 0,
                end: line.len(),
                kind: TokenKind::Punctuation,
            }],
            LexState::Normal,
        );
    }

    let bytes = line.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    let mut spans = Vec::new();

    // Leading list bullet / task checkbox
    let ws = line.len() - trimmed.len();
    if trimmed.starts_with("- [ ] ")
        || trimmed.starts_with("- [x] ")
        || trimmed.starts_with("- [X] ")
    {
        if ws > 0 {
            spans.push(HighlightSpan {
                start: 0,
                end: ws,
                kind: TokenKind::Plain,
            });
        }
        spans.push(HighlightSpan {
            start: ws,
            end: ws + 5,
            kind: TokenKind::Attribute,
        });
        i = ws + 5;
    } else if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
        if ws > 0 {
            spans.push(HighlightSpan {
                start: 0,
                end: ws,
                kind: TokenKind::Plain,
            });
        }
        spans.push(HighlightSpan {
            start: ws,
            end: ws + 1,
            kind: TokenKind::Keyword,
        });
        i = ws + 1;
    }

    while i < n {
        // HTML comment inside Markdown
        if line[i..].starts_with("<!--") {
            let start = i;
            if let Some(rel) = line[i + 4..].find("-->") {
                i = i + 4 + rel + 3;
            } else {
                i = n;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Comment,
            });
            continue;
        }
        // Inline code: single or multiple backticks (`code` or ``foo `bar` baz``)
        if bytes[i] == b'`' {
            let start = i;
            let ticks = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            i += ticks;
            let close_pat = &line[start..start + ticks];
            if let Some(rel) = line[i..].find(close_pat) {
                i += rel + ticks;
            } else {
                i = n;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::String,
            });
            continue;
        }
        // Bold+italic (***...***), Bold (**...**), Strikethrough (~~...~~)
        if line[i..].starts_with("***") {
            let start = i;
            i += 3;
            if let Some(rel) = line[i..].find("***") {
                i += rel + 3;
                spans.push(HighlightSpan {
                    start,
                    end: i,
                    kind: TokenKind::TypeName,
                });
                continue;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Operator,
            });
            continue;
        }
        if line[i..].starts_with("**") {
            let start = i;
            i += 2;
            if let Some(rel_end) = line[i..].find("**") {
                i += rel_end + 2;
                spans.push(HighlightSpan {
                    start,
                    end: i,
                    kind: TokenKind::TypeName,
                });
                continue;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Operator,
            });
            continue;
        }
        if line[i..].starts_with("~~") {
            let start = i;
            i += 2;
            if let Some(rel) = line[i..].find("~~") {
                i += rel + 2;
                spans.push(HighlightSpan {
                    start,
                    end: i,
                    kind: TokenKind::Comment,
                });
                continue;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Operator,
            });
            continue;
        }
        // Italic (*...*)
        if bytes[i] == b'*' && i + 1 < n && bytes[i + 1] != b' ' {
            let start = i;
            if let Some(rel) = line[i + 1..].find('*') {
                if rel > 0 {
                    i = i + 1 + rel + 1;
                    spans.push(HighlightSpan {
                        start,
                        end: i,
                        kind: TokenKind::TypeName,
                    });
                    continue;
                }
            }
        }
        // Link or image: [text](url) or ![alt](src)
        if bytes[i] == b'[' || (bytes[i] == b'!' && i + 1 < n && bytes[i + 1] == b'[') {
            let start = i;
            if let Some(close_br) = line[i..].find("](") {
                let url_start = i + close_br + 2;
                if let Some(close_p) = line[url_start..].find(')') {
                    spans.push(HighlightSpan {
                        start,
                        end: i + close_br + 1,
                        kind: TokenKind::Function,
                    });
                    spans.push(HighlightSpan {
                        start: i + close_br + 1,
                        end: url_start + close_p + 1,
                        kind: TokenKind::String,
                    });
                    i = url_start + close_p + 1;
                    continue;
                }
            }
        }
        let ch_len = line[i..].chars().next().map_or(1, |c| c.len_utf8());
        spans.push(HighlightSpan {
            start: i,
            end: i + ch_len,
            kind: TokenKind::Plain,
        });
        i += ch_len;
    }
    (coalesce(spans), LexState::Normal)
}

fn highlight_html_stateful(line: &str, state: LexState) -> (Vec<HighlightSpan>, LexState) {
    let bytes = line.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    let mut spans = Vec::new();

    // Handle embedded <script> / <style> blocks
    if let LexState::HtmlEmbedded(embedded_lang) = state {
        let close_tag = if embedded_lang == Language::JavaScript {
            "</script"
        } else {
            "</style"
        };
        let lower = line.to_ascii_lowercase();
        if let Some(pos) = lower.find(close_tag) {
            if pos > 0 {
                spans.extend(highlight_line(&line[..pos], embedded_lang));
            }
            let (tail_spans, next_st) = highlight_html_stateful(&line[pos..], LexState::Normal);
            for mut sp in tail_spans {
                sp.start += pos;
                sp.end += pos;
                spans.push(sp);
            }
            return (coalesce(spans), next_st);
        }
        return (highlight_line(line, embedded_lang), state);
    }

    let mut in_tag = matches!(state, LexState::HtmlTag);

    if matches!(state, LexState::HtmlComment) {
        if let Some(rel) = line.find("-->") {
            let end = rel + 3;
            spans.push(HighlightSpan {
                start: 0,
                end,
                kind: TokenKind::Comment,
            });
            i = end;
        } else {
            return (
                vec![HighlightSpan {
                    start: 0,
                    end: n,
                    kind: TokenKind::Comment,
                }],
                LexState::HtmlComment,
            );
        }
    }

    let mut last_opened_tag: Option<String> = None;

    while i < n {
        if !in_tag && line[i..].starts_with("<!--") {
            let start = i;
            if let Some(rel) = line[i + 4..].find("-->") {
                i = i + 4 + rel + 3;
                spans.push(HighlightSpan {
                    start,
                    end: i,
                    kind: TokenKind::Comment,
                });
            } else {
                spans.push(HighlightSpan {
                    start,
                    end: n,
                    kind: TokenKind::Comment,
                });
                return (coalesce(spans), LexState::HtmlComment);
            }
            continue;
        }
        if !in_tag && bytes[i] == b'&' {
            // HTML entity (&amp;, &#x27;, &#123;)
            let start = i;
            let mut j = i + 1;
            if j < n && bytes[j] == b'#' {
                j += 1;
            }
            while j < n && bytes[j].is_ascii_alphanumeric() {
                j += 1;
            }
            if j > start + 1 && j < n && bytes[j] == b';' {
                spans.push(HighlightSpan {
                    start,
                    end: j + 1,
                    kind: TokenKind::Attribute,
                });
                i = j + 1;
                continue;
            }
        }
        if bytes[i] == b'<' {
            in_tag = true;
            let start = i;
            i += 1;
            let is_closing = i < n && bytes[i] == b'/';
            if i < n && (bytes[i] == b'/' || bytes[i] == b'!' || bytes[i] == b'?') {
                i += 1;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Punctuation,
            });
            let tag_start = i;
            while i < n
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b':')
            {
                i += 1;
            }
            if i > tag_start {
                let tag_name = line[tag_start..i].to_ascii_lowercase();
                if !is_closing && (tag_name == "script" || tag_name == "style") {
                    last_opened_tag = Some(tag_name);
                } else {
                    last_opened_tag = None;
                }
                spans.push(HighlightSpan {
                    start: tag_start,
                    end: i,
                    kind: TokenKind::Keyword,
                });
            }
            continue;
        }
        if in_tag && (bytes[i] == b'/' || bytes[i] == b'?') && i + 1 < n && bytes[i + 1] == b'>' {
            in_tag = false;
            last_opened_tag = None;
            spans.push(HighlightSpan {
                start: i,
                end: i + 2,
                kind: TokenKind::Punctuation,
            });
            i += 2;
            continue;
        }
        if in_tag && bytes[i] == b'>' {
            in_tag = false;
            spans.push(HighlightSpan {
                start: i,
                end: i + 1,
                kind: TokenKind::Punctuation,
            });
            i += 1;
            if let Some(tag) = last_opened_tag.take() {
                let embedded = if tag == "script" {
                    Language::JavaScript
                } else {
                    Language::Css
                };
                // Check if rest of line contains embedded code (and maybe closing tag)
                if i < n {
                    let (rest_spans, next_st) =
                        highlight_html_stateful(&line[i..], LexState::HtmlEmbedded(embedded));
                    for mut sp in rest_spans {
                        sp.start += i;
                        sp.end += i;
                        spans.push(sp);
                    }
                    return (coalesce(spans), next_st);
                }
                return (coalesce(spans), LexState::HtmlEmbedded(embedded));
            }
            continue;
        }
        if in_tag && (bytes[i] == b'"' || bytes[i] == b'\'') {
            let quote = bytes[i];
            let start = i;
            i += 1;
            while i < n && bytes[i] != quote {
                i += 1;
            }
            if i < n {
                i += 1;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::String,
            });
            continue;
        }
        if in_tag
            && (bytes[i].is_ascii_alphabetic()
                || bytes[i] == b'_'
                || bytes[i] == b'@'
                || bytes[i] == b':')
        {
            let start = i;
            i += 1;
            while i < n
                && (bytes[i].is_ascii_alphanumeric()
                    || bytes[i] == b'-'
                    || bytes[i] == b'_'
                    || bytes[i] == b':'
                    || bytes[i] == b'.')
            {
                i += 1;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Attribute,
            });
            continue;
        }
        let ch_len = line[i..].chars().next().map_or(1, |c| c.len_utf8());
        spans.push(HighlightSpan {
            start: i,
            end: i + ch_len,
            kind: TokenKind::Plain,
        });
        i += ch_len;
    }

    let next_state = if in_tag {
        LexState::HtmlTag
    } else {
        LexState::Normal
    };
    (coalesce(spans), next_state)
}

/// Highlights a single line starting from `LexState::Normal`.
pub fn highlight_line(line: &str, lang: Language) -> Vec<HighlightSpan> {
    highlight_line_stateful(line, lang, LexState::Normal).0
}

/// Highlights an entire slice of lines using Tree-sitter AST highlighting when a grammar
/// is available for `lang`, falling back to the stateful cross-line lexer otherwise.
pub fn highlight_document(lines: &[&str], lang: Language) -> Vec<Vec<HighlightSpan>> {
    if ast::has_tree_sitter_grammar(lang) {
        ast::highlight::highlight_lines_with_ast(lines, lang)
    } else {
        highlight_document_lexer(lines, lang)
    }
}

/// Highlights an entire slice of lines using the stateful cross-line lexer directly.
pub(crate) fn highlight_document_lexer(lines: &[&str], lang: Language) -> Vec<Vec<HighlightSpan>> {
    let mut state = LexState::Normal;
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        let (spans, next) = highlight_line_stateful(line, lang, state);
        out.push(spans);
        state = next;
    }
    out
}

/// Highlights a single line into byte-indexed spans, returning both spans and the next line's `LexState`.
pub fn highlight_line_stateful(
    line: &str,
    lang: Language,
    mut state: LexState,
) -> (Vec<HighlightSpan>, LexState) {
    if line.is_empty() {
        return (Vec::new(), state);
    }
    if lang == Language::PlainText {
        return (
            vec![HighlightSpan {
                start: 0,
                end: line.len(),
                kind: TokenKind::Plain,
            }],
            LexState::Normal,
        );
    }
    if lang == Language::Markdown {
        return highlight_markdown_stateful(line, state);
    }
    if lang == Language::Html {
        return highlight_html_stateful(line, state);
    }

    let bytes = line.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    let mut spans = Vec::new();
    let keywords = keywords_for(lang);
    let types = builtin_types_for(lang);
    let comment_prefix = line_comment_prefix(lang);
    let block_comments = supports_c_block_comments(lang);
    let nested_block = lang == Language::Rust;

    // Handle active multiline state from previous line
    match &state {
        LexState::ShellHeredoc {
            delimiter,
            strip_tabs,
        } => {
            let check = if *strip_tabs {
                line.trim_start_matches('\t')
            } else {
                line
            };
            if check.trim_end() == delimiter.as_str() {
                return (
                    vec![HighlightSpan {
                        start: 0,
                        end: n,
                        kind: TokenKind::Attribute,
                    }],
                    LexState::Normal,
                );
            }
            return (
                vec![HighlightSpan {
                    start: 0,
                    end: n,
                    kind: TokenKind::String,
                }],
                state,
            );
        }
        LexState::BlockComment(depth) => {
            let mut d = *depth;
            let start = 0;
            while i < n && d > 0 {
                if nested_block && line[i..].starts_with("/*") {
                    d += 1;
                    i += 2;
                } else if line[i..].starts_with("*/") {
                    d -= 1;
                    i += 2;
                } else {
                    i += line[i..].chars().next().map_or(1, |c| c.len_utf8());
                }
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Comment,
            });
            if d > 0 {
                return (coalesce(spans), LexState::BlockComment(d));
            }
            state = LexState::Normal;
        }
        LexState::TripleQuote(q) => {
            let pat = if *q == b'\'' { "'''" } else { "\"\"\"" };
            let start = 0;
            let allow_esc = !(lang == Language::Toml && *q == b'\'');
            let mut closed = false;
            while i < n {
                if allow_esc && bytes[i] == b'\\' && i + 1 < n {
                    i += 2;
                    continue;
                }
                if line[i..].starts_with(pat) {
                    i += 3;
                    closed = true;
                    break;
                }
                i += line[i..].chars().next().map_or(1, |c| c.len_utf8());
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::String,
            });
            if !closed {
                return (coalesce(spans), state);
            }
            state = LexState::Normal;
        }
        LexState::BacktickString => {
            let start = 0;
            let allow_esc = lang != Language::Go;
            let mut closed = false;
            while i < n {
                if allow_esc && bytes[i] == b'\\' && i + 1 < n {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'`' {
                    i += 1;
                    closed = true;
                    break;
                }
                i += line[i..].chars().next().map_or(1, |c| c.len_utf8());
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::String,
            });
            if !closed {
                return (coalesce(spans), LexState::BacktickString);
            }
            state = LexState::Normal;
        }
        LexState::RustRawString(hashes) => {
            let close_pat = format!("\"{}", "#".repeat(*hashes));
            if let Some(pos) = line.find(&close_pat) {
                let end = pos + close_pat.len();
                spans.push(HighlightSpan {
                    start: 0,
                    end,
                    kind: TokenKind::String,
                });
                i = end;
                state = LexState::Normal;
            } else {
                return (
                    vec![HighlightSpan {
                        start: 0,
                        end: n,
                        kind: TokenKind::String,
                    }],
                    state,
                );
            }
        }
        LexState::CppRawString(close_pat) => {
            if let Some(pos) = line.find(close_pat.as_str()) {
                let end = pos + close_pat.len();
                spans.push(HighlightSpan {
                    start: 0,
                    end,
                    kind: TokenKind::String,
                });
                i = end;
                state = LexState::Normal;
            } else {
                return (
                    vec![HighlightSpan {
                        start: 0,
                        end: n,
                        kind: TokenKind::String,
                    }],
                    state,
                );
            }
        }
        _ => {}
    }

    let mut prev_sig_byte: Option<u8> = None;
    let mut pending_heredoc: Option<LexState> = None;

    while i < n {
        let b = bytes[i];

        // C-style block comment /* ... */ (with Rust nesting & multiline state)
        if block_comments && line[i..].starts_with("/*") {
            let start = i;
            i += 2;
            let mut depth = 1usize;
            while i < n && depth > 0 {
                if nested_block && line[i..].starts_with("/*") {
                    depth += 1;
                    i += 2;
                } else if line[i..].starts_with("*/") {
                    depth -= 1;
                    i += 2;
                } else {
                    i += line[i..].chars().next().map_or(1, |c| c.len_utf8());
                }
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Comment,
            });
            if depth > 0 {
                return (coalesce(spans), LexState::BlockComment(depth));
            }
            continue;
        }

        // Line comment
        if let Some(prefix) = comment_prefix {
            let shell_hash_ok = lang != Language::Shell
                || i == 0
                || bytes[i - 1].is_ascii_whitespace()
                || matches!(bytes[i - 1], b';' | b'&' | b'|' | b'(');
            if shell_hash_ok && line[i..].starts_with(prefix) {
                spans.push(HighlightSpan {
                    start: i,
                    end: n,
                    kind: TokenKind::Comment,
                });
                break;
            }
        }

        // JS/TS Regex literal `/pattern/flags` (distinguished from division)
        if matches!(lang, Language::JavaScript | Language::TypeScript)
            && b == b'/'
            && (prev_sig_byte.is_none()
                || matches!(
                    prev_sig_byte,
                    Some(
                        b'=' | b'('
                            | b'['
                            | b','
                            | b':'
                            | b';'
                            | b'!'
                            | b'&'
                            | b'|'
                            | b'?'
                            | b'{'
                            | b'}'
                    )
                ))
        {
            let mut j = i + 1;
            let mut in_class = false;
            let mut closed = false;
            while j < n {
                if bytes[j] == b'\\' && j + 1 < n {
                    j += 2;
                    continue;
                }
                if bytes[j] == b'[' {
                    in_class = true;
                } else if bytes[j] == b']' {
                    in_class = false;
                } else if bytes[j] == b'/' && !in_class {
                    j += 1;
                    while j < n && bytes[j].is_ascii_alphabetic() {
                        j += 1;
                    }
                    closed = true;
                    break;
                }
                j += line[j..].chars().next().map_or(1, |c| c.len_utf8());
            }
            if closed {
                spans.push(HighlightSpan {
                    start: i,
                    end: j,
                    kind: TokenKind::String,
                });
                i = j;
                prev_sig_byte = Some(b'/');
                continue;
            }
        }

        // CSS at-rules (@media, @keyframes, @layer, @import, @mixin, @include)
        if lang == Language::Css && b == b'@' {
            let start = i;
            i += 1;
            while i < n
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b'_')
            {
                i += 1;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Keyword,
            });
            prev_sig_byte = Some(b'@');
            continue;
        }

        // CSS custom properties (--primary-color)
        if lang == Language::Css && line[i..].starts_with("--") {
            let start = i;
            i += 2;
            while i < n
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b'_')
            {
                i += 1;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Attribute,
            });
            prev_sig_byte = Some(b'a');
            continue;
        }

        // CSS selectors (.class, #id) & hex colors (#fff, #1234, #1e1e2e, #1e1e2e80)
        if lang == Language::Css && (b == b'.' || b == b'#') {
            let start = i;
            let prefix_ch = b;
            i += 1;
            while i < n
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b'_')
            {
                i += 1;
            }
            if i > start + 1 {
                let hex_len = i - start - 1;
                let kind = if prefix_ch == b'#'
                    && matches!(hex_len, 3 | 4 | 6 | 8)
                    && bytes[start + 1..i].iter().all(|c| c.is_ascii_hexdigit())
                {
                    TokenKind::Number
                } else {
                    TokenKind::TypeName
                };
                spans.push(HighlightSpan {
                    start,
                    end: i,
                    kind,
                });
                prev_sig_byte = Some(b'a');
                continue;
            }
        }

        // Shell heredoc detection (`<<EOF`, `<<'EOF'`, `<<-EOF`)
        if lang == Language::Shell && line[i..].starts_with("<<") && !line[i..].starts_with("<<<") {
            let start = i;
            i += 2;
            let strip_tabs = if i < n && bytes[i] == b'-' {
                i += 1;
                true
            } else {
                false
            };
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Operator,
            });
            let mut j = i;
            while j < n && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let delim_start = j;
            let quote = if j < n && (bytes[j] == b'\'' || bytes[j] == b'"') {
                let q = bytes[j];
                j += 1;
                Some(q)
            } else {
                None
            };
            let word_start = j;
            while j < n
                && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_' || bytes[j] == b'-')
            {
                j += 1;
            }
            let delim = line[word_start..j].to_string();
            if let Some(q) = quote {
                if j < n && bytes[j] == q {
                    j += 1;
                }
            }
            if !delim.is_empty() {
                if delim_start > i {
                    spans.push(HighlightSpan {
                        start: i,
                        end: delim_start,
                        kind: TokenKind::Plain,
                    });
                }
                spans.push(HighlightSpan {
                    start: delim_start,
                    end: j,
                    kind: TokenKind::Attribute,
                });
                i = j;
                pending_heredoc = Some(LexState::ShellHeredoc {
                    delimiter: delim,
                    strip_tabs,
                });
            }
            prev_sig_byte = Some(b'<');
            continue;
        }

        // Shell variables ($VAR, ${VAR}, $?, $#, $@, $*, $$, $!, $-, $0..$9)
        if lang == Language::Shell && b == b'$' {
            let start = i;
            i += 1;
            if i < n && bytes[i] == b'{' {
                while i < n && bytes[i] != b'}' {
                    i += 1;
                }
                if i < n {
                    i += 1;
                }
            } else if i < n
                && matches!(
                    bytes[i],
                    b'?' | b'#' | b'@' | b'*' | b'$' | b'!' | b'-' | b'0'..=b'9'
                )
            {
                i += 1;
            } else {
                while i < n && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Attribute,
            });
            prev_sig_byte = Some(b'$');
            continue;
        }

        // TOML section header `[table]` or `[[array_of_tables]]` ONLY at start of line (after whitespace)
        if lang == Language::Toml && b == b'[' && bytes[..i].iter().all(|c| c.is_ascii_whitespace())
        {
            let start = i;
            let is_double = line[i..].starts_with("[[");
            i += if is_double { 2 } else { 1 };
            while i < n && bytes[i] != b']' {
                i += 1;
            }
            if is_double && line[i..].starts_with("]]") {
                i += 2;
            } else if i < n && bytes[i] == b']' {
                i += 1;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::TypeName,
            });
            prev_sig_byte = Some(b']');
            continue;
        }

        // Rust attributes `#[...]` and `#![...]`
        if lang == Language::Rust && (line[i..].starts_with("#[") || line[i..].starts_with("#![")) {
            let start = i;
            while i < n && bytes[i] != b']' {
                i += 1;
            }
            if i < n {
                i += 1;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Attribute,
            });
            prev_sig_byte = Some(b']');
            continue;
        }

        // C++ attributes `[[nodiscard]]`
        if lang == Language::Cpp && line[i..].starts_with("[[") {
            let start = i;
            if let Some(rel) = line[i + 2..].find("]]") {
                i = i + 2 + rel + 2;
                spans.push(HighlightSpan {
                    start,
                    end: i,
                    kind: TokenKind::Attribute,
                });
                prev_sig_byte = Some(b']');
                continue;
            }
        }

        // C/C++ preprocessor (`#include <stdio.h>`, `#  define FOO`)
        if matches!(lang, Language::C | Language::Cpp)
            && b == b'#'
            && bytes[..i].iter().all(|c| c.is_ascii_whitespace())
        {
            let start = i;
            i += 1;
            while i < n && (bytes[i] == b' ' || bytes[i] == b'\t') {
                i += 1;
            }
            let dir_start = i;
            while i < n && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let directive = &line[dir_start..i];
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Attribute,
            });
            if directive == "include" {
                let ws_start = i;
                while i < n && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i > ws_start {
                    spans.push(HighlightSpan {
                        start: ws_start,
                        end: i,
                        kind: TokenKind::Plain,
                    });
                }
                if i < n && bytes[i] == b'<' {
                    let hdr_start = i;
                    while i < n && bytes[i] != b'>' {
                        i += 1;
                    }
                    if i < n {
                        i += 1;
                    }
                    spans.push(HighlightSpan {
                        start: hdr_start,
                        end: i,
                        kind: TokenKind::String,
                    });
                }
            }
            prev_sig_byte = Some(b'#');
            continue;
        }

        // JS/TS private class field `#secret`
        if matches!(lang, Language::JavaScript | Language::TypeScript)
            && b == b'#'
            && i + 1 < n
            && (bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'_')
        {
            let start = i;
            i += 1;
            while i < n && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Attribute,
            });
            prev_sig_byte = Some(b'a');
            continue;
        }

        // Python decorator (at start of line), TypeScript decorator, Java annotation (`@Override`, but `@interface` is Keyword)
        if b == b'@'
            && (matches!(lang, Language::Java | Language::TypeScript)
                || (lang == Language::Python
                    && bytes[..i].iter().all(|c| c.is_ascii_whitespace())))
        {
            let start = i;
            i += 1;
            while i < n && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let kind = if lang == Language::Java && &line[start..i] == "@interface" {
                TokenKind::Keyword
            } else {
                TokenKind::Attribute
            };
            spans.push(HighlightSpan {
                start,
                end: i,
                kind,
            });
            prev_sig_byte = Some(b'a');
            continue;
        }

        // Rust raw/byte/c strings: r"...", r#"..."#, b"...", br#"..."#, c"...", cr#"..."#
        if lang == Language::Rust && matches!(b, b'r' | b'b' | b'c') {
            if let Some((end_idx, next_st)) = try_rust_prefixed_string(line, i) {
                spans.push(HighlightSpan {
                    start: i,
                    end: end_idx,
                    kind: TokenKind::String,
                });
                i = end_idx;
                prev_sig_byte = Some(b'"');
                if next_st != LexState::Normal {
                    return (coalesce(spans), next_st);
                }
                continue;
            }
        }

        // C++ raw string: R"delim(...)delim"
        if lang == Language::Cpp && line[i..].starts_with("R\"") {
            let start = i;
            if let Some(open_paren) = line[i + 2..].find('(') {
                let delim = &line[i + 2..i + 2 + open_paren];
                if !delim.contains(|c: char| c.is_whitespace() || c == ')' || c == '\\') {
                    let close_pat = format!("){delim}\"");
                    let content_start = i + 2 + open_paren + 1;
                    if let Some(rel) = line[content_start..].find(&close_pat) {
                        let end = content_start + rel + close_pat.len();
                        spans.push(HighlightSpan {
                            start,
                            end,
                            kind: TokenKind::String,
                        });
                        i = end;
                        prev_sig_byte = Some(b'"');
                        continue;
                    } else {
                        spans.push(HighlightSpan {
                            start,
                            end: n,
                            kind: TokenKind::String,
                        });
                        return (coalesce(spans), LexState::CppRawString(close_pat));
                    }
                }
            }
        }

        // Python string prefixes (f"...", r"...", b"...", u"...", rb"...", fr"...", f"""...""")
        if lang == Language::Python && matches!(b.to_ascii_lowercase(), b'f' | b'r' | b'b' | b'u') {
            let mut p_end = i + 1;
            if p_end < n
                && matches!(
                    bytes[p_end].to_ascii_lowercase(),
                    b'f' | b'r' | b'b' | b'u'
                )
            {
                p_end += 1;
            }
            if p_end < n && (bytes[p_end] == b'"' || bytes[p_end] == b'\'') {
                let quote = bytes[p_end];
                let start = i;
                if p_end + 2 < n && bytes[p_end + 1] == quote && bytes[p_end + 2] == quote {
                    let pat = if quote == b'\'' { "'''" } else { "\"\"\"" };
                    i = p_end + 3;
                    let mut closed = false;
                    while i < n {
                        if bytes[i] == b'\\' && i + 1 < n {
                            i += 2;
                            continue;
                        }
                        if line[i..].starts_with(pat) {
                            i += 3;
                            closed = true;
                            break;
                        }
                        i += line[i..].chars().next().map_or(1, |c| c.len_utf8());
                    }
                    spans.push(HighlightSpan {
                        start,
                        end: i,
                        kind: TokenKind::String,
                    });
                    if !closed {
                        return (coalesce(spans), LexState::TripleQuote(quote));
                    }
                    prev_sig_byte = Some(quote);
                    continue;
                } else {
                    i = p_end + 1;
                    while i < n {
                        if bytes[i] == b'\\' && i + 1 < n {
                            i += 2;
                            continue;
                        }
                        if bytes[i] == quote {
                            i += 1;
                            break;
                        }
                        i += line[i..].chars().next().map_or(1, |c| c.len_utf8());
                    }
                    spans.push(HighlightSpan {
                        start,
                        end: i,
                        kind: TokenKind::String,
                    });
                    prev_sig_byte = Some(quote);
                    continue;
                }
            }
        }

        // Triple-quoted strings (`"""..."""` in Python/Java/TOML, `'''...'''` in Python/TOML)
        let is_triple_double = matches!(lang, Language::Python | Language::Java | Language::Toml)
            && line[i..].starts_with("\"\"\"");
        let is_triple_single =
            matches!(lang, Language::Python | Language::Toml) && line[i..].starts_with("'''");
        if is_triple_double || is_triple_single {
            let quote = b;
            let pat = if quote == b'\'' { "'''" } else { "\"\"\"" };
            let allow_esc = !(lang == Language::Toml && quote == b'\'');
            let start = i;
            i += 3;
            let mut closed = false;
            while i < n {
                if allow_esc && bytes[i] == b'\\' && i + 1 < n {
                    i += 2;
                    continue;
                }
                if line[i..].starts_with(pat) {
                    i += 3;
                    closed = true;
                    break;
                }
                i += line[i..].chars().next().map_or(1, |c| c.len_utf8());
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::String,
            });
            if !closed {
                return (coalesce(spans), LexState::TripleQuote(quote));
            }
            prev_sig_byte = Some(quote);
            continue;
        }

        // Backtick strings (JS/TS template literal, Go raw string without `\` escape, Shell command sub)
        if b == b'`'
            && matches!(
                lang,
                Language::JavaScript | Language::TypeScript | Language::Go | Language::Shell
            )
        {
            let start = i;
            i += 1;
            let allow_esc = lang != Language::Go;
            let mut closed = false;
            while i < n {
                if allow_esc && bytes[i] == b'\\' && i + 1 < n {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'`' {
                    i += 1;
                    closed = true;
                    break;
                }
                i += line[i..].chars().next().map_or(1, |c| c.len_utf8());
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::String,
            });
            if !closed && lang != Language::Shell {
                return (coalesce(spans), LexState::BacktickString);
            }
            prev_sig_byte = Some(b'`');
            continue;
        }

        // Standard strings ("...", '...') — JSON only allows `"..."`; TOML `'...'` has no escapes
        if b == b'"' || (b == b'\'' && !matches!(lang, Language::Rust | Language::Json)) {
            let quote = b;
            let start = i;
            let allow_esc = !(lang == Language::Toml && quote == b'\'')
                && !(lang == Language::Shell && quote == b'\'');
            i += 1;
            while i < n {
                if allow_esc && bytes[i] == b'\\' && i + 1 < n {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += line[i..].chars().next().map_or(1, |c| c.len_utf8());
            }
            let next_non_ws = bytes[i..].iter().copied().find(|c| !c.is_ascii_whitespace());
            let kind = if (lang == Language::Json && next_non_ws == Some(b':'))
                || (lang == Language::Toml && next_non_ws == Some(b'='))
            {
                TokenKind::Function
            } else {
                TokenKind::String
            };
            spans.push(HighlightSpan { start, end: i, kind });
            prev_sig_byte = Some(quote);
            continue;
        }

        // Rust char literal ('a', 'ş', '🦀', '\n', '\x41', '\u{1F600}') vs lifetime ('static)
        if lang == Language::Rust && b == b'\'' {
            let start = i;
            if let Some(end_idx) = try_rust_char_literal(line, i) {
                spans.push(HighlightSpan {
                    start,
                    end: end_idx,
                    kind: TokenKind::String,
                });
                i = end_idx;
                prev_sig_byte = Some(b'\'');
                continue;
            }
            i += 1;
            while i < n && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Attribute,
            });
            prev_sig_byte = Some(b'a');
            continue;
        }

        // Numbers (scientific exponents 1.5e-3, hex floats 0x1.8p-4, C/C++ digit sep 1'000'000, CSS units, NOT swallowing `..` range or `.method()`)
        if b.is_ascii_digit() {
            let start = i;
            let is_hex = line[i..].starts_with("0x") || line[i..].starts_with("0X");
            if is_hex {
                i += 2;
            }
            while i < n {
                let c = bytes[i];
                // Stop before `..` range operator (Rust) or `.ident` method call (Python/Java `123.toString()`)
                if c == b'.' {
                    if i + 1 < n && bytes[i + 1] == b'.' {
                        break;
                    }
                    if i + 1 < n && bytes[i + 1].is_ascii_alphabetic() {
                        break;
                    }
                    i += 1;
                    continue;
                }
                // C/C++ digit separator `'` between hex digits
                if matches!(lang, Language::C | Language::Cpp)
                    && c == b'\''
                    && i + 1 < n
                    && bytes[i + 1].is_ascii_hexdigit()
                {
                    i += 1;
                    continue;
                }
                // Signed exponent (`1.5e-3`, `5e+22`, `0x1.8p-4`)
                if (matches!(c, b'e' | b'E') && !is_hex) || (matches!(c, b'p' | b'P') && is_hex) {
                    i += 1;
                    if i < n && (bytes[i] == b'+' || bytes[i] == b'-') {
                        i += 1;
                    }
                    continue;
                }
                if c.is_ascii_alphanumeric()
                    || c == b'_'
                    || (lang == Language::Css && c == b'%')
                {
                    i += 1;
                } else {
                    break;
                }
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Number,
            });
            prev_sig_byte = Some(b'0');
            continue;
        }

        // Identifiers / Keywords / Types / Functions / CSS properties / TOML keys
        let ident_start = b.is_ascii_alphabetic()
            || b == b'_'
            || (matches!(lang, Language::JavaScript | Language::TypeScript) && b == b'$');
        if ident_start {
            let start = i;
            while i < n
                && (bytes[i].is_ascii_alphanumeric()
                    || bytes[i] == b'_'
                    || (matches!(lang, Language::Css | Language::Toml) && bytes[i] == b'-')
                    || (matches!(lang, Language::JavaScript | Language::TypeScript)
                        && bytes[i] == b'$'))
            {
                i += 1;
            }
            let word = &line[start..i];
            let next_non_ws = bytes[i..].iter().copied().find(|c| !c.is_ascii_whitespace());

            let is_css_prop = lang == Language::Css
                && next_non_ws == Some(b':')
                && !line[i..].contains('{');
            let is_toml_key = lang == Language::Toml
                && (next_non_ws == Some(b'=') || next_non_ws == Some(b'.'));

            let kind = if keywords.contains(&word) {
                TokenKind::Keyword
            } else if is_css_prop || is_toml_key {
                TokenKind::Function
            } else if lang == Language::Rust && next_non_ws == Some(b'!') {
                TokenKind::Attribute
            } else if next_non_ws == Some(b'(') && !types.contains(&word) {
                // Check `(` BEFORE PascalCase TypeName so Go exported functions (`fmt.Println(...)`) highlight as Function!
                TokenKind::Function
            } else if types.contains(&word)
                || (lang != Language::Json
                    && word.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                    && word.chars().any(|c| c.is_ascii_lowercase()))
            {
                TokenKind::TypeName
            } else {
                TokenKind::Plain
            };

            spans.push(HighlightSpan {
                start,
                end: i,
                kind,
            });
            prev_sig_byte = Some(b'a');
            continue;
        }

        // Operators (including `?` for JS/TS/Rust/C/C++/Java and `@` for Python matmul)
        if matches!(
            b,
            b'=' | b'+'
                | b'-'
                | b'*'
                | b'/'
                | b'%'
                | b'!'
                | b'<'
                | b'>'
                | b'&'
                | b'|'
                | b'^'
                | b':'
                | b'?'
                | b'~'
                | b'@'
        ) {
            let start = i;
            i += 1;
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Operator,
            });
            prev_sig_byte = Some(b);
            continue;
        }

        // Punctuation
        if matches!(b, b'(' | b')' | b'{' | b'}' | b'[' | b']' | b',' | b'.' | b';') {
            let start = i;
            i += 1;
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Punctuation,
            });
            prev_sig_byte = Some(b);
            continue;
        }

        let ch_len = line[i..].chars().next().map_or(1, |c| c.len_utf8());
        let start = i;
        i += ch_len;
        if !b.is_ascii_whitespace() {
            prev_sig_byte = Some(b);
        }
        spans.push(HighlightSpan {
            start,
            end: i,
            kind: TokenKind::Plain,
        });
    }

    let final_state = pending_heredoc.unwrap_or(state);
    (coalesce(spans), final_state)
}

fn try_rust_prefixed_string(line: &str, i: usize) -> Option<(usize, LexState)> {
    let bytes = line.as_bytes();
    let n = bytes.len();
    let mut j = i;
    // Optional `b` or `c` prefix
    if matches!(bytes[j], b'b' | b'c') {
        j += 1;
        if j < n && bytes[j] == b'"' {
            // Standard byte/c string: b"..." / c"..."
            j += 1;
            while j < n {
                if bytes[j] == b'\\' && j + 1 < n {
                    j += 2;
                    continue;
                }
                if bytes[j] == b'"' {
                    return Some((j + 1, LexState::Normal));
                }
                j += line[j..].chars().next().map_or(1, |c| c.len_utf8());
            }
            return Some((n, LexState::Normal));
        }
        if j < n && bytes[j] == b'\'' {
            if let Some(end_idx) = try_rust_char_literal(line, j) {
                return Some((end_idx, LexState::Normal));
            }
        }
    }
    // Raw string: r"...", r#"..."#, br#"..."#, cr#"..."#
    if j < n && bytes[j] == b'r' {
        j += 1;
        let mut hashes = 0usize;
        while j < n && bytes[j] == b'#' {
            hashes += 1;
            j += 1;
        }
        if j < n && bytes[j] == b'"' {
            let content_start = j + 1;
            let close_pat = format!("\"{}", "#".repeat(hashes));
            if let Some(rel) = line[content_start..].find(&close_pat) {
                return Some((content_start + rel + close_pat.len(), LexState::Normal));
            }
            return Some((n, LexState::RustRawString(hashes)));
        }
    }
    None
}

fn try_rust_char_literal(line: &str, i: usize) -> Option<usize> {
    let rest = &line[i..];
    let mut chars = rest.chars();
    if chars.next()? != '\'' {
        return None;
    }
    let first = chars.next()?;
    if first == '\\' {
        // Escape sequence: '\n', '\'', '\x41', '\u{1F600}'
        let esc = chars.next()?;
        let mut offset = 1 + 1 + esc.len_utf8();
        match esc {
            'x' => {
                for _ in 0..2 {
                    let c = chars.next()?;
                    if !c.is_ascii_hexdigit() {
                        return None;
                    }
                    offset += 1;
                }
            }
            'u' => {
                if chars.next()? != '{' {
                    return None;
                }
                offset += 1;
                let mut digits = 0;
                for c in chars.by_ref() {
                    offset += c.len_utf8();
                    if c == '}' {
                        break;
                    }
                    if !c.is_ascii_hexdigit() && c != '_' {
                        return None;
                    }
                    digits += 1;
                }
                if digits == 0 {
                    return None;
                }
            }
            _ => {}
        }
        if chars.next()? == '\'' {
            return Some(i + offset + 1);
        }
        return None;
    }
    if first == '\'' {
        return None;
    }
    if chars.next()? == '\'' {
        return Some(i + 1 + first.len_utf8() + 1);
    }
    None
}
