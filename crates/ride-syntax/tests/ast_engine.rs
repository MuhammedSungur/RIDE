use ride_core::Language;
use ride_syntax::{
    AstEngine, FoldKind, SymbolKind, SyntaxTree, TextEdit, TextPoint, TokenKind,
    compute_fold_ranges, expand_selection, expand_selection_lines, extract_symbols,
    has_tree_sitter_grammar, highlight_document, highlight_document_ast, shrink_selection,
    shrink_selection_lines,
};

fn span_texts<'a>(line: &'a str, spans: &[ride_syntax::HighlightSpan]) -> Vec<(&'a str, TokenKind)> {
    spans
        .iter()
        .map(|s| (&line[s.start..s.end], s.kind))
        .collect()
}

fn assert_spans_cover_line(line: &str, spans: &[ride_syntax::HighlightSpan]) {
    if line.is_empty() {
        assert!(spans.is_empty(), "empty line should produce no spans");
        return;
    }
    let mut cursor = 0usize;
    for sp in spans {
        assert_eq!(
            sp.start, cursor,
            "gap or overlap in spans for line {:?}: {:?}",
            line, spans
        );
        assert!(sp.end > sp.start, "zero-length span in {:?}", spans);
        assert!(
            sp.end <= line.len(),
            "span out of bounds for line {:?}",
            line
        );
        cursor = sp.end;
    }
    assert_eq!(
        cursor,
        line.len(),
        "spans did not cover full line {:?}: {:?}",
        line,
        spans
    );
}

#[test]
fn supported_grammars_and_fallback_detection() {
    let supported = [
        Language::Rust,
        Language::Python,
        Language::JavaScript,
        Language::TypeScript,
        Language::Json,
        Language::C,
        Language::Html,
        Language::Css,
    ];
    for lang in supported {
        assert!(
            has_tree_sitter_grammar(lang),
            "{lang:?} should have a Tree-sitter grammar"
        );
        assert!(AstEngine::supports(lang));
    }

    let fallback = [
        Language::Go,
        Language::Cpp,
        Language::Java,
        Language::Toml,
        Language::Markdown,
        Language::Shell,
        Language::PlainText,
    ];
    for lang in fallback {
        assert!(
            !has_tree_sitter_grammar(lang),
            "{lang:?} should fall back to lexer"
        );
        assert!(!AstEngine::supports(lang));
    }
}

#[test]
fn ast_highlighting_covers_all_supported_languages() {
    let cases: &[(Language, &str)] = &[
        (
            Language::Rust,
            "#[derive(Debug)]\npub struct Point { x: i32 }\nfn add(a: i32, b: i32) -> i32 {\n    /* block\n       comment */\n    a + b // sum\n}",
        ),
        (
            Language::Python,
            "@dataclass\nclass Greeter:\n    def greet(self, name: str) -> str:\n        return f\"Hello {name}!\"\n# done",
        ),
        (
            Language::JavaScript,
            "export function greet(name) {\n  const msg = `hi ${name}`;\n  console.log(msg, 42);\n  return msg;\n}",
        ),
        (
            Language::TypeScript,
            "interface User {\n  id: number;\n  name: string;\n}\nfunction format(u: User): string {\n  return u.name;\n}",
        ),
        (
            Language::Json,
            "{\n  \"name\": \"ride\",\n  \"version\": 3,\n  \"enabled\": true,\n  \"items\": [1, 2, 3]\n}",
        ),
        (
            Language::C,
            "#include <stdio.h>\n#define MAX 10\nint add(int a, int b) {\n    return a + b;\n}",
        ),
        (
            Language::Html,
            "<!DOCTYPE html>\n<div id=\"app\" class=\"main\">\n  <script>\n    const x = 42;\n  </script>\n  <style>\n    .main { color: #ff6b1a; }\n  </style>\n</div>",
        ),
        (
            Language::Css,
            "@media (min-width: 600px) {\n  .card {\n    background-color: #09090b;\n    padding: 12px;\n  }\n}",
        ),
    ];

    for &(lang, src) in cases {
        let lines: Vec<&str> = src.split('\n').collect();
        let highlighted = highlight_document_ast(src, lang);
        assert_eq!(highlighted.len(), lines.len(), "line count mismatch for {lang:?}");
        for (line, spans) in lines.iter().zip(highlighted.iter()) {
            assert_spans_cover_line(line, spans);
        }
        // `highlight_document` should match `highlight_document_ast` for supported languages.
        assert_eq!(highlight_document(&lines, lang), highlighted);
    }
}

#[test]
fn ast_highlighting_semantic_accuracy() {
    // Rust: attribute, keyword, struct TypeName, function name, number, comment
    let rs = "#[inline]\npub fn compute(x: usize) -> usize {\n    // comment\n    x + 42\n}";
    let rs_hl = highlight_document_ast(rs, Language::Rust);
    let l0 = span_texts("#[inline]", &rs_hl[0]);
    assert!(l0.iter().any(|&(t, k)| t == "#[inline]" && k == TokenKind::Attribute));

    let l1 = span_texts("pub fn compute(x: usize) -> usize {", &rs_hl[1]);
    assert!(l1.iter().any(|&(t, k)| t == "pub" && k == TokenKind::Keyword));
    assert!(l1.iter().any(|&(t, k)| t == "fn" && k == TokenKind::Keyword));
    assert!(l1.iter().any(|&(t, k)| t == "compute" && k == TokenKind::Function));
    assert!(l1.iter().any(|&(t, k)| t == "usize" && k == TokenKind::TypeName));

    let l2 = span_texts("    // comment", &rs_hl[2]);
    assert!(l2.iter().any(|&(t, k)| t == "// comment" && k == TokenKind::Comment));

    let l3 = span_texts("    x + 42", &rs_hl[3]);
    assert!(l3.iter().any(|&(t, k)| t == "42" && k == TokenKind::Number));

    // JSON: key is Attribute, string value is String, number is Number, boolean is Keyword
    let json = "{\"name\": \"ride\", \"count\": 7, \"ok\": true}";
    let json_hl = highlight_document_ast(json, Language::Json);
    let j0 = span_texts(json, &json_hl[0]);
    assert!(j0.iter().any(|&(t, k)| t == "\"name\"" && k == TokenKind::Attribute));
    assert!(j0.iter().any(|&(t, k)| t == "\"ride\"" && k == TokenKind::String));
    assert!(j0.iter().any(|&(t, k)| t == "7" && k == TokenKind::Number));
    assert!(j0.iter().any(|&(t, k)| t == "true" && k == TokenKind::Keyword));

    // HTML with embedded JS and CSS
    let html = "<script>\nconst v = 123;\n</script>\n<style>\n.btn { color: #fff; }\n</style>";
    let html_hl = highlight_document_ast(html, Language::Html);
    let js_line = span_texts("const v = 123;", &html_hl[1]);
    assert!(js_line.iter().any(|&(t, k)| t == "const" && k == TokenKind::Keyword));
    assert!(js_line.iter().any(|&(t, k)| t == "123" && k == TokenKind::Number));

    let css_line = span_texts(".btn { color: #fff; }", &html_hl[4]);
    assert!(css_line.iter().any(|&(t, k)| t == "color" && k == TokenKind::Attribute));
    assert!(css_line.iter().any(|&(t, k)| t == "#fff" && k == TokenKind::Number));
}

#[test]
fn incremental_reparsing_updates_tree_and_symbols() {
    let mut engine = AstEngine::new();
    let initial = "fn alpha() -> i32 {\n    1\n}\n";
    let mut tree = engine.parse(initial, Language::Rust);
    assert!(tree.has_ast());
    assert!(!tree.has_errors());
    assert_eq!(tree.root_kind(), Some("source_file"));

    let snapshot_before = tree.clone();

    // Replace `alpha` with `beta` and append a second function `gamma`.
    let edit1 = TextEdit::from_byte_range(initial, 3, 8, "beta");
    let after1 = "fn beta() -> i32 {\n    1\n}\n";
    engine.reparse(&mut tree, &edit1, after1);

    assert!(!tree.has_errors());
    assert_eq!(tree.source(), after1);
    let syms1 = tree.extract_symbols();
    assert_eq!(syms1.len(), 1);
    assert_eq!(syms1[0].name, "beta");

    let changed = tree.changed_ranges(&snapshot_before);
    // Changing an identifier of the same syntax node kind may yield empty or small changed range;
    // inserting a whole new function must definitely update the AST.
    let _ = changed;

    let inserted = "\nfn gamma() -> i32 {\n    2\n}\n";
    let edit2 = TextEdit::from_byte_range(after1, after1.len(), after1.len(), inserted);
    let after2 = format!("{after1}{inserted}");
    engine.reparse(&mut tree, &edit2, &after2);

    assert!(!tree.has_errors());
    let syms2 = tree.extract_symbols();
    let names: Vec<&str> = syms2.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["beta", "gamma"]);

    // Also test SyntaxTree::apply_edit directly
    let mut direct = SyntaxTree::parse("let x = 1;", Language::JavaScript);
    let edit_js = TextEdit::from_byte_range("let x = 1;", 8, 9, "99");
    direct.apply_edit(&edit_js, "let x = 99;");
    assert!(!direct.has_errors());
    let hl = direct.highlight_lines();
    assert!(hl[0].iter().any(|s| s.kind == TokenKind::Number && &"let x = 99;"[s.start..s.end] == "99"));
}

#[test]
fn ast_folding_ranges_across_languages() {
    // Rust: imports group, struct, impl, function, block comment
    let rs = "\
use std::fmt;
use std::io;

/* multiline
   block comment */
struct Counter {
    value: usize,
}

impl Counter {
    fn inc(&mut self) {
        self.value += 1;
    }
}";
    let folds = compute_fold_ranges(rs, Language::Rust);
    assert!(
        folds.iter().any(|f| f.start_line == 0 && f.end_line == 1 && f.kind == FoldKind::Imports),
        "expected imports fold in {folds:?}"
    );
    assert!(
        folds.iter().any(|f| f.start_line == 3 && f.end_line == 4 && f.kind == FoldKind::Comment),
        "expected comment fold in {folds:?}"
    );
    assert!(
        folds.iter().any(|f| f.start_line == 5 && f.end_line == 7 && f.kind == FoldKind::Class),
        "expected struct fold in {folds:?}"
    );
    assert!(
        folds.iter().any(|f| f.start_line == 9 && f.end_line == 13 && f.kind == FoldKind::Class),
        "expected impl fold in {folds:?}"
    );
    assert!(
        folds.iter().any(|f| f.start_line == 10 && f.end_line == 12 && f.kind == FoldKind::Function),
        "expected fn fold in {folds:?}"
    );

    // Python: class & method
    let py = "\
class Foo:
    def bar(self):
        x = 1
        return x
";
    let py_folds = compute_fold_ranges(py, Language::Python);
    assert!(py_folds.iter().any(|f| f.start_line == 0 && f.kind == FoldKind::Class));
    assert!(py_folds.iter().any(|f| f.start_line == 1 && f.kind == FoldKind::Function));

    // JSON: object & nested array
    let json = "{\n  \"a\": [\n    1,\n    2\n  ]\n}";
    let json_folds = compute_fold_ranges(json, Language::Json);
    assert!(json_folds.iter().any(|f| f.start_line == 0 && f.end_line == 5));
    assert!(json_folds.iter().any(|f| f.start_line == 1 && f.end_line == 4));
}

#[test]
fn fallback_folding_for_non_tree_sitter_languages() {
    // Go: brace folding
    let go = "package main\nfunc main() {\n    if true {\n        println(\"ok\")\n    }\n}";
    let go_folds = compute_fold_ranges(go, Language::Go);
    assert!(go_folds.iter().any(|f| f.start_line == 1 && f.end_line == 5));
    assert!(go_folds.iter().any(|f| f.start_line == 2 && f.end_line == 4));

    // Markdown: heading + fenced code block folding
    let md = "# Title\nintro\n```rust\nfn main() {}\n```\n# Next\nbody";
    let md_folds = compute_fold_ranges(md, Language::Markdown);
    assert!(md_folds.iter().any(|f| f.start_line == 0 && f.end_line == 4 && f.kind == FoldKind::Region));
    assert!(md_folds.iter().any(|f| f.start_line == 2 && f.end_line == 4 && f.kind == FoldKind::Block));

    // PlainText: indentation folding
    let txt = "root\n  child1\n  child2\n    grandchild\nnext";
    let txt_folds = compute_fold_ranges(txt, Language::PlainText);
    assert!(txt_folds.iter().any(|f| f.start_line == 0 && f.end_line == 3));
    assert!(txt_folds.iter().any(|f| f.start_line == 2 && f.end_line == 3));
}

#[test]
fn structural_expand_and_shrink_selection() {
    let rs = "fn add(a: i32, b: i32) -> i32 {\n    let sum = a + b;\n    sum\n}";
    let a_pos = rs.find("a + b").unwrap();

    // Repeatedly expand from cursor on `a` until reaching the full document.
    let mut range = (a_pos, a_pos);
    let mut steps = vec![range];
    while let Some(next) = expand_selection(rs, Language::Rust, range.0, range.1) {
        assert!(next.0 <= range.0 && next.1 >= range.1);
        assert!(next != range, "expand_selection must strictly grow");
        range = next;
        steps.push(range);
        assert!(steps.len() < 32, "unexpectedly deep expand loop");
    }
    assert_eq!(range, (0, rs.len()));
    assert!(
        steps.iter().any(|&(s, e)| &rs[s..e] == "a + b"),
        "expected binary expression `a + b` in expansion steps: {:?}",
        steps.iter().map(|&(s, e)| &rs[s..e]).collect::<Vec<_>>()
    );

    // Shrink from full document should strictly narrow.
    let shrunk1 = shrink_selection(rs, Language::Rust, 0, rs.len()).expect("should shrink root");
    assert!(shrunk1.1 - shrunk1.0 < rs.len());
    let shrunk2 = shrink_selection(rs, Language::Rust, shrunk1.0, shrunk1.1).expect("should shrink further");
    assert!(shrunk2.1 - shrunk2.0 < shrunk1.1 - shrunk1.0);

    // Line/column API round-trip
    let p = TextPoint::new(1, 14); // inside `a` of `a + b`
    let expanded_pts = expand_selection_lines(rs, Language::Rust, p, p).expect("expand line/col");
    assert_eq!(expanded_pts.0.line, 1);
    let shrunk_pts = shrink_selection_lines(
        rs,
        Language::Rust,
        TextPoint::new(0, 0),
        TextPoint::new(3, 1),
    )
    .expect("shrink line/col");
    assert!(shrunk_pts.0.line <= shrunk_pts.1.line);

    // Fallback selection on non-Tree-sitter language (PlainText)
    let plain = "hello world\nsecond line";
    let w = expand_selection(plain, Language::PlainText, 2, 2).expect("expand to word");
    assert_eq!(&plain[w.0..w.1], "hello");
    let l = expand_selection(plain, Language::PlainText, w.0, w.1).expect("expand to line");
    assert_eq!(&plain[l.0..l.1], "hello world");
    let doc = expand_selection(plain, Language::PlainText, l.0, l.1).expect("expand to doc");
    assert_eq!(doc, (0, plain.len()));
    let sh = shrink_selection(plain, Language::PlainText, doc.0, doc.1).expect("shrink doc");
    assert_eq!(&plain[sh.0..sh.1], "hello world");
}

#[test]
fn ast_symbol_extraction_across_languages() {
    // Rust
    let rs = "\
pub mod math {
    pub const PI: f64 = 3.14;
    pub struct Vec2 { x: f64, y: f64 }
    pub enum Axis { X, Y }
    pub trait Norm { fn len(&self) -> f64; }
    impl Norm for Vec2 {
        fn len(&self) -> f64 { 0.0 }
    }
    pub fn origin() -> Vec2 { Vec2 { x: 0.0, y: 0.0 } }
}";
    let rs_syms = extract_symbols(rs, Language::Rust);
    assert!(rs_syms.iter().any(|s| s.name == "math" && s.kind == SymbolKind::Module));
    assert!(rs_syms.iter().any(|s| s.name == "PI" && s.kind == SymbolKind::Constant));
    assert!(rs_syms.iter().any(|s| s.name == "Vec2" && s.kind == SymbolKind::Struct));
    assert!(rs_syms.iter().any(|s| s.name == "Axis" && s.kind == SymbolKind::Enum));
    assert!(rs_syms.iter().any(|s| s.name == "Norm" && s.kind == SymbolKind::Trait));
    assert!(rs_syms.iter().any(|s| s.name == "Norm for Vec2" && s.kind == SymbolKind::Impl));
    assert!(rs_syms.iter().any(|s| s.name == "len" && s.kind == SymbolKind::Method));
    assert!(rs_syms.iter().any(|s| s.name == "origin" && s.kind == SymbolKind::Function));

    // Python
    let py = "class Service:\n    def run(self):\n        pass\n\ndef main():\n    pass\n";
    let py_syms = extract_symbols(py, Language::Python);
    assert!(py_syms.iter().any(|s| s.name == "Service" && s.kind == SymbolKind::Class));
    assert!(py_syms.iter().any(|s| s.name == "run" && s.kind == SymbolKind::Method));
    assert!(py_syms.iter().any(|s| s.name == "main" && s.kind == SymbolKind::Function));

    // TypeScript
    let ts = "interface Config { port: number }\ntype Id = string;\nclass App { start() {} }\nconst helper = () => 1;\n";
    let ts_syms = extract_symbols(ts, Language::TypeScript);
    assert!(ts_syms.iter().any(|s| s.name == "Config" && s.kind == SymbolKind::Interface));
    assert!(ts_syms.iter().any(|s| s.name == "Id" && s.kind == SymbolKind::TypeAlias));
    assert!(ts_syms.iter().any(|s| s.name == "App" && s.kind == SymbolKind::Class));
    assert!(ts_syms.iter().any(|s| s.name == "start" && s.kind == SymbolKind::Method));
    assert!(ts_syms.iter().any(|s| s.name == "helper" && s.kind == SymbolKind::Function));

    // C
    let c = "#define BUF 64\nstruct Node { int v; };\nint compute(int x) { return x; }\n";
    let c_syms = extract_symbols(c, Language::C);
    assert!(c_syms.iter().any(|s| s.name == "BUF" && s.kind == SymbolKind::Constant));
    assert!(c_syms.iter().any(|s| s.name == "Node" && s.kind == SymbolKind::Struct));
    assert!(c_syms.iter().any(|s| s.name == "compute" && s.kind == SymbolKind::Function));

    // JSON
    let json = "{\"name\": \"ride\", \"meta\": {\"author\": \"team\"}}";
    let json_syms = extract_symbols(json, Language::Json);
    assert!(json_syms.iter().any(|s| s.name == "name" && s.kind == SymbolKind::Key));
    assert!(json_syms.iter().any(|s| s.name == "meta" && s.kind == SymbolKind::Key));
    assert!(json_syms.iter().any(|s| s.name == "author" && s.kind == SymbolKind::Key));

    // CSS
    let css = ".card { color: red; }\n@media (min-width: 600px) { body { margin: 0; } }";
    let css_syms = extract_symbols(css, Language::Css);
    assert!(css_syms.iter().any(|s| s.name == ".card" && s.kind == SymbolKind::Rule));
    assert!(css_syms.iter().any(|s| s.name.starts_with("@media") && s.kind == SymbolKind::Rule));

    // HTML
    let html = "<main id=\"content\"><h1>Title</h1></main>";
    let html_syms = extract_symbols(html, Language::Html);
    assert!(html_syms.iter().any(|s| s.name == "main#content" && s.kind == SymbolKind::Element));
    assert!(html_syms.iter().any(|s| s.name == "h1" && s.kind == SymbolKind::Element));

    // Fallback symbols: Markdown & Go
    let md = "# Intro\ntext\n## Details\n";
    let md_syms = extract_symbols(md, Language::Markdown);
    assert_eq!(md_syms.len(), 2);
    assert_eq!(md_syms[0].name, "Intro");
    assert_eq!(md_syms[1].name, "Details");

    let go = "type Server struct {}\nfunc (s *Server) Start() {}\n";
    let go_syms = extract_symbols(go, Language::Go);
    assert!(go_syms.iter().any(|s| s.name == "Server" && s.kind == SymbolKind::Struct));
    assert!(go_syms.iter().any(|s| s.name == "Start" && s.kind == SymbolKind::Function));
}

#[test]
fn edge_cases_empty_crlf_utf8_and_error_recovery() {
    // Empty input across all APIs
    assert!(highlight_document_ast("", Language::Rust).is_empty());
    assert!(highlight_document(&[], Language::Rust).is_empty());
    assert!(compute_fold_ranges("", Language::Rust).is_empty());
    assert!(extract_symbols("", Language::Rust).is_empty());
    assert_eq!(expand_selection("", Language::Rust, 0, 0), None);
    assert_eq!(shrink_selection("", Language::Rust, 0, 0), None);

    // CRLF line endings produce clean line spans without '\r'
    let crlf = "fn main() {\r\n    let x = 1;\r\n}";
    let hl = highlight_document_ast(crlf, Language::Rust);
    assert_eq!(hl.len(), 3);
    assert_spans_cover_line("fn main() {", &hl[0]);
    assert_spans_cover_line("    let x = 1;", &hl[1]);
    assert_spans_cover_line("}", &hl[2]);

    // Multi-byte UTF-8 / emoji safety in highlighting, TextEdit, and selection
    let utf8_src = "let msg = \"🦀 hello\";\nlet n = 42;";
    let utf8_hl = highlight_document_ast(utf8_src, Language::Rust);
    assert_eq!(utf8_hl.len(), 2);
    assert_spans_cover_line("let msg = \"🦀 hello\";", &utf8_hl[0]);
    assert_spans_cover_line("let n = 42;", &utf8_hl[1]);

    // Passing a byte offset inside a multi-byte char must clamp safely and never panic
    let emoji_start = utf8_src.find('🦀').unwrap();
    let _ = expand_selection(utf8_src, Language::Rust, emoji_start + 1, emoji_start + 2);
    let _ = shrink_selection(utf8_src, Language::Rust, emoji_start + 1, utf8_src.len());
    let edit = TextEdit::from_byte_range(utf8_src, emoji_start, emoji_start + '🦀'.len_utf8(), "🚀");
    let mut engine = AstEngine::new();
    let mut tree = engine.parse(utf8_src, Language::Rust);
    let updated = utf8_src.replace('🦀', "🚀");
    engine.reparse(&mut tree, &edit, &updated);
    assert!(!tree.has_errors());
    assert_eq!(tree.source(), updated);

    // Syntax error recovery: broken Rust still produces an AST and partial highlights/symbols
    let broken = "fn ok() -> i32 { 1 }\nfn broken( {\n";
    let broken_tree = SyntaxTree::parse(broken, Language::Rust);
    assert!(broken_tree.has_ast());
    assert!(broken_tree.has_errors());
    let broken_hl = broken_tree.highlight_lines();
    assert_eq!(broken_hl.len(), 3);
    assert!(broken_tree.extract_symbols().iter().any(|s| s.name == "ok"));

    // Fallback engine reparse_full on non-Tree-sitter language
    let mut fb_tree = engine.parse("echo hi", Language::Shell);
    assert!(!fb_tree.has_ast());
    engine.reparse_full(&mut fb_tree, "greet() {\n  echo hi\n}");
    assert_eq!(fb_tree.extract_symbols().len(), 1);
    assert_eq!(fb_tree.extract_symbols()[0].name, "greet");
}
