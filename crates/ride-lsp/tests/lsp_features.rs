use ride_core::Language;
use ride_lsp::{
    apply_text_edits, apply_workspace_edit, apply_workspace_edit_to_disk,
    compute_incremental_change, parse_code_actions, parse_document_symbols, parse_inlay_hints,
    parse_locations, parse_signature_help, parse_sync_kind, parse_workspace_edit,
    parse_workspace_symbols, path_to_uri, uri_to_path, IncrementalChange, InlayHintKind,
    LspEvent, LspManager, LspPosition, LspRange, SymbolKind, TextDocumentSyncKind, TextEdit,
    WorkspaceEdit,
};
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn unique_temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("{prefix}_{}_{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn test_incremental_diff_round_trip_cases() {
    let cases = [
        ("", "hello world"),
        ("hello world", ""),
        ("abc\ndef\nghi", "abc\ndXf\nghi"),
        ("a\nb", "a\nx\ny\nb"),
        ("a\nx\ny\nb", "a\nb"),
        ("merhaba dünya", "merhaba güzel dünya"),
        ("fn main() {\n    let x = 1;\n}\n", "fn main() {\n    let x = 42;\n    println!(\"{x}\");\n}\n"),
        ("line1\r\nline2\r\n", "line1\r\nline2_mod\r\n"),
    ];

    for (old, new) in cases {
        let change = compute_incremental_change(old, new)
            .expect("different strings must produce an incremental change");
        let applied = apply_text_edits(
            old,
            &[TextEdit {
                range: change.range,
                new_text: change.text.clone(),
            }],
        );
        assert_eq!(applied, new, "round-trip failed for old={old:?} -> new={new:?}");
    }

    assert!(compute_incremental_change("same\ntext", "same\ntext").is_none());
}

#[test]
fn test_workspace_edit_memory_and_disk() {
    let dir = unique_temp_dir("ride_lsp_ws_edit");
    let file_disk = dir.join("disk.rs");
    let file_mem = dir.join("mem.rs");
    std::fs::write(&file_disk, "let old_val = 1;\nlet y = old_val + 2;\n").unwrap();

    let mut open_buffers = HashMap::new();
    open_buffers.insert(
        file_mem.clone(),
        "fn old_val() {}\nfn call() { old_val(); }\n".to_string(),
    );

    let mut changes = HashMap::new();
    changes.insert(
        file_disk.clone(),
        vec![
            TextEdit {
                range: LspRange::new(LspPosition::new(0, 4), LspPosition::new(0, 11)),
                new_text: "new_val".to_string(),
            },
            TextEdit {
                range: LspRange::new(LspPosition::new(1, 8), LspPosition::new(1, 15)),
                new_text: "new_val".to_string(),
            },
        ],
    );
    changes.insert(
        file_mem.clone(),
        vec![
            TextEdit {
                range: LspRange::new(LspPosition::new(0, 3), LspPosition::new(0, 10)),
                new_text: "new_val".to_string(),
            },
            TextEdit {
                range: LspRange::new(LspPosition::new(1, 12), LspPosition::new(1, 19)),
                new_text: "new_val".to_string(),
            },
        ],
    );
    let edit = WorkspaceEdit { changes };

    let updated = apply_workspace_edit(&edit, &open_buffers).expect("apply workspace edit");
    assert_eq!(
        updated.get(&file_disk).map(String::as_str),
        Some("let new_val = 1;\nlet y = new_val + 2;\n")
    );
    assert_eq!(
        updated.get(&file_mem).map(String::as_str),
        Some("fn new_val() {}\nfn call() { new_val(); }\n")
    );

    // Apply disk-only edit directly to disk
    let mut disk_only = HashMap::new();
    disk_only.insert(
        file_disk.clone(),
        edit.changes.get(&file_disk).unwrap().clone(),
    );
    let written = apply_workspace_edit_to_disk(&WorkspaceEdit { changes: disk_only })
        .expect("write workspace edit to disk");
    assert_eq!(written, vec![file_disk.clone()]);
    assert_eq!(
        std::fs::read_to_string(&file_disk).unwrap(),
        "let new_val = 1;\nlet y = new_val + 2;\n"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_protocol_parsers_all_features() {
    // 1. Sync kind
    assert_eq!(
        parse_sync_kind(&json!({ "capabilities": { "textDocumentSync": 2 } })),
        TextDocumentSyncKind::Incremental
    );
    assert_eq!(
        parse_sync_kind(&json!({ "capabilities": { "textDocumentSync": { "openClose": true, "change": 2 } } })),
        TextDocumentSyncKind::Incremental
    );
    assert_eq!(
        parse_sync_kind(&json!({ "capabilities": { "textDocumentSync": 1 } })),
        TextDocumentSyncKind::Full
    );
    assert_eq!(
        parse_sync_kind(&json!({ "capabilities": { "textDocumentSync": 0 } })),
        TextDocumentSyncKind::None
    );
    assert_eq!(
        parse_sync_kind(&json!({ "capabilities": {} })),
        TextDocumentSyncKind::Full
    );

    // 2. URI encoding with spaces
    let spaced = PathBuf::from("/tmp/my folder/test file.rs");
    let uri = path_to_uri(&spaced);
    assert!(uri.contains("%20"));
    assert_eq!(uri_to_path(&uri), Some(spaced));

    // 3. References (Location[] and LocationLink[])
    let locs = parse_locations(&json!([
        {
            "uri": "file:///tmp/a.rs",
            "range": { "start": { "line": 2, "character": 4 }, "end": { "line": 2, "character": 9 } }
        },
        {
            "targetUri": "file:///tmp/b.rs",
            "targetSelectionRange": { "start": { "line": 5, "character": 0 }, "end": { "line": 5, "character": 5 } }
        }
    ]));
    assert_eq!(locs.len(), 2);
    assert_eq!(locs[0].path, PathBuf::from("/tmp/a.rs"));
    assert_eq!(locs[1].path, PathBuf::from("/tmp/b.rs"));

    // 4. WorkspaceEdit (`changes` + `documentChanges`)
    let ws = parse_workspace_edit(&json!({
        "changes": {
            "file:///tmp/a.rs": [
                { "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 3 } }, "newText": "bar" }
            ]
        },
        "documentChanges": [
            {
                "textDocument": { "uri": "file:///tmp/b.rs", "version": 1 },
                "edits": [
                    { "range": { "start": { "line": 1, "character": 0 }, "end": { "line": 1, "character": 3 } }, "newText": "baz" }
                ]
            }
        ]
    }))
    .expect("workspace edit");
    assert_eq!(ws.changes.len(), 2);

    // 5. CodeActions (CodeAction + legacy Command)
    let actions = parse_code_actions(&json!([
        {
            "title": "Fix typo",
            "kind": "quickfix",
            "isPreferred": true,
            "edit": {
                "changes": {
                    "file:///tmp/a.rs": [
                        { "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 4 } }, "newText": "func" }
                    ]
                }
            }
        },
        {
            "title": "Run organizer",
            "command": "source.organizeImports",
            "arguments": ["file:///tmp/a.rs"]
        }
    ]));
    assert_eq!(actions.len(), 2);
    assert!(actions[0].is_preferred);
    assert!(actions[0].edit.is_some());
    assert_eq!(
        actions[1].command.as_ref().map(|c| c.command.as_str()),
        Some("source.organizeImports")
    );

    // 6. DocumentSymbols (hierarchical + flat)
    let doc_syms = parse_document_symbols(&json!([
        {
            "name": "MyStruct",
            "detail": "struct",
            "kind": 23,
            "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 5, "character": 1 } },
            "selectionRange": { "start": { "line": 0, "character": 7 }, "end": { "line": 0, "character": 15 } },
            "children": [
                {
                    "name": "field",
                    "kind": 8,
                    "range": { "start": { "line": 1, "character": 4 }, "end": { "line": 1, "character": 15 } },
                    "selectionRange": { "start": { "line": 1, "character": 4 }, "end": { "line": 1, "character": 9 } }
                }
            ]
        }
    ]));
    assert_eq!(doc_syms.len(), 1);
    assert_eq!(doc_syms[0].kind, SymbolKind::Struct);
    assert_eq!(doc_syms[0].children.len(), 1);
    assert_eq!(doc_syms[0].children[0].kind, SymbolKind::Field);

    // 7. WorkspaceSymbols
    let ws_syms = parse_workspace_symbols(&json!([
        {
            "name": "compute",
            "kind": 12,
            "containerName": "math",
            "location": {
                "uri": "file:///tmp/math.rs",
                "range": { "start": { "line": 10, "character": 0 }, "end": { "line": 10, "character": 7 } }
            }
        }
    ]));
    assert_eq!(ws_syms.len(), 1);
    assert_eq!(ws_syms[0].name, "compute");
    assert_eq!(ws_syms[0].container_name.as_deref(), Some("math"));

    // 8. SignatureHelp (string label + offset label)
    let sig = parse_signature_help(&json!({
        "signatures": [
            {
                "label": "fn add(a: i32, b: i32) -> i32",
                "documentation": { "kind": "markdown", "value": "Adds two numbers" },
                "parameters": [
                    { "label": [7, 13], "documentation": "first" },
                    { "label": "b: i32" }
                ]
            }
        ],
        "activeSignature": 0,
        "activeParameter": 1
    }))
    .expect("signature help");
    assert_eq!(sig.active_signature, 0);
    assert_eq!(sig.active_parameter, 1);
    assert_eq!(sig.signatures[0].parameters[0].label, "a: i32");
    assert_eq!(sig.signatures[0].parameters[1].label, "b: i32");

    // 9. InlayHints (string + label parts)
    let hints = parse_inlay_hints(&json!([
        {
            "position": { "line": 2, "character": 10 },
            "label": ": usize",
            "kind": 1,
            "paddingLeft": false,
            "paddingRight": true
        },
        {
            "position": { "line": 4, "character": 8 },
            "label": [{ "value": "count" }, { "value": ": " }],
            "kind": 2
        }
    ]));
    assert_eq!(hints.len(), 2);
    assert_eq!(hints[0].label, ": usize");
    assert_eq!(hints[0].kind, Some(InlayHintKind::Type));
    assert!(hints[0].padding_right);
    assert_eq!(hints[1].label, "count: ");
    assert_eq!(hints[1].kind, Some(InlayHintKind::Parameter));
}

#[test]
fn test_local_fallbacks_for_symbols_refs_rename_code_actions_and_rust_chars() {
    let events: Arc<Mutex<Vec<LspEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let ev_clone = Arc::clone(&events);
    let mut mgr = LspManager::new(PathBuf::from("."), move |ev| {
        ev_clone.lock().unwrap().push(ev);
    });

    // Rust char literals must NOT trigger false unclosed brace diagnostics
    let rs_char = PathBuf::from("/tmp/ride_test_char_lit.rs");
    let src = "pub struct Widget {\n    ch: char,\n}\npub fn build_widget() -> Widget {\n    let open = '{';\n    let quote = '\"';\n    let widget = Widget { ch: open };\n    widget\n}\n";
    mgr.notify_open(&rs_char, Language::Rust, src);
    assert!(
        mgr.diagnostics_for(&rs_char).is_empty(),
        "Rust char literals should not trigger brace mismatch: {:?}",
        mgr.diagnostics_for(&rs_char)
    );

    // Local document symbols
    mgr.request_document_symbols(&rs_char, Language::Rust);
    // Local references for `Widget` at line 0 col 12
    mgr.request_references(&rs_char, Language::Rust, 0, 12, true);
    // Local rename `Widget` -> `Gadget`
    mgr.request_rename(&rs_char, Language::Rust, 0, 12, "Gadget");
    // Local workspace symbols matching "build"
    mgr.request_workspace_symbols(Language::Rust, "build");

    // Local code action from typo diagnostic in Rust (`prntln` -> `println!`)
    let rs_typo = PathBuf::from("/tmp/ride_test_typo.rs");
    let rs_typo_src = "fn main() {\n    drop(prntln(\"hi\"));\n}\n";
    mgr.notify_change(&rs_typo, Language::Rust, rs_typo_src);
    mgr.request_code_actions(
        &rs_typo,
        Language::Rust,
        LspRange::new(LspPosition::new(1, 0), LspPosition::new(1, 25)),
    );

    let collected = events.lock().unwrap();

    let doc_syms = collected
        .iter()
        .find_map(|e| match e {
            LspEvent::DocumentSymbolsReady { symbols, .. } => Some(symbols.clone()),
            _ => None,
        })
        .expect("DocumentSymbolsReady");
    assert!(doc_syms.iter().any(|s| s.name == "Widget" && s.kind == SymbolKind::Struct));
    assert!(doc_syms.iter().any(|s| s.name == "build_widget" && s.kind == SymbolKind::Function));

    let refs = collected
        .iter()
        .find_map(|e| match e {
            LspEvent::ReferencesReady(r) => Some(r.clone()),
            _ => None,
        })
        .expect("ReferencesReady");
    assert_eq!(refs.len(), 3, "expected 3 occurrences of Widget, got {refs:?}");

    let rename_edit = collected
        .iter()
        .find_map(|e| match e {
            LspEvent::RenameReady(w) => Some(w.clone()),
            _ => None,
        })
        .expect("RenameReady");
    let mut open = HashMap::new();
    open.insert(rs_char.clone(), src.to_string());
    let renamed = apply_workspace_edit(&rename_edit, &open).unwrap();
    let new_src = renamed.get(&rs_char).unwrap();
    assert!(!new_src.contains("Widget"));
    assert_eq!(new_src.matches("Gadget").count(), 3);

    let ws_syms = collected
        .iter()
        .find_map(|e| match e {
            LspEvent::WorkspaceSymbolsReady(s) => Some(s.clone()),
            _ => None,
        })
        .expect("WorkspaceSymbolsReady");
    assert!(ws_syms.iter().any(|s| s.name == "build_widget"));

    let code_actions = collected
        .iter()
        .find_map(|e| match e {
            LspEvent::CodeActionsReady(a) => Some(a.clone()),
            _ => None,
        })
        .expect("CodeActionsReady");
    assert!(
        code_actions.iter().any(|a| a.title.contains("println!") && a.edit.is_some()),
        "expected quickfix code action suggesting println!, got {code_actions:?}"
    );
    let fix_edit = code_actions[0].edit.as_ref().unwrap();
    let mut rs_bufs = HashMap::new();
    rs_bufs.insert(rs_typo.clone(), rs_typo_src.to_string());
    let fixed = apply_workspace_edit(fix_edit, &rs_bufs).unwrap();
    assert_eq!(
        fixed.get(&rs_typo).map(String::as_str),
        Some("fn main() {\n    drop(println!(\"hi\"));\n}\n")
    );
}

const MOCK_LSP_PYTHON: &str = r#"
import json, sys

sync_kind = int(sys.argv[1]) if len(sys.argv) > 1 else 2
docs = {}
last_change_had_range = None

def read_msg():
    content_len = 0
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        s = line.decode("utf-8").strip()
        if s == "":
            break
        if s.lower().startswith("content-length:"):
            content_len = int(s.split(":", 1)[1].strip())
    if content_len <= 0:
        return None
    body = sys.stdin.buffer.read(content_len)
    return json.loads(body.decode("utf-8"))

def send_msg(obj):
    body = json.dumps(obj).encode("utf-8")
    header = f"Content-Length: {len(body)}\r\n\r\n".encode("utf-8")
    sys.stdout.buffer.write(header + body)
    sys.stdout.buffer.flush()

def pos_to_offset(text, line, char):
    lines = text.splitlines(keepends=True)
    off = 0
    for i in range(min(line, len(lines))):
        off += len(lines[i])
    if line < len(lines):
        off += min(char, len(lines[line]))
    return off

while True:
    msg = read_msg()
    if msg is None:
        break
    method = msg.get("method")
    req_id = msg.get("id")
    params = msg.get("params") or {}

    if method == "initialize":
        send_msg({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "capabilities": {
                    "textDocumentSync": {"openClose": True, "change": sync_kind},
                    "hoverProvider": True,
                    "referencesProvider": True,
                    "renameProvider": True,
                    "codeActionProvider": True,
                    "documentSymbolProvider": True,
                    "workspaceSymbolProvider": True,
                    "signatureHelpProvider": {},
                    "inlayHintProvider": True,
                }
            }
        })
    elif method == "textDocument/didOpen":
        td = params["textDocument"]
        docs[td["uri"]] = td["text"]
    elif method == "textDocument/didChange":
        uri = params["textDocument"]["uri"]
        for ch in params["contentChanges"]:
            if "range" in ch:
                last_change_had_range = True
                cur = docs.get(uri, "")
                r = ch["range"]
                s = pos_to_offset(cur, r["start"]["line"], r["start"]["character"])
                e = pos_to_offset(cur, r["end"]["line"], r["end"]["character"])
                docs[uri] = cur[:s] + ch["text"] + cur[e:]
            else:
                last_change_had_range = False
                docs[uri] = ch["text"]
    elif method == "textDocument/hover":
        uri = params["textDocument"]["uri"]
        payload = json.dumps({"had_range": last_change_had_range, "text": docs.get(uri, "")})
        send_msg({"jsonrpc": "2.0", "id": req_id, "result": {"contents": payload}})
    elif method == "textDocument/references":
        uri = params["textDocument"]["uri"]
        send_msg({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": [
                {"uri": uri, "range": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 7}}},
                {"uri": uri, "range": {"start": {"line": 2, "character": 4}, "end": {"line": 2, "character": 8}}}
            ]
        })
    elif method == "textDocument/rename":
        uri = params["textDocument"]["uri"]
        new_name = params["newName"]
        send_msg({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "changes": {
                    uri: [
                        {"range": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 7}}, "newText": new_name}
                    ]
                }
            }
        })
    elif method == "textDocument/codeAction":
        uri = params["textDocument"]["uri"]
        send_msg({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": [
                {
                    "title": "Inline variable",
                    "kind": "refactor.inline",
                    "isPreferred": True,
                    "edit": {
                        "changes": {
                            uri: [{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}, "newText": "// ok\n"}]
                        }
                    }
                }
            ]
        })
    elif method == "textDocument/documentSymbol":
        send_msg({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": [
                {
                    "name": "main",
                    "kind": 12,
                    "range": {"start": {"line": 0, "character": 0}, "end": {"line": 2, "character": 1}},
                    "selectionRange": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 7}},
                    "children": []
                }
            ]
        })
    elif method == "workspace/symbol":
        q = params.get("query", "")
        send_msg({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": [
                {
                    "name": f"sym_{q}",
                    "kind": 12,
                    "containerName": "root",
                    "location": {
                        "uri": "file:///tmp/mock.rs",
                        "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 4}}
                    }
                }
            ]
        })
    elif method == "textDocument/signatureHelp":
        send_msg({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "signatures": [
                    {
                        "label": "fn greet(name: &str, times: usize)",
                        "parameters": [
                            {"label": "name: &str"},
                            {"label": "times: usize"}
                        ]
                    }
                ],
                "activeSignature": 0,
                "activeParameter": 1
            }
        })
    elif method == "textDocument/inlayHint":
        send_msg({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": [
                {
                    "position": {"line": 1, "character": 9},
                    "label": ": i32",
                    "kind": 1,
                    "paddingLeft": False,
                    "paddingRight": False
                }
            ]
        })
"#;

#[test]
fn test_mock_lsp_incremental_sync_and_all_requests() {
    let dir = unique_temp_dir("ride_lsp_mock_inc");
    let script_path = dir.join("mock_lsp.py");
    std::fs::write(&script_path, MOCK_LSP_PYTHON).unwrap();
    let doc_path = dir.join("demo.rs");
    std::fs::write(&doc_path, "fn main() {\n    let x = 1;\n}\n").unwrap();

    let (tx, rx) = mpsc::channel::<LspEvent>();
    let mut mgr = LspManager::new(dir.clone(), move |ev| {
        let _ = tx.send(ev);
    });
    mgr.register_server(
        Language::Rust,
        "python3",
        vec![script_path.to_string_lossy().to_string(), "2".to_string()],
    );

    // 1. Open and perform incremental change via notify_change
    mgr.notify_open(&doc_path, Language::Rust, "fn main() {\n    let x = 1;\n}\n");
    assert_eq!(
        mgr.sync_kind(Language::Rust),
        Some(TextDocumentSyncKind::Incremental)
    );

    let updated_text = "fn main() {\n    let x = 42;\n}\n";
    mgr.notify_change(&doc_path, Language::Rust, updated_text);
    mgr.request_hover(&doc_path, Language::Rust, 1, 8);

    let hover = match rx.recv_timeout(Duration::from_secs(3)).expect("hover response") {
        LspEvent::HoverReady(h) => h,
        other => panic!("expected HoverReady, got {other:?}"),
    };
    let state: serde_json::Value = serde_json::from_str(&hover).expect("hover json");
    assert_eq!(state["had_range"], json!(true), "must send incremental range edit");
    assert_eq!(state["text"], json!(updated_text));

    // 2. Explicit incremental change helper
    mgr.notify_change_incremental(
        &doc_path,
        Language::Rust,
        IncrementalChange {
            range: LspRange::new(LspPosition::new(1, 12), LspPosition::new(1, 14)),
            text: "99".to_string(),
        },
        None,
    );
    mgr.request_hover(&doc_path, Language::Rust, 1, 8);
    let hover2 = match rx.recv_timeout(Duration::from_secs(3)).expect("hover2 response") {
        LspEvent::HoverReady(h) => h,
        other => panic!("expected HoverReady, got {other:?}"),
    };
    let state2: serde_json::Value = serde_json::from_str(&hover2).expect("hover2 json");
    assert_eq!(state2["had_range"], json!(true));
    assert_eq!(state2["text"], json!("fn main() {\n    let x = 99;\n}\n"));

    // 3. References
    mgr.request_references(&doc_path, Language::Rust, 0, 3, true);
    match rx.recv_timeout(Duration::from_secs(3)).expect("references") {
        LspEvent::ReferencesReady(locs) => assert_eq!(locs.len(), 2),
        other => panic!("expected ReferencesReady, got {other:?}"),
    }

    // 4. Rename
    mgr.request_rename(&doc_path, Language::Rust, 0, 3, "entry");
    match rx.recv_timeout(Duration::from_secs(3)).expect("rename") {
        LspEvent::RenameReady(edit) => {
            assert_eq!(edit.changes.len(), 1);
            let mut bufs = HashMap::new();
            bufs.insert(doc_path.clone(), "fn main() {}\n".to_string());
            let applied = apply_workspace_edit(&edit, &bufs).unwrap();
            assert_eq!(
                applied.get(&doc_path).map(String::as_str),
                Some("fn entry() {}\n")
            );
        }
        other => panic!("expected RenameReady, got {other:?}"),
    }

    // 5. CodeAction
    mgr.request_code_actions(
        &doc_path,
        Language::Rust,
        LspRange::new(LspPosition::new(0, 0), LspPosition::new(0, 5)),
    );
    match rx.recv_timeout(Duration::from_secs(3)).expect("codeAction") {
        LspEvent::CodeActionsReady(actions) => {
            assert_eq!(actions.len(), 1);
            assert_eq!(actions[0].title, "Inline variable");
            assert!(actions[0].is_preferred);
            assert!(actions[0].edit.is_some());
        }
        other => panic!("expected CodeActionsReady, got {other:?}"),
    }

    // 6. DocumentSymbol
    mgr.request_document_symbols(&doc_path, Language::Rust);
    match rx.recv_timeout(Duration::from_secs(3)).expect("documentSymbol") {
        LspEvent::DocumentSymbolsReady { symbols, .. } => {
            assert_eq!(symbols.len(), 1);
            assert_eq!(symbols[0].name, "main");
            assert_eq!(symbols[0].kind, SymbolKind::Function);
        }
        other => panic!("expected DocumentSymbolsReady, got {other:?}"),
    }

    // 7. WorkspaceSymbol
    mgr.request_workspace_symbols(Language::Rust, "foo");
    match rx.recv_timeout(Duration::from_secs(3)).expect("workspaceSymbol") {
        LspEvent::WorkspaceSymbolsReady(syms) => {
            assert_eq!(syms.len(), 1);
            assert_eq!(syms[0].name, "sym_foo");
        }
        other => panic!("expected WorkspaceSymbolsReady, got {other:?}"),
    }

    // 8. SignatureHelp
    mgr.request_signature_help(&doc_path, Language::Rust, 1, 10);
    match rx.recv_timeout(Duration::from_secs(3)).expect("signatureHelp") {
        LspEvent::SignatureHelpReady(help) => {
            assert_eq!(help.active_signature, 0);
            assert_eq!(help.active_parameter, 1);
            assert_eq!(help.signatures[0].parameters.len(), 2);
        }
        other => panic!("expected SignatureHelpReady, got {other:?}"),
    }

    // 9. InlayHint
    mgr.request_inlay_hints(
        &doc_path,
        Language::Rust,
        LspRange::new(LspPosition::new(0, 0), LspPosition::new(3, 0)),
    );
    match rx.recv_timeout(Duration::from_secs(3)).expect("inlayHint") {
        LspEvent::InlayHintsReady { hints, .. } => {
            assert_eq!(hints.len(), 1);
            assert_eq!(hints[0].label, ": i32");
            assert_eq!(hints[0].kind, Some(InlayHintKind::Type));
        }
        other => panic!("expected InlayHintsReady, got {other:?}"),
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_mock_lsp_full_sync_fallback() {
    let dir = unique_temp_dir("ride_lsp_mock_full");
    let script_path = dir.join("mock_lsp_full.py");
    std::fs::write(&script_path, MOCK_LSP_PYTHON).unwrap();
    let doc_path = dir.join("demo.rs");
    std::fs::write(&doc_path, "fn a() {}\n").unwrap();

    let (tx, rx) = mpsc::channel::<LspEvent>();
    let mut mgr = LspManager::new(dir.clone(), move |ev| {
        let _ = tx.send(ev);
    });
    mgr.register_server(
        Language::Rust,
        "python3",
        vec![script_path.to_string_lossy().to_string(), "1".to_string()],
    );

    mgr.notify_open(&doc_path, Language::Rust, "fn a() {}\n");
    assert_eq!(
        mgr.sync_kind(Language::Rust),
        Some(TextDocumentSyncKind::Full)
    );

    mgr.notify_change(&doc_path, Language::Rust, "fn b() {}\n");
    mgr.request_hover(&doc_path, Language::Rust, 0, 3);

    let hover = match rx.recv_timeout(Duration::from_secs(3)).expect("hover") {
        LspEvent::HoverReady(h) => h,
        other => panic!("expected HoverReady, got {other:?}"),
    };
    let state: serde_json::Value = serde_json::from_str(&hover).expect("hover json");
    assert_eq!(state["had_range"], json!(false), "Full sync must send full text without range");
    assert_eq!(state["text"], json!("fn b() {}\n"));

    let _ = std::fs::remove_dir_all(&dir);
}
