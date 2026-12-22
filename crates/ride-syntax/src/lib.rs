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

fn keywords_for(lang: Language) -> &'static [&'static str] {
    match lang {
        Language::Rust => &[
            "fn", "let", "mut", "const", "static", "pub", "struct", "enum", "trait", "impl",
            "for", "in", "while", "loop", "if", "else", "match", "return", "break", "continue",
            "use", "mod", "crate", "super", "self", "Self", "where", "async", "await", "move",
            "ref", "type", "as", "unsafe", "extern", "dyn", "true", "false",
        ],
        Language::Python => &[
            "def", "class", "if", "elif", "else", "for", "while", "in", "return", "yield",
            "import", "from", "as", "with", "try", "except", "finally", "raise", "pass",
            "break", "continue", "and", "or", "not", "is", "lambda", "async", "await", "True",
            "False", "None", "self",
        ],
        Language::JavaScript | Language::TypeScript => &[
            "function", "const", "let", "var", "return", "if", "else", "for", "while", "do",
            "switch", "case", "break", "continue", "class", "extends", "new", "this", "super",
            "import", "export", "default", "from", "async", "await", "try", "catch", "finally",
            "throw", "typeof", "instanceof", "interface", "type", "enum", "implements", "public",
            "private", "protected", "readonly", "true", "false", "null", "undefined",
        ],
        Language::C | Language::Cpp => &[
            "if", "else", "for", "while", "do", "switch", "case", "break", "continue", "return",
            "struct", "union", "enum", "typedef", "const", "static", "extern", "volatile",
            "sizeof", "class", "public", "private", "protected", "virtual", "override",
            "template", "typename", "namespace", "using", "new", "delete", "auto", "nullptr",
            "true", "false", "inline", "constexpr",
        ],
        Language::Go => &[
            "package", "import", "func", "var", "const", "type", "struct", "interface", "map",
            "chan", "go", "defer", "select", "case", "default", "if", "else", "for", "range",
            "switch", "return", "break", "continue", "true", "false", "nil",
        ],
        Language::Java => &[
            "package", "import", "class", "interface", "enum", "extends", "implements", "public",
            "private", "protected", "static", "final", "abstract", "void", "return", "if", "else",
            "for", "while", "do", "switch", "case", "break", "continue", "new", "this", "super",
            "try", "catch", "finally", "throw", "throws", "true", "false", "null",
        ],
        Language::Shell => &[
            "if", "then", "else", "elif", "fi", "for", "in", "do", "done", "while", "case",
            "esac", "function", "return", "export", "local", "echo", "exit", "true", "false",
        ],
        Language::Json | Language::Toml => &["true", "false", "null"],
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
            "int", "float", "str", "bool", "list", "dict", "set", "tuple", "bytes", "object",
            "Any", "Optional", "List", "Dict",
        ],
        Language::TypeScript | Language::JavaScript => &[
            "string", "number", "boolean", "any", "void", "never", "unknown", "Promise", "Array",
            "Record", "Map", "Set",
        ],
        Language::C | Language::Cpp => &[
            "int", "long", "short", "char", "float", "double", "void", "bool", "size_t", "uint8_t",
            "uint16_t", "uint32_t", "uint64_t", "int32_t", "int64_t", "string", "vector",
        ],
        Language::Go => &[
            "int", "int8", "int16", "int32", "int64", "uint", "uint8", "uint16", "uint32",
            "uint64", "float32", "float64", "bool", "string", "byte", "rune", "error",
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
        | Language::Css => Some("//"),
        _ => None,
    }
}

/// Highlights a single line into byte-indexed spans for fast GPU text rendering.
pub fn highlight_line(line: &str, lang: Language) -> Vec<HighlightSpan> {
    if line.is_empty() {
        return Vec::new();
    }
    if lang == Language::PlainText {
        return vec![HighlightSpan {
            start: 0,
            end: line.len(),
            kind: TokenKind::Plain,
        }];
    }

    if lang == Language::Markdown {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            return vec![HighlightSpan {
                start: 0,
                end: line.len(),
                kind: TokenKind::Keyword,
            }];
        }
        if trimmed.starts_with("```") {
            return vec![HighlightSpan {
                start: 0,
                end: line.len(),
                kind: TokenKind::Attribute,
            }];
        }
    }

    let bytes = line.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    let mut spans = Vec::new();
    let keywords = keywords_for(lang);
    let types = builtin_types_for(lang);
    let comment_prefix = line_comment_prefix(lang);

    while i < n {
        // Line comment
        if let Some(prefix) = comment_prefix {
            if line[i..].starts_with(prefix) {
                spans.push(HighlightSpan {
                    start: i,
                    end: n,
                    kind: TokenKind::Comment,
                });
                break;
            }
        }

        // TOML section header [ui]
        if lang == Language::Toml && bytes[i] == b'[' {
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
                kind: TokenKind::TypeName,
            });
            continue;
        }

        // Rust attribute / C preprocessor / Python decorator
        if (lang == Language::Rust && line[i..].starts_with("#["))
            || (matches!(lang, Language::C | Language::Cpp) && bytes[i] == b'#')
            || (lang == Language::Python && bytes[i] == b'@')
        {
            let start = i;
            if bytes[i] == b'#' && i + 1 < n && bytes[i + 1] == b'[' {
                while i < n && bytes[i] != b']' {
                    i += 1;
                }
                if i < n {
                    i += 1;
                }
            } else {
                i += 1;
                while i < n && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Attribute,
            });
            continue;
        }

        // Strings ("...", '...', `...`)
        let b = bytes[i];
        if b == b'"' || b == b'`' || (b == b'\'' && lang != Language::Rust) {
            let quote = b;
            let start = i;
            i += 1;
            while i < n {
                if bytes[i] == b'\\' && i + 1 < n {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::String,
            });
            continue;
        }

        // Rust char literal 'a' (avoid lifetimes like 'static)
        if lang == Language::Rust && b == b'\'' {
            let start = i;
            if i + 2 < n && bytes[i + 1] != b'\\' && bytes[i + 2] == b'\'' {
                i += 3;
                spans.push(HighlightSpan {
                    start,
                    end: i,
                    kind: TokenKind::String,
                });
                continue;
            } else if i + 3 < n && bytes[i + 1] == b'\\' && bytes[i + 3] == b'\'' {
                i += 4;
                spans.push(HighlightSpan {
                    start,
                    end: i,
                    kind: TokenKind::String,
                });
                continue;
            } else {
                // Lifetime
                i += 1;
                while i < n && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                spans.push(HighlightSpan {
                    start,
                    end: i,
                    kind: TokenKind::Attribute,
                });
                continue;
            }
        }

        // Numbers
        if b.is_ascii_digit() {
            let start = i;
            while i < n
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_')
            {
                i += 1;
            }
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Number,
            });
            continue;
        }

        // Identifiers / Keywords / Types / Functions
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < n && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &line[start..i];
            let next_non_ws = bytes[i..].iter().copied().find(|c| !c.is_ascii_whitespace());

            let kind = if keywords.contains(&word) {
                TokenKind::Keyword
            } else if types.contains(&word)
                || (word.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                    && word.chars().any(|c| c.is_ascii_lowercase()))
            {
                TokenKind::TypeName
            } else if next_non_ws == Some(b'!') {
                TokenKind::Attribute
            } else if next_non_ws == Some(b'(') {
                TokenKind::Function
            } else if lang == Language::Json && next_non_ws == Some(b':') {
                TokenKind::Keyword
            } else {
                TokenKind::Plain
            };

            spans.push(HighlightSpan {
                start,
                end: i,
                kind,
            });
            continue;
        }

        // Operators
        if matches!(
            b,
            b'=' | b'+' | b'-' | b'*' | b'/' | b'%' | b'!' | b'<' | b'>' | b'&' | b'|' | b'^' | b':'
        ) {
            let start = i;
            i += 1;
            spans.push(HighlightSpan {
                start,
                end: i,
                kind: TokenKind::Operator,
            });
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
            continue;
        }

        // Whitespace or UTF-8 multi-byte character
        let ch_len = line[i..].chars().next().map_or(1, |c| c.len_utf8());
        let start = i;
        i += ch_len;
        spans.push(HighlightSpan {
            start,
            end: i,
            kind: TokenKind::Plain,
        });
    }

    // Coalesce adjacent spans with the same TokenKind for crisp, fast GPU text shaping
    let mut merged: Vec<HighlightSpan> = Vec::with_capacity(spans.len());
    for sp in spans {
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
