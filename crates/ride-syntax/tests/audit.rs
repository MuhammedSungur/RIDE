use ride_core::Language;
use ride_syntax::{highlight_document, highlight_line, TokenKind};

#[test]
fn audit_syntax_highlighting_across_all_languages() {
    let samples: Vec<(Language, &str)> = vec![
        (Language::Rust, r#"pub fn main() -> Result<(), String> { println!("hi {}", 42); }"#),
        (Language::Python, r#"@dec
def greet(name: str) -> None: print("hi", 42) # ok"#),
        (Language::JavaScript, r#"export const add = (a, b) => console.log("sum", a + b); // js"#),
        (Language::TypeScript, r#"interface User { id: number; name: string; } // ts"#),
        (Language::C, r#"#include <stdio.h>
int main() { printf("hi %d", 10); return 0; }"#),
        (Language::Cpp, r#"class Vec { public: int size() const { return 42; } };"#),
        (Language::Go, r#"func main() { fmt.Println("hello", 42) }"#),
        (Language::Java, r#"public class Main { public static void main(String[] args) {} }"#),
        (Language::Html, r#"<div class="box"><!-- comment --><span>Hello</span></div>"#),
        (Language::Css, r#".card { background-color: #09090b; padding: 12px; /* note */ }"#),
        (Language::Json, r#"{"name": "ride", "version": 3, "enabled": true}"#),
        (Language::Toml, r##"[ui]
accent = "#FF6B1A" # orange"##),
        (Language::Markdown, r#"# Heading
**bold** and `code`"#),
        (Language::Shell, r#"if [ -f "$FILE" ]; then echo "ok"; fi # check"#),
    ];

    for (lang, code) in samples {
        let mut kinds = Vec::new();
        for line in code.lines() {
            for sp in highlight_line(line, lang) {
                if !kinds.contains(&sp.kind) {
                    kinds.push(sp.kind);
                }
            }
        }
        println!("[SYNTAX] {:10?} -> unique token kinds ({}): {:?}", lang, kinds.len(), kinds);
    }
}

#[test]
fn test_stateful_multiline_and_language_bug_fixes() {
    // 1. Rust: raw strings, unicode chars, inner attribute, nested block comments, range 0..10
    let rs_raw = highlight_line(r##"let s = r#"hello "world" fn"#;"##, Language::Rust);
    assert!(rs_raw.iter().any(|s| s.kind == TokenKind::String && &r##"let s = r#"hello "world" fn"#;"##[s.start..s.end] == r##"r#"hello "world" fn"#"##));

    let rs_char = highlight_line("let c = '🦀'; let e = '\\u{1F600}';", Language::Rust);
    assert_eq!(rs_char.iter().filter(|s| s.kind == TokenKind::String).count(), 2);

    let rs_attr = highlight_line("#![allow(dead_code)]", Language::Rust);
    assert_eq!(rs_attr[0].kind, TokenKind::Attribute);

    let rs_nested = highlight_document(&["/* outer /* inner */", "still comment */ let x = 1;"], Language::Rust);
    assert_eq!(rs_nested[1][0].kind, TokenKind::Comment);

    let rs_range = highlight_line("for i in 0..10 {}", Language::Rust);
    assert_eq!(rs_range.iter().filter(|s| s.kind == TokenKind::Number).count(), 2);

    // 2. Python: multiline docstring, f-string prefix, match/case, matmul `@`
    let py_doc = highlight_document(&["\"\"\"doc", "def not_a_keyword():", "\"\"\""], Language::Python);
    assert_eq!(py_doc[1].len(), 1);
    assert_eq!(py_doc[1][0].kind, TokenKind::String);

    let py_f = highlight_line("s = f\"hello\" + r'raw'", Language::Python);
    assert_eq!(py_f.iter().filter(|s| s.kind == TokenKind::String).count(), 2);

    let py_mat = highlight_line("c = a @ b", Language::Python);
    assert!(py_mat.iter().any(|s| s.kind == TokenKind::Operator && &"c = a @ b"[s.start..s.end] == "@"));

    // 3. JavaScript vs TypeScript separation + regex `//` not a comment
    let js_re = highlight_line("const re = /https?:\\/\\//g;", Language::JavaScript);
    assert!(!js_re.iter().any(|s| s.kind == TokenKind::Comment));
    let js_leak = highlight_line("const interface = 1;", Language::JavaScript);
    assert!(!js_leak.iter().any(|s| s.kind == TokenKind::Keyword && &"const interface = 1;"[s.start..s.end] == "interface"));

    // 4. C vs C++ separation + C++ digit separator + raw string
    let c_leak = highlight_line("int class = 1;", Language::C);
    assert!(!c_leak.iter().any(|s| s.kind == TokenKind::Keyword && &"int class = 1;"[s.start..s.end] == "class"));
    let cpp_sep = highlight_line("int x = 1'000'000; int y = 2;", Language::Cpp);
    assert!(!cpp_sep.iter().any(|s| s.kind == TokenKind::String));
    let cpp_raw = highlight_line(r#"auto s = R"d(hello "world")d";"#, Language::Cpp);
    assert!(cpp_raw.iter().any(|s| s.kind == TokenKind::String && &r#"auto s = R"d(hello "world")d";"#[s.start..s.end] == r#"R"d(hello "world")d""#));

    // 5. Go: raw backtick string with trailing backslash + exported function
    let go_raw = highlight_line(r#"s := `C:\path\` + "ok""#, Language::Go);
    assert_eq!(go_raw.iter().filter(|s| s.kind == TokenKind::String).count(), 2);
    let go_fn = highlight_line("fmt.Println(\"hi\")", Language::Go);
    assert!(go_fn.iter().any(|s| s.kind == TokenKind::Function && &"fmt.Println(\"hi\")"[s.start..s.end] == "Println"));

    // 6. CSS: `url(https://...)` NOT a comment + 4-digit hex color + `@media`
    let css_url = highlight_line("background: url(https://example.com/a.png);", Language::Css);
    assert!(!css_url.iter().any(|s| s.kind == TokenKind::Comment));
    let css_hex = highlight_line("color: #1234;", Language::Css);
    assert!(css_hex.iter().any(|s| s.kind == TokenKind::Number && &"color: #1234;"[s.start..s.end] == "#1234"));

    // 7. TOML: `[[bin]]` intact, array NOT TypeName, `null` NOT Keyword
    let toml_arr = highlight_line("authors = [\"Alice\", \"Bob\"]", Language::Toml);
    assert!(!toml_arr.iter().any(|s| s.kind == TokenKind::TypeName));
    let toml_bin = highlight_line("[[bin]]", Language::Toml);
    assert_eq!(toml_bin.len(), 1);
    assert_eq!(toml_bin[0].kind, TokenKind::TypeName);
    let toml_null = highlight_line("x = null", Language::Toml);
    assert!(!toml_null.iter().any(|s| s.kind == TokenKind::Keyword));

    // 8. Shell: `$#` NOT a comment + `foo#bar` NOT a comment + heredoc multiline
    let sh_special = highlight_line("echo $# $? foo#bar", Language::Shell);
    assert!(!sh_special.iter().any(|s| s.kind == TokenKind::Comment));
    let sh_hd = highlight_document(&["cat <<EOF", "if true; then # inside heredoc", "EOF"], Language::Shell);
    assert_eq!(sh_hd[1].len(), 1);
    assert_eq!(sh_hd[1][0].kind, TokenKind::String);

    // 9. HTML: embedded `<script>` highlights JS, multiline comment works
    let html_doc = highlight_document(&["<script>", "const x = a < b;", "</script>"], Language::Html);
    assert!(html_doc[1].iter().any(|s| s.kind == TokenKind::Keyword && &"const x = a < b;"[s.start..s.end] == "const"));

    // 10. Markdown: fenced code block highlights embedded Rust, `#hashtag` is NOT heading
    let md_doc = highlight_document(&["#hashtag", "```rust", "pub fn main() {}", "```"], Language::Markdown);
    assert_ne!(md_doc[0][0].kind, TokenKind::Keyword);
    assert!(md_doc[2].iter().any(|s| s.kind == TokenKind::Keyword && &"pub fn main() {}"[s.start..s.end] == "pub"));
}
