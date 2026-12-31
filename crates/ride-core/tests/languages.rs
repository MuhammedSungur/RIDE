use ride_core::{Language, TextBuffer};
use std::path::Path;

#[test]
fn test_language_detection_all_extensions() {
    let cases = [
        ("main.rs", Language::Rust),
        ("app.py", Language::Python),
        ("index.js", Language::JavaScript),
        ("App.tsx", Language::TypeScript),
        ("main.c", Language::C),
        ("engine.cpp", Language::Cpp),
        ("server.go", Language::Go),
        ("Main.java", Language::Java),
        ("index.html", Language::Html),
        ("style.css", Language::Css),
        ("package.json", Language::Json),
        ("Cargo.toml", Language::Toml),
        ("README.md", Language::Markdown),
        ("deploy.sh", Language::Shell),
    ];
    for (file, expected) in cases {
        assert_eq!(Language::from_path(Path::new(file)), expected, "failed for {file}");
    }
}

#[test]
fn test_comment_toggle_per_language() {
    for (lang, sample) in [
        (Language::Rust, "let x = 1;"),
        (Language::Python, "x = 1"),
        (Language::JavaScript, "const x = 1;"),
        (Language::TypeScript, "const x: number = 1;"),
        (Language::C, "int x = 1;"),
        (Language::Cpp, "auto x = 1;"),
        (Language::Go, "x := 1"),
        (Language::Java, "int x = 1;"),
        (Language::Shell, "echo hi"),
        (Language::Toml, "key = 1"),
        (Language::Html, "<div>Hello</div>"),
        (Language::Css, "color: red;"),
        (Language::Markdown, "Hello Markdown"),
    ] {
        let mut buf = TextBuffer::from_text(sample, lang);
        buf.toggle_line_comment();
        let commented = buf.line_text(0);
        assert!(commented.starts_with(lang.comment_prefix()), "{lang:?}: {commented}");
        assert!(commented.ends_with(lang.comment_suffix()), "{lang:?}: {commented}");
        buf.toggle_line_comment();
        assert_eq!(buf.line_text(0), sample, "{lang:?} uncomment failed");
    }
}

#[test]
fn test_core_regression_fixes_across_languages() {
    // 1. PlainText & strict JSON do not get corrupted by toggle_line_comment
    let mut pt = TextBuffer::from_text("hello world", Language::PlainText);
    pt.toggle_line_comment();
    assert_eq!(pt.line_text(0), "hello world");

    let mut js = TextBuffer::from_text("{\"a\": 1}", Language::Json);
    js.toggle_line_comment();
    assert_eq!(js.line_text(0), "{\"a\": 1}");

    // 2. Rust doc comment `///` is not corrupted into `/ `
    let mut rs = TextBuffer::from_text("/// doc comment", Language::Rust);
    rs.toggle_line_comment();
    assert_eq!(rs.line_text(0), "// /// doc comment");
    rs.toggle_line_comment();
    assert_eq!(rs.line_text(0), "/// doc comment");

    // 3. Shell shebang is not corrupted
    let mut sh = TextBuffer::from_text("#!/usr/bin/env bash", Language::Shell);
    sh.toggle_line_comment();
    assert_eq!(sh.line_text(0), "#!/usr/bin/env bash");

    // 4. Multiple block comments on one line are not corrupted
    let mut css = TextBuffer::from_text("/* a */ color: red; /* b */", Language::Css);
    css.toggle_line_comment();
    assert_eq!(css.line_text(0), "/* /* a */ color: red; /* b */ */");

    // 5. Prose apostrophe in PlainText/Markdown/HTML does not auto-pair
    for lang in [Language::PlainText, Language::Markdown, Language::Html] {
        let mut b = TextBuffer::from_text("don", lang);
        b.set_cursor(0, 3, false);
        b.insert_text_smart("'");
        b.insert_text_smart("t");
        assert_eq!(b.line_text(0), "don't", "failed for {lang:?}");
    }

    // 6. C++ digit separator does not auto-pair `'`
    let mut cpp = TextBuffer::from_text("int x = 1", Language::Cpp);
    cpp.set_cursor(0, 9, false);
    cpp.insert_text_smart("'");
    cpp.insert_text_smart("000");
    assert_eq!(cpp.line_text(0), "int x = 1'000");

    // 7. Go uses tabs for smart newline & tab
    let mut go = TextBuffer::from_text("func main() {}", Language::Go);
    go.set_cursor(0, 13, false);
    go.insert_newline_smart(4);
    assert_eq!(go.line_text(1), "\t");

    // 8. Markdown/PlainText colon does NOT auto-indent
    let mut md = TextBuffer::from_text("Steps:", Language::Markdown);
    md.set_cursor(0, 6, false);
    md.insert_newline_smart(4);
    assert_eq!(md.line_text(1), "");

    // 9. Python comment ending in `:` does NOT auto-indent
    let mut py = TextBuffer::from_text("x = 1 # note:", Language::Python);
    py.set_cursor(0, 13, false);
    py.insert_newline_smart(4);
    assert_eq!(py.line_text(1), "");

    // 10. Unicode Turkish İ find_all column accuracy
    let tr = TextBuffer::from_text("İSTANBUL ankara", Language::PlainText);
    let m = tr.find_all("ankara");
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].start_col, 9);
    assert_eq!(m[0].end_col, 15);

    // 11. matching_bracket skips comments and strings
    let mut cbuf = TextBuffer::from_text("int main() { /* } */ return 0; }", Language::C);
    cbuf.set_cursor(0, 11, false);
    let pair = cbuf.matching_bracket().expect("should find matching brace");
    assert_eq!(pair.1.col, 31);

    // 12. Shebang & special filenames
    assert_eq!(
        Language::from_path_and_content(Path::new("my-script"), "#!/usr/bin/env bash\necho hi"),
        Language::Shell
    );
    assert_eq!(Language::from_path(Path::new(".bashrc")), Language::Shell);
    assert_eq!(Language::from_path(Path::new(".eslintrc")), Language::Json);
    assert_eq!(
        Language::TypeScript.lsp_language_id(Some(Path::new("App.tsx"))),
        "typescriptreact"
    );
    assert_eq!(
        Language::Css.lsp_language_id(Some(Path::new("style.scss"))),
        "scss"
    );
}

#[test]
fn test_ide_tricks_emmet_snippets_autoclose_and_links() {
    // 1. HTML `!` + Enter expands full HTML5 boilerplate ONLY on an empty page and places cursor inside <body>
    let mut html = TextBuffer::from_text("!", Language::Html);
    html.set_cursor(0, 1, false);
    html.insert_newline_smart(2);
    let full = html.rope.to_string();
    assert!(full.starts_with("<!DOCTYPE html>"), "got: {full}");
    assert!(full.contains("<body>") && full.contains("</html>"));
    assert_eq!(html.cursor.line, 8);
    assert_eq!(html.cursor.col, 2);

    // Non-empty HTML page with `!` must NOT expand boilerplate on Enter
    let mut html_non_empty = TextBuffer::from_text("<p>Hello</p>\n!", Language::Html);
    html_non_empty.set_cursor(1, 1, false);
    html_non_empty.insert_newline_smart(2);
    assert!(!html_non_empty.rope.to_string().contains("<!DOCTYPE html>"));

    // 2. HTML Emmet on Tab: `div.card#hero`, `ul>li*3`, `link:css`
    let mut e1 = TextBuffer::from_text("div.card#hero", Language::Html);
    e1.set_cursor(0, 13, false);
    assert!(e1.try_expand_on_tab(2));
    assert_eq!(e1.line_text(0), "<div id=\"hero\" class=\"card\"></div>");
    assert_eq!(e1.cursor.col, 28);

    let mut e2 = TextBuffer::from_text("ul>li*3", Language::Html);
    e2.set_cursor(0, 7, false);
    assert!(e2.try_expand_on_tab(2));
    assert_eq!(e2.rope.to_string(), "<ul>\n  <li></li>\n  <li></li>\n  <li></li>\n</ul>");
    assert_eq!(e2.cursor.line, 1);

    let mut e3 = TextBuffer::from_text("link:css", Language::Html);
    e3.set_cursor(0, 8, false);
    assert!(e3.try_expand_on_tab(2));
    assert_eq!(e3.line_text(0), "<link rel=\"stylesheet\" href=\"\">");

    // 3. HTML auto-close tag on `>` (non-void closes, void `<br>` does not)
    let mut tag = TextBuffer::from_text("<section class=\"x\"", Language::Html);
    tag.set_cursor(0, 18, false);
    tag.insert_text_smart(">");
    assert_eq!(tag.line_text(0), "<section class=\"x\"></section>");
    assert_eq!(tag.cursor.col, 19);

    let mut void_tag = TextBuffer::from_text("<br", Language::Html);
    void_tag.set_cursor(0, 3, false);
    void_tag.insert_text_smart(">");
    assert_eq!(void_tag.line_text(0), "<br>");

    // 4. Multi-language snippets on Tab (`clg`, `ifmain`, `fnm`)
    let mut js = TextBuffer::from_text("clg", Language::JavaScript);
    js.set_cursor(0, 3, false);
    assert!(js.try_expand_on_tab(2));
    assert_eq!(js.line_text(0), "console.log();");
    assert_eq!(js.cursor.col, 12);

    let mut py = TextBuffer::from_text("ifmain", Language::Python);
    py.set_cursor(0, 6, false);
    assert!(py.try_expand_on_tab(4));
    assert_eq!(py.rope.to_string(), "if __name__ == \"__main__\":\n    ");

    // 5. Auto-surround selection & smart pair backspace & smart Home
    let mut sur = TextBuffer::from_text("hello", Language::Rust);
    sur.select_all();
    sur.insert_text_smart("\"");
    assert_eq!(sur.line_text(0), "\"hello\"");

    let mut bp = TextBuffer::from_text("", Language::Rust);
    bp.insert_text_smart("(");
    assert_eq!(bp.line_text(0), "()");
    bp.backspace();
    assert_eq!(bp.line_text(0), "");

    let mut home = TextBuffer::from_text("    let x = 1;", Language::Rust);
    home.set_cursor(0, 10, false);
    home.move_home(false);
    assert_eq!(home.cursor.col, 4);
    home.move_home(false);
    assert_eq!(home.cursor.col, 0);

    // 6. Markdown list & numbered list continuation + empty-marker clear
    let mut md = TextBuffer::from_text("1. First", Language::Markdown);
    md.set_cursor(0, 8, false);
    md.insert_newline_smart(2);
    assert_eq!(md.line_text(1), "2. ");
    md.insert_newline_smart(2);
    assert_eq!(md.line_text(1), "");

    // 7. Ctrl+Click file link resolution across HTML, JS/TS, Rust, C, Markdown
    let ws = Path::new("/home/sungur/Belgeler/Code/RIDE");
    let html_line = r#"<link rel="stylesheet" href="Cargo.toml">"#;
    let link = ride_core::resolve_file_link(html_line, 33, Language::Html, None, ws)
        .expect("should resolve Cargo.toml from HTML href");
    assert!(link.exists);
    assert!(link.path.ends_with("Cargo.toml"));

    let missing_line = r#"<script src="does_not_exist_xyz.js"></script>"#;
    let missing = ride_core::resolve_file_link(missing_line, 18, Language::Html, None, ws)
        .expect("should return unresolved target for explicit quoted file path");
    assert!(!missing.exists);
    assert_eq!(missing.raw_target, "does_not_exist_xyz.js");

    let rs_mod = "pub mod tricks;";
    let rs_file = ws.join("crates/ride-core/src/lib.rs");
    let mod_link = ride_core::resolve_file_link(rs_mod, 10, Language::Rust, Some(&rs_file), ws)
        .expect("should resolve Rust `pub mod tricks;` to tricks.rs");
    assert!(mod_link.exists);
    assert!(mod_link.path.ends_with("tricks.rs"));

    // 8. HTML smart completion expansion: `!`, `<div`, `href` -> `href=""`, boolean `disabled`
    let (bp_text, bp_line, _) =
        ride_core::expand_html_completion("!", "HTML5 boilerplate", false, false, "", 2).unwrap();
    assert!(bp_text.starts_with("<!DOCTYPE html>"));
    assert_eq!(bp_line, 8);

    let (tag_text, _, tag_col) =
        ride_core::expand_html_completion("div", "tag", true, false, "", 2).unwrap();
    assert_eq!(tag_text, "div></div>");
    assert_eq!(tag_col, 4);

    let (attr_text, _, attr_col) =
        ride_core::expand_html_completion("href", "attr", false, false, "", 2).unwrap();
    assert_eq!(attr_text, "href=\"\"");
    assert_eq!(attr_col, 6);

    let (bool_attr, _, _) =
        ride_core::expand_html_completion("disabled", "attr", false, false, "", 2).unwrap();
    assert_eq!(bool_attr, "disabled");
}
