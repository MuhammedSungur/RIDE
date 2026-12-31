use ride_core::Language;
use ride_lsp::{suggest_typo_fix, LspManager};

#[test]
fn audit_completions_and_typo_fixes_across_all_languages() {
    let langs = [
        (Language::Rust, "prntln", "println!"),
        (Language::Python, "prinf", "print"),
        (Language::JavaScript, "functon", "function"),
        (Language::TypeScript, "interfcae", "interface"),
        (Language::C, "prinf", "printf"),
        (Language::Cpp, "strct", "struct"),
        (Language::Go, "retun", "return"),
        (Language::Java, "publc", "public"),
        (Language::Html, "div", "div"),
        (Language::Css, "dispaly", "display"),
        (Language::Json, "tru", "true"),
        (Language::Toml, "fals", "false"),
        (Language::Markdown, "head", "head"),
        (Language::Shell, "ech", "echo"),
    ];

    for (lang, typo, expected_hint) in langs {
        let all = LspManager::local_completions(lang, "", "", true);
        let sug = suggest_typo_fix(lang, typo, "");
        assert!(!all.is_empty(), "{lang:?} catalog must not be empty");
        println!(
            "[LSP] {:10?} -> catalog_size={:3}, typo '{}' -> {:?} (expected ~{})",
            lang,
            all.len(),
            typo,
            sug,
            expected_hint
        );
    }
}

#[test]
fn test_json_and_toml_builtin_syntax_diagnostics() {
    let mut mgr = LspManager::new(std::path::PathBuf::from("."), |_| {});

    let json_path = std::path::PathBuf::from("/tmp/ride_test_bad.json");
    mgr.notify_change(&json_path, Language::Json, r#"{"name": "ride", }"#);
    let json_diags = mgr.diagnostics_for(&json_path);
    assert!(!json_diags.is_empty(), "expected JSON syntax diagnostic");
    println!("[JSON DIAG] {:?}", json_diags[0].message);

    let toml_path = std::path::PathBuf::from("/tmp/ride_test_bad.toml");
    mgr.notify_change(&toml_path, Language::Toml, "[ui\naccent = 1");
    let toml_diags = mgr.diagnostics_for(&toml_path);
    assert!(!toml_diags.is_empty(), "expected TOML syntax diagnostic");
    println!("[TOML DIAG] {:?}", toml_diags[0].message);
}

#[test]
fn test_lsp_fallback_regression_fixes() {
    let mut mgr = LspManager::new(std::path::PathBuf::from("."), |_| {});

    // 1. PlainText & Markdown produce ZERO false positives on prose/numbered lists
    let pt_path = std::path::PathBuf::from("/tmp/ride_test_notes.txt");
    mgr.notify_change(&pt_path, Language::PlainText, "1) First item\n2) Second item\nIt's fine (really)");
    assert!(mgr.diagnostics_for(&pt_path).is_empty(), "PlainText should have no false positives");

    let md_path = std::path::PathBuf::from("/tmp/ride_test_readme.md");
    mgr.notify_change(&md_path, Language::Markdown, "# Title\n1) Step one :)\nDon't panic (\n");
    assert!(mgr.diagnostics_for(&md_path).is_empty(), "Markdown should have no false positives");

    // 2. HTML: apostrophe in prose does NOT trigger Unclosed '('; real unclosed tag IS caught
    let html_ok = std::path::PathBuf::from("/tmp/ride_test_ok.html");
    mgr.notify_change(&html_ok, Language::Html, "<p>(don't forget)</p><br><img src=\"a.png\">");
    assert!(mgr.diagnostics_for(&html_ok).is_empty(), "Valid HTML should have no diagnostics");

    let html_bad = std::path::PathBuf::from("/tmp/ride_test_bad.html");
    mgr.notify_change(&html_bad, Language::Html, "<div><span>hello</div>");
    assert!(!mgr.diagnostics_for(&html_bad).is_empty(), "Unclosed HTML tag should be reported");

    // 3. JSONC comments & trailing commas are accepted
    let jsonc_path = std::path::PathBuf::from("/tmp/ride_test_ok.jsonc");
    mgr.notify_change(&jsonc_path, Language::Json, "{\n  // comment\n  /* block */\n  \"a\": 1,\n}");
    assert!(mgr.diagnostics_for(&jsonc_path).is_empty(), "Valid JSONC should have no diagnostics");

    // 4. JSON UTF-8 column accuracy (char col, not byte col)
    let json_utf8 = std::path::PathBuf::from("/tmp/ride_test_utf8.json");
    mgr.notify_change(&json_utf8, Language::Json, "{\"şehir\": \"İstanbul\", \"bozuk\": }");
    let d = mgr.diagnostics_for(&json_utf8);
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].start_col, 31, "UTF-8 char col should be 31, got {}", d[0].start_col);

    // 5. Go raw backtick string with `{` and `/* { */` comment produce zero false positives
    let go_path = std::path::PathBuf::from("/tmp/ride_test_ok.go");
    mgr.notify_change(&go_path, Language::Go, "package main\n/* { */\nfunc main() { s := `hello {` }\n");
    assert!(mgr.diagnostics_for(&go_path).is_empty(), "Go raw string/comment should not cause Unclosed brace");

    // 6. C catalog does not leak C++ std:: symbols; JS does not leak TS interface
    let c_items = LspManager::local_completions(Language::C, "std", "", true);
    assert!(!c_items.iter().any(|i| i.label.starts_with("std::")), "C should not suggest std::*");
    let js_items = LspManager::local_completions(Language::JavaScript, "interfac", "", false);
    assert!(!js_items.iter().any(|i| i.label == "interface"), "JS should not suggest TS interface");

    // 7. Damerau-Levenshtein transpositions & console typo
    assert_eq!(suggest_typo_fix(Language::Go, "fucn", "").as_deref(), Some("func"));
    assert_eq!(suggest_typo_fix(Language::Python, "lne", "").as_deref(), Some("len"));
    assert_eq!(suggest_typo_fix(Language::JavaScript, "consol", "").as_deref(), Some("console"));

    // 8. Rust broken rustup proxy falls back cleanly to generic diagnostics (unclosed brace caught)
    let rs_path = std::path::PathBuf::from("/tmp/ride_test_broken.rs");
    mgr.notify_change(&rs_path, Language::Rust, "fn main() {\n    let x = 1;\n");
    assert!(!mgr.diagnostics_for(&rs_path).is_empty(), "Rust fallback should catch unclosed brace when rust-analyzer is missing/broken");
}
