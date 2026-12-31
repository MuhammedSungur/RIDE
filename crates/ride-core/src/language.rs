use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    Rust,
    Python,
    JavaScript,
    TypeScript,
    C,
    Cpp,
    Go,
    Java,
    Html,
    Css,
    Json,
    Toml,
    Markdown,
    Shell,
    PlainText,
}

impl Language {
    pub const ALL: &'static [Language] = &[
        Self::Rust,
        Self::Python,
        Self::JavaScript,
        Self::TypeScript,
        Self::C,
        Self::Cpp,
        Self::Go,
        Self::Java,
        Self::Html,
        Self::Css,
        Self::Json,
        Self::Toml,
        Self::Markdown,
        Self::Shell,
        Self::PlainText,
    ];

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|&l| l == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn from_path(path: &Path) -> Self {
        if let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_ascii_lowercase())
        {
            match name.as_str() {
                ".bashrc" | ".bash_profile" | ".bash_logout" | ".zshrc" | ".zprofile"
                | ".profile" | ".env" | ".env.local" | ".env.example" | ".env.development"
                | ".env.production" => return Self::Shell,
                ".eslintrc" | ".prettierrc" | ".babelrc" | ".swcrc" => return Self::Json,
                "cargo.lock" => return Self::Toml,
                _ => {}
            }
        }

        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase());

        match ext.as_deref() {
            Some("rs") => Self::Rust,
            Some("py" | "pyi" | "pyw") => Self::Python,
            Some("js" | "mjs" | "cjs" | "jsx") => Self::JavaScript,
            Some("ts" | "mts" | "cts" | "tsx") => Self::TypeScript,
            Some("c" | "h") => Self::C,
            Some(
                "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" | "ipp" | "tpp" | "inl" | "cppm"
                | "ixx" | "c++" | "h++",
            ) => Self::Cpp,
            Some("go") => Self::Go,
            Some("java") => Self::Java,
            Some("html" | "htm" | "xml" | "svg" | "xhtml") => Self::Html,
            Some("css" | "scss" | "less" | "pcss") => Self::Css,
            Some("json" | "jsonc" | "jsonl" | "ndjson" | "geojson" | "webmanifest") => Self::Json,
            Some("toml") => Self::Toml,
            Some("md" | "markdown" | "mdx" | "mkd" | "mdown") => Self::Markdown,
            Some("sh" | "bash" | "zsh" | "ksh" | "dash" | "fish") => Self::Shell,
            _ => Self::PlainText,
        }
    }

    /// Detects language from file path first, then falls back to first-line shebang inspection.
    pub fn from_path_and_content(path: &Path, content: &str) -> Self {
        let by_path = Self::from_path(path);
        if by_path != Self::PlainText {
            return by_path;
        }
        if let Some(first_line) = content.lines().next() {
            let trimmed = first_line.trim_start_matches('\u{feff}').trim();
            if let Some(shebang) = trimmed.strip_prefix("#!") {
                let lower = shebang.to_ascii_lowercase();
                if lower.contains("python") {
                    return Self::Python;
                }
                if lower.contains("node") || lower.contains("deno") || lower.contains("bun") {
                    return Self::JavaScript;
                }
                if lower.contains("bash")
                    || lower.contains("zsh")
                    || lower.contains("dash")
                    || lower.contains("ksh")
                    || lower.contains("fish")
                    || lower.ends_with("/sh")
                    || lower.contains(" sh")
                {
                    return Self::Shell;
                }
            }
        }
        Self::PlainText
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::Python => "Python",
            Self::JavaScript => "JavaScript",
            Self::TypeScript => "TypeScript",
            Self::C => "C",
            Self::Cpp => "C++",
            Self::Go => "Go",
            Self::Java => "Java",
            Self::Html => "HTML",
            Self::Css => "CSS",
            Self::Json => "JSON",
            Self::Toml => "TOML",
            Self::Markdown => "Markdown",
            Self::Shell => "Shell",
            Self::PlainText => "Plain Text",
        }
    }

    pub fn comment_prefix(self) -> &'static str {
        match self {
            Self::Python | Self::Toml | Self::Shell => "# ",
            Self::Html | Self::Markdown => "<!-- ",
            Self::Css => "/* ",
            Self::PlainText | Self::Json => "",
            _ => "// ",
        }
    }

    pub fn comment_suffix(self) -> &'static str {
        match self {
            Self::Html | Self::Markdown => " -->",
            Self::Css => " */",
            _ => "",
        }
    }

    /// Path-aware comment delimiters (e.g. `.jsonc` allows `// `, while strict `.json` does not).
    pub fn comment_delimiters_for_path(self, path: Option<&Path>) -> (&'static str, &'static str) {
        if self == Self::Json {
            let is_jsonc = path
                .and_then(|p| p.extension())
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("jsonc"));
            if is_jsonc {
                return ("// ", "");
            }
            return ("", "");
        }
        (self.comment_prefix(), self.comment_suffix())
    }

    /// Returns whether this language conventionally uses hard tabs (`\t`) for indentation.
    pub fn uses_tabs(self) -> bool {
        matches!(self, Self::Go)
    }

    /// Returns language-appropriate identifier/word character predicate.
    pub fn is_word_char(self, ch: char) -> bool {
        if ch.is_alphanumeric() || ch == '_' {
            return true;
        }
        match self {
            Self::Css | Self::Html => ch == '-',
            Self::JavaScript | Self::TypeScript | Self::Shell => ch == '$',
            _ => false,
        }
    }

    /// Returns the LSP `languageId`, differentiating `.tsx`, `.jsx`, `.scss`, `.jsonc`, `.xml`/`.svg`.
    pub fn lsp_language_id(self, path: Option<&Path>) -> &'static str {
        let ext = path
            .and_then(|p| p.extension())
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase());
        match (self, ext.as_deref()) {
            (Self::TypeScript, Some("tsx")) => "typescriptreact",
            (Self::JavaScript, Some("jsx")) => "javascriptreact",
            (Self::Css, Some("scss")) => "scss",
            (Self::Css, Some("less")) => "less",
            (Self::Json, Some("jsonc")) => "jsonc",
            (Self::Html, Some("xml" | "svg")) => "xml",
            (Self::Rust, _) => "rust",
            (Self::Python, _) => "python",
            (Self::JavaScript, _) => "javascript",
            (Self::TypeScript, _) => "typescript",
            (Self::C, _) => "c",
            (Self::Cpp, _) => "cpp",
            (Self::Go, _) => "go",
            (Self::Java, _) => "java",
            (Self::Html, _) => "html",
            (Self::Css, _) => "css",
            (Self::Json, _) => "json",
            (Self::Toml, _) => "toml",
            (Self::Markdown, _) => "markdown",
            (Self::Shell, _) => "shellscript",
            (Self::PlainText, _) => "plaintext",
        }
    }
}
