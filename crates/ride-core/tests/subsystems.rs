use ride_core::buffer::{CursorDirection, TextBuffer};
use ride_core::dap::{
    encode_dap_message, read_dap_message, BreakpointManager, DapClient, DapEvent,
};
use ride_core::git::{
    blame_line, checkout_branch, commit, diff_file, discard_file, file_line_diffs, list_branches,
    parse_unified_diff_line_markers, stage_all, stage_file, unstage_file, GitFileState, GitStatus,
    LineDiffKind,
};
use ride_core::language::Language;
use ride_core::plugin::{PluginManager, PLUGIN_MANIFEST_FILE};
use ride_core::search::{
    replace_in_workspace, search_workspace, search_workspace_with_options, SearchOptions,
};
use serde_json::json;
use std::collections::VecDeque;
use std::fs;
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("ride_core_test_{prefix}_{pid}_{id}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp test dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn run_git_cmd(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

// =============================================================================
// 1. Git Subsystem Tests
// =============================================================================

#[test]
fn test_git_stage_unstage_commit_discard_diff_blame_branches() {
    let tmp = TempDir::new("git");
    let root = tmp.path();

    run_git_cmd(root, &["init", "-b", "main"]);
    run_git_cmd(root, &["config", "user.name", "Ride Tester"]);
    run_git_cmd(root, &["config", "user.email", "tester@ride.dev"]);

    let file_a = root.join("hello.txt");
    fs::write(&file_a, "line1\nline2\nline3\nline4\n").unwrap();

    // Untracked initially
    let status = GitStatus::query(root);
    assert_eq!(status.files.get(&file_a), Some(&GitFileState::Untracked));

    // Stage and unstage
    stage_file(root, &file_a).unwrap();
    let status = GitStatus::query(root);
    assert_eq!(status.files.get(&file_a), Some(&GitFileState::Added));

    unstage_file(root, &file_a).unwrap();
    let status = GitStatus::query(root);
    assert_eq!(status.files.get(&file_a), Some(&GitFileState::Untracked));

    // Stage all & commit
    stage_all(root).unwrap();
    let commit_out = commit(root, "Initial commit").unwrap();
    assert!(commit_out.contains("Initial commit"));

    let status = GitStatus::query(root);
    assert_eq!(status.branch.as_deref(), Some("main"));
    assert!(status.files.is_empty());

    // Blame line 2
    let blame = blame_line(root, &file_a, 2).unwrap();
    assert_eq!(blame.author, "Ride Tester");
    assert_eq!(blame.summary, "Initial commit");
    assert_eq!(blame.commit.len(), 40);
    assert_eq!(blame.date.len(), 10); // YYYY-MM-DD

    // Modify line2, delete line4, add line5
    fs::write(&file_a, "line1\nline2_mod\nline3\nline5_added\n").unwrap();
    let unstaged_diff = diff_file(root, "hello.txt", false).unwrap();
    assert!(unstaged_diff.contains("-line2"));
    assert!(unstaged_diff.contains("+line2_mod"));

    let markers = file_line_diffs(root, &file_a);
    assert_eq!(markers.get(&1), Some(&LineDiffKind::Modified));
    assert_eq!(markers.get(&3), Some(&LineDiffKind::Modified));

    // Stage and check staged diff
    stage_file(root, &file_a).unwrap();
    let staged_diff = diff_file(root, "hello.txt", true).unwrap();
    assert!(staged_diff.contains("+line2_mod"));

    // Unstage and discard tracked file
    unstage_file(root, &file_a).unwrap();
    discard_file(root, &file_a).unwrap();
    assert_eq!(
        fs::read_to_string(&file_a).unwrap(),
        "line1\nline2\nline3\nline4\n"
    );

    // Discard untracked file
    let untracked = root.join("temp_untracked.txt");
    fs::write(&untracked, "scratch").unwrap();
    assert!(untracked.exists());
    discard_file(root, &untracked).unwrap();
    assert!(!untracked.exists());

    // Branches: create feature branch, list, checkout
    run_git_cmd(root, &["branch", "feature/ide"]);
    let branches = list_branches(root).unwrap();
    assert!(branches.contains(&"main".to_string()));
    assert!(branches.contains(&"feature/ide".to_string()));

    checkout_branch(root, "feature/ide").unwrap();
    let status = GitStatus::query(root);
    assert_eq!(status.branch.as_deref(), Some("feature/ide"));
}

#[test]
fn test_parse_unified_diff_line_markers_added_modified_deleted() {
    let diff = "\
@@ -2,0 +3,2 @@
+added_1
+added_2
@@ -10,1 +12,1 @@
-old
+new
@@ -20,3 +21,0 @@
-del1
-del2
-del3
";
    let markers = parse_unified_diff_line_markers(diff);
    assert_eq!(markers.get(&2), Some(&LineDiffKind::Added));
    assert_eq!(markers.get(&3), Some(&LineDiffKind::Added));
    assert_eq!(markers.get(&11), Some(&LineDiffKind::Modified));
    assert_eq!(markers.get(&20), Some(&LineDiffKind::Deleted));
}

// =============================================================================
// 2. Workspace Search & Replace Tests
// =============================================================================

#[test]
fn test_workspace_search_options_and_replace() {
    let tmp = TempDir::new("search");
    let root = tmp.path();

    // Initialize git repo so .gitignore is respected by `ignore`
    run_git_cmd(root, &["init"]);
    fs::write(root.join(".gitignore"), "ignored_dir/\n*.log\n").unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join("ignored_dir")).unwrap();

    fs::write(
        root.join("src/main.rs"),
        "fn main() {\n    let foo = 1;\n    let foobar = 2;\n    let Foo = 3;\n}\n",
    )
    .unwrap();
    fs::write(
        root.join("src/lib.ts"),
        "export const foo = 42;\nexport const bar = 'foo_bar';\n",
    )
    .unwrap();
    fs::write(root.join("ignored_dir/secret.rs"), "let foo = 999;\n").unwrap();
    fs::write(root.join("debug.log"), "foo in log\n").unwrap();

    // 1. Backwards-compatible search_workspace
    let basic = search_workspace(root, "foo", 50);
    assert!(basic.iter().all(|m| !m.rel_path.contains("ignored_dir")));
    assert!(basic.iter().all(|m| !m.rel_path.ends_with(".log")));
    assert_eq!(basic.len(), 5);

    // 2. Case-sensitive + whole-word + include_glob
    let opts = SearchOptions {
        case_sensitive: true,
        whole_word: true,
        include_glob: Some("*.rs".to_string()),
        ..SearchOptions::default()
    };
    let rs_exact = search_workspace_with_options(root, "foo", &opts).unwrap();
    assert_eq!(rs_exact.len(), 1);
    assert_eq!(rs_exact[0].rel_path, "src/main.rs");
    assert_eq!(rs_exact[0].line, 1);

    // 3. Regex search + exclude_glob
    let regex_opts = SearchOptions {
        regex: true,
        exclude_glob: Some("*.ts".to_string()),
        ..SearchOptions::default()
    };
    let regex_hits = search_workspace_with_options(root, r"let\s+\w+\s*=\s*\d+", &regex_opts).unwrap();
    assert_eq!(regex_hits.len(), 3);

    // 4. Respect gitignore = false finds ignored_dir
    let all_opts = SearchOptions {
        respect_gitignore: false,
        ..SearchOptions::default()
    };
    let all_hits = search_workspace_with_options(root, "foo", &all_opts).unwrap();
    assert!(all_hits.iter().any(|m| m.rel_path.contains("ignored_dir")));

    // 5. Dry-run replace does not modify files
    let dry = replace_in_workspace(root, "foo", "baz", &opts, true).unwrap();
    assert!(dry.dry_run);
    assert_eq!(dry.files_matched, 1);
    assert_eq!(dry.files_modified, 0);
    assert_eq!(dry.total_matches, 1);
    assert_eq!(dry.total_replacements, 1);
    assert!(fs::read_to_string(root.join("src/main.rs"))
        .unwrap()
        .contains("let foo = 1;"));

    // 6. Real replace modifies only whole-word case-sensitive `foo` in `*.rs`
    let applied = replace_in_workspace(root, "foo", "baz", &opts, false).unwrap();
    assert!(!applied.dry_run);
    assert_eq!(applied.files_modified, 1);
    assert_eq!(applied.total_replacements, 1);
    let updated = fs::read_to_string(root.join("src/main.rs")).unwrap();
    assert!(updated.contains("let baz = 1;"));
    assert!(updated.contains("let foobar = 2;"));
    assert!(updated.contains("let Foo = 3;"));
}

// =============================================================================
// 3. Multi-Cursor & Code Folding Tests
// =============================================================================

#[test]
fn test_multi_cursor_editing_and_ctrl_d() {
    let mut buf = TextBuffer::from_text("alpha one\nalpha two\nalpha three", Language::PlainText);
    assert_eq!(buf.cursor_count(), 1);

    // Add cursors below and above
    buf.set_cursor(1, 5, false);
    buf.add_cursor_above();
    buf.add_cursor_below();
    assert_eq!(buf.cursor_count(), 3);

    // Insert across all 3 cursors
    buf.insert_str_multi("_X");
    assert_eq!(
        buf.rope.to_string(),
        "alpha_X one\nalpha_X two\nalpha_X three"
    );

    // Backspace across all 3 cursors
    buf.backspace_multi();
    buf.backspace_multi();
    assert_eq!(buf.rope.to_string(), "alpha one\nalpha two\nalpha three");

    // Forward delete across all 3 cursors
    buf.delete_multi();
    assert_eq!(buf.rope.to_string(), "alphaone\nalphatwo\nalphathree");

    // Move cursors up until they merge
    buf.move_cursors(CursorDirection::Up, false);
    buf.move_cursors(CursorDirection::Up, false);
    assert_eq!(buf.cursor_count(), 1);

    // Clear and test Ctrl+D (`add_next_occurrence`)
    buf.clear_secondary_cursors();
    buf.set_cursor(0, 1, false);
    assert!(buf.add_next_occurrence()); // selects "alphaone" -> wait, let's test on clean words
    let mut buf2 = TextBuffer::from_text("let x = foo + foo + foo;", Language::Rust);
    buf2.set_cursor(0, 9, false); // inside first "foo"
    assert!(buf2.add_next_occurrence()); // selects first "foo"
    assert_eq!(buf2.selected_text().as_deref(), Some("foo"));
    assert_eq!(buf2.cursor_count(), 1);

    assert!(buf2.add_next_occurrence()); // adds 2nd "foo"
    assert_eq!(buf2.cursor_count(), 2);

    assert!(buf2.add_next_occurrence()); // adds 3rd "foo"
    assert_eq!(buf2.cursor_count(), 3);

    assert!(!buf2.add_next_occurrence()); // no 4th occurrence

    buf2.insert_str_multi("bar");
    assert_eq!(buf2.rope.to_string(), "let x = bar + bar + bar;");
}

#[test]
fn test_code_folding_state() {
    let mut buf = TextBuffer::from_text("l0\nl1\nl2\nl3\nl4\nl5", Language::Rust);
    assert_eq!(buf.visible_lines(), vec![0, 1, 2, 3, 4, 5]);
    assert!(!buf.is_line_hidden(2));

    // Fold lines 1..=3 (hides 2 and 3, keeps 1 visible)
    assert!(buf.toggle_fold(1, 3));
    assert!(!buf.is_line_hidden(1));
    assert!(buf.is_line_hidden(2));
    assert!(buf.is_line_hidden(3));
    assert!(!buf.is_line_hidden(4));
    assert_eq!(buf.visible_lines(), vec![0, 1, 4, 5]);

    // Toggling again unfolds
    assert!(!buf.toggle_fold(1, 3));
    assert_eq!(buf.visible_lines(), vec![0, 1, 2, 3, 4, 5]);

    // Multiple folds + unfold_all
    assert!(buf.toggle_fold(0, 2));
    assert!(buf.toggle_fold(3, 5));
    assert_eq!(buf.visible_lines(), vec![0, 3]);
    buf.unfold_all();
    assert_eq!(buf.visible_lines(), vec![0, 1, 2, 3, 4, 5]);
}

// =============================================================================
// 4. DAP Client & BreakpointManager Tests (In-Memory Pipe Transport)
// =============================================================================

struct MemPipeInner {
    buf: VecDeque<u8>,
    closed: bool,
}

#[derive(Clone)]
struct MemPipe {
    state: Arc<(Mutex<MemPipeInner>, Condvar)>,
}

impl MemPipe {
    fn new() -> Self {
        Self {
            state: Arc::new((
                Mutex::new(MemPipeInner {
                    buf: VecDeque::new(),
                    closed: false,
                }),
                Condvar::new(),
            )),
        }
    }

    fn close(&self) {
        let (lock, cv) = &*self.state;
        if let Ok(mut g) = lock.lock() {
            g.closed = true;
            cv.notify_all();
        }
    }
}

impl Read for MemPipe {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let (lock, cv) = &*self.state;
        let mut g = lock.lock().unwrap();
        while g.buf.is_empty() && !g.closed {
            g = cv.wait(g).unwrap();
        }
        let mut n = 0;
        while n < out.len() {
            if let Some(b) = g.buf.pop_front() {
                out[n] = b;
                n += 1;
            } else {
                break;
            }
        }
        Ok(n)
    }
}

impl Write for MemPipe {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let (lock, cv) = &*self.state;
        let mut g = lock.lock().unwrap();
        g.buf.extend(data);
        cv.notify_all();
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn test_dap_framing_and_full_mock_session() {
    // Test raw framing round-trip
    let sample = json!({"seq": 1, "type": "request", "command": "initialize"});
    let encoded = encode_dap_message(&sample);
    let mut cursor = io::Cursor::new(encoded);
    let decoded = read_dap_message(&mut cursor).unwrap().unwrap();
    assert_eq!(decoded, sample);

    // Test BreakpointManager
    let mut bpm = BreakpointManager::new();
    let main_rs = PathBuf::from("/workspace/src/main.rs");
    assert!(bpm.toggle(&main_rs, 10));
    assert!(bpm.toggle(&main_rs, 25));
    assert!(bpm.set_condition(&main_rs, 10, Some("x > 5".to_string())));
    assert_eq!(bpm.list_for_file(&main_rs).len(), 2);
    assert_eq!(bpm.list_for_file(&main_rs)[0].condition.as_deref(), Some("x > 5"));
    assert!(!bpm.toggle(&main_rs, 25)); // removed
    assert_eq!(bpm.list_all().len(), 1);
    bpm.clear_file(&main_rs);
    assert!(bpm.list_all().is_empty());

    // Bidirectional in-memory mock DAP server
    let c2s = MemPipe::new();
    let s2c = MemPipe::new();

    let server_in = c2s.clone();
    let mut server_out = s2c.clone();
    let server_handle = thread::spawn(move || {
        let mut reader = BufReader::new(server_in);
        let mut seq = 1i64;
        while let Ok(Some(req)) = read_dap_message(&mut reader) {
            let req_seq = req["seq"].as_i64().unwrap();
            let cmd = req["command"].as_str().unwrap_or("");
            let body = match cmd {
                "initialize" => json!({"supportsConfigurationDoneRequest": true}),
                "setBreakpoints" => json!({
                    "breakpoints": [
                        {"id": 1, "verified": true, "line": 12}
                    ]
                }),
                "continue" => json!({"allThreadsContinued": true}),
                "stackTrace" => json!({
                    "stackFrames": [
                        {"id": 100, "name": "main", "source": {"path": "/workspace/src/main.rs"}, "line": 12, "column": 1}
                    ]
                }),
                "scopes" => json!({
                    "scopes": [
                        {"name": "Locals", "variablesReference": 200, "expensive": false}
                    ]
                }),
                "variables" => json!({
                    "variables": [
                        {"name": "count", "value": "42", "type": "i32", "variablesReference": 0}
                    ]
                }),
                "evaluate" => json!({"result": "84"}),
                _ => json!({}),
            };

            let resp = json!({
                "seq": seq,
                "type": "response",
                "request_seq": req_seq,
                "success": true,
                "command": cmd,
                "body": body,
            });
            seq += 1;
            let _ = server_out.write_all(&encode_dap_message(&resp));

            if cmd == "launch" {
                let ev = json!({
                    "seq": seq,
                    "type": "event",
                    "event": "stopped",
                    "body": {"reason": "breakpoint", "threadId": 1, "allThreadsStopped": true}
                });
                seq += 1;
                let _ = server_out.write_all(&encode_dap_message(&ev));
            }
            if cmd == "disconnect" {
                let ev = json!({
                    "seq": seq,
                    "type": "event",
                    "event": "terminated",
                    "body": {"restart": false}
                });
                let _ = server_out.write_all(&encode_dap_message(&ev));
                break;
            }
        }
        server_out.close();
    });

    let client = DapClient::from_io(s2c, c2s.clone());
    let caps = client.initialize("lldb").unwrap();
    assert_eq!(caps["supportsConfigurationDoneRequest"], true);

    let bps = client.set_breakpoints(&main_rs, &[12]).unwrap();
    assert_eq!(bps.len(), 1);
    assert!(bps[0].verified);
    assert_eq!(bps[0].line, Some(12));

    client.configuration_done().unwrap();
    client.launch(json!({"program": "./app"})).unwrap();

    let stopped = client
        .recv_event_timeout(Duration::from_secs(2))
        .expect("expected Stopped event");
    assert!(matches!(
        stopped,
        DapEvent::Stopped {
            ref reason,
            thread_id: Some(1),
            ..
        } if reason == "breakpoint"
    ));

    let frames = client.stack_trace(1).unwrap();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].name, "main");
    assert_eq!(frames[0].line, 12);

    let scopes = client.scopes(100).unwrap();
    assert_eq!(scopes.len(), 1);
    assert_eq!(scopes[0].variables_reference, 200);

    let vars = client.variables(200).unwrap();
    assert_eq!(vars.len(), 1);
    assert_eq!(vars[0].name, "count");
    assert_eq!(vars[0].value, "42");

    let eval = client.evaluate("count * 2", Some(100), Some("repl")).unwrap();
    assert_eq!(eval, "84");

    client.next(1).unwrap();
    client.step_in(1).unwrap();
    client.step_out(1).unwrap();
    client.pause(1).unwrap();
    assert!(client.continue_exec(1).unwrap());
    client.disconnect(true).unwrap();

    c2s.close();
    server_handle.join().unwrap();
}

// =============================================================================
// 5. Plugin / Extension System Tests
// =============================================================================

#[test]
fn test_plugin_discovery_enable_disable_and_command_execution() {
    let tmp = TempDir::new("plugins");
    let global_dir = tmp.path().join("global");
    let ws_dir = tmp.path().join("workspace_plugins");

    let p1 = global_dir.join("echo-plugin");
    fs::create_dir_all(&p1).unwrap();
    fs::write(
        p1.join(PLUGIN_MANIFEST_FILE),
        r#"
id = "echo-plugin"
name = "Echo Plugin"
version = "1.0.0"
description = "Echoes JSON stdin"
enabled = true

[[commands]]
id = "echo.run"
title = "Echo Context"
executable = "sh"
args = ["-c", "cat"]

[[keybindings]]
key = "Ctrl+Alt+E"
command = "echo.run"
when = "editorFocus"

[[lsp_servers]]
language = "zig"
command = "zls"
args = []
root_markers = ["build.zig"]

[[themes]]
name = "Oceanic"
path = "themes/oceanic.toml"

[[languages]]
name = "Zig"
extensions = ["zig"]
comment_prefix = "// "
"#,
    )
    .unwrap();

    // Workspace plugin overrides version of echo-plugin
    let p1_override = ws_dir.join("echo-plugin-ws");
    fs::create_dir_all(&p1_override).unwrap();
    fs::write(
        p1_override.join(PLUGIN_MANIFEST_FILE),
        r#"
id = "echo-plugin"
name = "Echo Plugin (Workspace)"
version = "2.0.0"
description = "Workspace override"
enabled = true

[[commands]]
id = "echo.run"
title = "Echo Context"
executable = "sh"
args = ["-c", "cat"]

[[lsp_servers]]
language = "zig"
command = "zls-custom"
args = ["--log-level", "info"]
root_markers = ["build.zig"]
"#,
    )
    .unwrap();

    let mut mgr = PluginManager::new();
    let warnings = mgr.discover_in_dirs(&[global_dir, ws_dir]);
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");

    assert_eq!(mgr.list().len(), 1);
    let loaded = mgr.get("echo-plugin").unwrap();
    assert_eq!(loaded.manifest.version, "2.0.0");
    assert_eq!(mgr.lsp_overrides().len(), 1);
    assert_eq!(mgr.lsp_overrides()[0].command, "zls-custom");
    assert_eq!(mgr.custom_commands().len(), 1);

    // Execute command with JSON stdin/stdout round-trip
    let ctx = json!({"file": "src/main.rs", "line": 7});
    let out = mgr.execute_command("echo.run", &ctx).unwrap();
    assert_eq!(out.exit_code, 0);
    assert_eq!(out.json, Some(ctx.clone()));

    // Disabling hides commands & LSP overrides and blocks execution
    assert!(mgr.disable("echo-plugin"));
    assert!(mgr.custom_commands().is_empty());
    assert!(mgr.lsp_overrides().is_empty());
    assert!(mgr.execute_command("echo.run", &ctx).is_err());

    // Re-enabling restores them
    assert!(mgr.enable("echo-plugin"));
    assert_eq!(mgr.custom_commands().len(), 1);
}
