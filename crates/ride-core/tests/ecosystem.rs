use ride_core::{
    shell_quote, Language, PluginManager, PluginRegistry, SshTarget, TextBuffer, ToolKind,
    ToolchainManager, LARGE_FILE_BYTES, LARGE_FILE_LINES,
};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn unique_temp_dir(label: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("time")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "ride-ecosystem-{label}-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn plugin_registry_load_bundled_and_search() {
    let root = workspace_root();
    let registry = PluginRegistry::load_bundled(&root).expect("load bundled registry.json");
    assert_eq!(registry.plugins.len(), 3);

    let all = registry.search("");
    assert_eq!(all.len(), 3);

    let todo_hits = registry.search("TODO");
    assert_eq!(todo_hits.len(), 1);
    assert_eq!(todo_hits[0].id, "todo-scanner");
    assert_eq!(
        todo_hits[0].source_path.as_deref(),
        Some("plugins/todo-scanner")
    );

    let git_hits = registry.search("vcs");
    assert_eq!(git_hits.len(), 1);
    assert_eq!(git_hits[0].id, "git-stats");

    let json_hits = registry.search("pretty-print");
    assert_eq!(json_hits.len(), 1);
    assert_eq!(json_hits[0].id, "json-formatter");

    assert!(registry.search("definitely-nonexistent-plugin-xyz").is_empty());
}

#[test]
fn plugin_install_from_path_execute_bundled_and_uninstall() {
    let root = workspace_root();
    let temp = unique_temp_dir("install-exec");
    let plugins_dir = temp.join("installed_plugins");
    let sample_ws = temp.join("sample_workspace");
    fs::create_dir_all(&sample_ws).unwrap();
    fs::write(
        sample_ws.join("main.rs"),
        "// TODO: refactor parser\nfn main() {}\n// FIXME: handle EOF\n// HACK: quick workaround\n",
    )
    .unwrap();

    let mut mgr = PluginManager::new();

    // Install bundled todo-scanner and json-formatter
    let todo_src = root.join("plugins").join("todo-scanner");
    let installed_todo = mgr
        .install_from_path(&todo_src, &plugins_dir)
        .expect("install todo-scanner");
    assert_eq!(installed_todo.manifest.id, "todo-scanner");
    assert!(mgr.get("todo-scanner").is_some());

    let json_src = root.join("plugins").join("json-formatter");
    let installed_json = mgr
        .install_from_path(&json_src, &plugins_dir)
        .expect("install json-formatter");
    assert_eq!(installed_json.manifest.id, "json-formatter");
    assert_eq!(mgr.list().len(), 2);

    // Execute todo-scanner on sample workspace
    let todo_out = mgr
        .execute_command(
            "todo-scanner.scan",
            &json!({ "workspace_root": sample_ws.to_string_lossy() }),
        )
        .expect("execute todo-scanner");
    assert_eq!(todo_out.exit_code, 0);
    let todo_json = todo_out.json.expect("todo-scanner JSON output");
    assert_eq!(todo_json["count"], 3);
    assert_eq!(todo_json["counts"]["TODO"], 1);
    assert_eq!(todo_json["counts"]["FIXME"], 1);
    assert_eq!(todo_json["counts"]["HACK"], 1);

    // Execute json-formatter on valid and invalid JSON
    let fmt_out = mgr
        .execute_command(
            "json-formatter.format",
            &json!({ "text": "{\"b\":2,\"a\":1}", "indent": 2, "sort_keys": true }),
        )
        .expect("execute json-formatter");
    let fmt_json = fmt_out.json.expect("json-formatter JSON output");
    assert_eq!(fmt_json["valid"], true);
    assert_eq!(fmt_json["formatted"], "{\n  \"a\": 1,\n  \"b\": 2\n}");

    let bad_fmt_out = mgr
        .execute_command("json-formatter.format", &json!({ "text": "{bad json" }))
        .expect("execute json-formatter on invalid input");
    let bad_fmt_json = bad_fmt_out.json.expect("invalid JSON report");
    assert_eq!(bad_fmt_json["valid"], false);

    // Execute git-stats against the RIDE workspace itself
    let git_src = root.join("plugins").join("git-stats");
    mgr.install_from_path(&git_src, &plugins_dir)
        .expect("install git-stats");
    let git_out = mgr
        .execute_command(
            "git-stats.report",
            &json!({ "workspace_root": root.to_string_lossy() }),
        )
        .expect("execute git-stats");
    let git_json = git_out.json.expect("git-stats JSON output");
    assert!(git_json["is_git_repo"].is_boolean());

    // Uninstall todo-scanner cleanly
    mgr.uninstall("todo-scanner").expect("uninstall todo-scanner");
    assert!(mgr.get("todo-scanner").is_none());
    assert!(!plugins_dir.join("todo-scanner").exists());
    assert!(mgr.uninstall("todo-scanner").is_err());

    let _ = fs::remove_dir_all(&temp);
}

#[test]
fn plugin_scaffold_creates_runnable_plugin() {
    let temp = unique_temp_dir("scaffold");
    let plugin_dir = PluginManager::scaffold_plugin(&temp, "hello-world", "Hello World")
        .expect("scaffold starter plugin");
    assert!(plugin_dir.join("ride-plugin.toml").is_file());
    assert!(plugin_dir.join("run.sh").is_file());

    let mut mgr = PluginManager::new();
    let warnings = mgr.discover_in_dirs(&[temp.clone()]);
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    assert!(mgr.get("hello-world").is_some());

    let out = mgr
        .execute_command("hello-world.hello", &json!({}))
        .expect("run scaffolded plugin");
    assert_eq!(out.exit_code, 0);
    let parsed = out.json.expect("scaffolded plugin outputs JSON");
    assert_eq!(parsed["ok"], true);
    assert_eq!(parsed["plugin"], "hello-world");

    let _ = fs::remove_dir_all(&temp);
}

#[test]
fn toolchain_catalog_detect_all_and_resolve_binary() {
    let tc = ToolchainManager::new();
    let catalog = tc.catalog();
    let expected_ids = [
        "rust-analyzer",
        "pyright-langserver",
        "typescript-language-server",
        "clangd",
        "gopls",
        "codelldb",
        "debugpy",
    ];
    for id in expected_ids {
        assert!(
            catalog.iter().any(|s| s.id == id),
            "missing built-in tool: {id}"
        );
    }
    assert_eq!(
        tc.get("codelldb").expect("codelldb").kind,
        ToolKind::Dap
    );
    assert_eq!(
        tc.get("rust-analyzer").expect("rust-analyzer").kind,
        ToolKind::Lsp
    );

    let start = Instant::now();
    let statuses = tc.detect_all();
    assert_eq!(statuses.len(), catalog.len());
    assert!(
        start.elapsed().as_secs() < 5,
        "detect_all must be purely local and fast"
    );

    // `sh` exists on POSIX systems; a bogus binary must resolve to None
    #[cfg(unix)]
    assert!(ToolchainManager::resolve_binary("sh").is_some());
    assert!(ToolchainManager::resolve_binary("ride-nonexistent-binary-99999").is_none());
}

#[test]
fn ssh_target_parse_display_and_shell_quote() {
    let t1 = SshTarget::parse("ssh://alice@dev.example.com:2222/srv/project")
        .expect("parse full ssh url");
    assert_eq!(t1.user.as_deref(), Some("alice"));
    assert_eq!(t1.host, "dev.example.com");
    assert_eq!(t1.port, Some(2222));
    assert_eq!(t1.path, "/srv/project");
    assert_eq!(
        t1.display_spec(),
        "ssh://alice@dev.example.com:2222/srv/project"
    );
    assert_eq!(SshTarget::parse(&t1.display_spec()).unwrap(), t1);

    let t2 = SshTarget::parse("bob@10.0.0.5:/home/bob/repo").expect("parse user@host:/path");
    assert_eq!(t2.user.as_deref(), Some("bob"));
    assert_eq!(t2.host, "10.0.0.5");
    assert_eq!(t2.port, None);
    assert_eq!(t2.path, "/home/bob/repo");
    assert_eq!(t2.display_spec(), "bob@10.0.0.5:/home/bob/repo");

    let t3 = SshTarget::parse("buildbox:/var/www").expect("parse host:/path");
    assert_eq!(t3.user, None);
    assert_eq!(t3.host, "buildbox");
    assert_eq!(t3.port, None);
    assert_eq!(t3.path, "/var/www");
    assert_eq!(t3.display_spec(), "buildbox:/var/www");

    let t4 = SshTarget::parse("ssh://myhost/opt/app").expect("parse ssh://host/path");
    assert_eq!(t4.user, None);
    assert_eq!(t4.host, "myhost");
    assert_eq!(t4.port, None);
    assert_eq!(t4.path, "/opt/app");

    // Invalid inputs
    for bad in [
        "",
        "   ",
        "no-colon-host",
        "user@host:",
        "@host:/path",
        ":/path",
        "ssh://",
        "ssh://user@host:0/path",
        "ssh://user@host:notaport/path",
        "-evil-host:/path",
        "bad user@host:/path",
    ] {
        assert!(
            SshTarget::parse(bad).is_err(),
            "expected error for invalid SSH target: {bad:?}"
        );
    }

    // shell_quote tests
    assert_eq!(shell_quote(""), "''");
    assert_eq!(shell_quote("simple"), "'simple'");
    assert_eq!(shell_quote("path with spaces"), "'path with spaces'");
    assert_eq!(shell_quote("it's $(rm -rf /)"), "'it'\\''s $(rm -rf /)'");
}

#[test]
fn large_file_mode_detection_and_fast_editing() {
    assert_eq!(LARGE_FILE_BYTES, 2 * 1024 * 1024);
    assert_eq!(LARGE_FILE_LINES, 50_000);

    let small = TextBuffer::from_text("fn main() {}\n", Language::Rust);
    assert!(!small.is_large_file());
    assert_eq!(small.byte_len(), 13);

    // 60,000-line buffer
    let mut big_text = String::with_capacity(60_000 * 24);
    for i in 0..60_000 {
        big_text.push_str("let line_value = ");
        big_text.push_str(&i.to_string());
        big_text.push_str(";\n");
    }

    let start = Instant::now();
    let mut buf = TextBuffer::from_text(&big_text, Language::Rust);
    assert!(buf.line_count() >= 60_000);
    assert!(buf.byte_len() == big_text.len());
    assert!(buf.is_large_file());

    // Fast edit at the start of the 60k-line buffer
    buf.insert_str("// header\n");
    assert_eq!(buf.line_text(0), "// header");
    assert!(
        start.elapsed().as_secs() < 5,
        "creating and editing a 60k-line buffer should be fast"
    );
}
