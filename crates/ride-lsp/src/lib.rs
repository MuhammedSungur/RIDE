pub mod diff;
pub mod fallback;
pub mod protocol;
pub mod types;

pub use diff::{
    apply_text_edits, apply_workspace_edit, apply_workspace_edit_to_disk,
    compute_incremental_change,
};
pub use fallback::{
    local_code_actions, local_document_symbols, local_references, local_rename,
    local_workspace_symbols,
};
pub use protocol::{
    parse_code_actions, parse_completions, parse_definition, parse_document_symbols, parse_hover,
    parse_inlay_hints, parse_locations, parse_signature_help, parse_sync_kind, parse_text_edits,
    parse_workspace_edit, parse_workspace_symbols, path_to_uri, read_lsp_message, uri_to_path,
    write_lsp_message,
};
pub use types::{
    CodeAction, CodeActionCommand, CompletionItem, Diagnostic, DiagnosticSeverity, DocumentSymbol,
    IncrementalChange, InlayHint, InlayHintKind, Location, LspEvent, LspPosition, LspRange,
    ParameterInfo, SignatureHelp, SignatureInfo, SymbolKind, TextDocumentSyncKind, TextEdit,
    WorkspaceEdit, WorkspaceSymbol,
};

use protocol::range_to_json;
use ride_core::Language;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

enum PendingRequest {
    Initialize,
    Completion,
    Definition,
    Hover,
    Formatting { path: PathBuf, original_text: String },
    References,
    Rename,
    CodeAction,
    DocumentSymbol { path: PathBuf },
    WorkspaceSymbol,
    SignatureHelp,
    InlayHint { path: PathBuf },
}

struct LspServer {
    _child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    next_id: Arc<AtomicI64>,
    pending: Arc<Mutex<HashMap<i64, PendingRequest>>>,
    opened_docs: HashMap<PathBuf, i32>,
    doc_texts: HashMap<PathBuf, String>,
    sync_kind: Arc<Mutex<TextDocumentSyncKind>>,
    alive: Arc<AtomicBool>,
    name: String,
}

impl Drop for LspServer {
    fn drop(&mut self) {
        let _ = self._child.kill();
        let _ = self._child.wait();
    }
}

impl LspServer {
    fn spawn<F>(
        cmd: &str,
        args: &[&str],
        root: &Path,
        lang: Language,
        diagnostics: Arc<Mutex<HashMap<PathBuf, Vec<Diagnostic>>>>,
        on_event: Arc<F>,
    ) -> Result<Self, String>
    where
        F: Fn(LspEvent) + Send + Sync + 'static,
    {
        let mut child = Command::new(cmd)
            .args(args)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to spawn {cmd}: {e}"))?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "Failed to capture LSP stdin".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Failed to capture LSP stdout".to_string())?;

        let stdin = Arc::new(Mutex::new(stdin));
        let next_id = Arc::new(AtomicI64::new(1));
        let pending: Arc<Mutex<HashMap<i64, PendingRequest>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let sync_kind = Arc::new(Mutex::new(TextDocumentSyncKind::Full));
        let init_received = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(true));

        let pending_bg = Arc::clone(&pending);
        let sync_kind_bg = Arc::clone(&sync_kind);
        let init_received_bg = Arc::clone(&init_received);
        let stdin_bg = Arc::clone(&stdin);
        let alive_bg = Arc::clone(&alive);
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Some(msg) = read_lsp_message(&mut reader) {
                if msg.get("method").and_then(|m| m.as_str())
                    == Some("textDocument/publishDiagnostics")
                {
                    if let Some(params) = msg.get("params") {
                        if let Some(uri) = params.get("uri").and_then(|u| u.as_str()) {
                            if let Some(path) = uri_to_path(uri) {
                                let file_text = std::fs::read_to_string(&path).unwrap_or_default();
                                let mut parsed = Vec::new();
                                if let Some(arr) =
                                    params.get("diagnostics").and_then(|d| d.as_array())
                                {
                                    for d in arr {
                                        let range = &d["range"];
                                        let line = range["start"]["line"].as_u64().unwrap_or(0)
                                            as usize;
                                        let start_col = range["start"]["character"]
                                            .as_u64()
                                            .unwrap_or(0)
                                            as usize;
                                        let end_col = range["end"]["character"]
                                            .as_u64()
                                            .unwrap_or((start_col + 1) as u64)
                                            as usize;
                                        let severity = match d["severity"].as_u64().unwrap_or(1) {
                                            1 => DiagnosticSeverity::Error,
                                            2 => DiagnosticSeverity::Warning,
                                            _ => DiagnosticSeverity::Info,
                                        };
                                        let raw_msg = d["message"]
                                            .as_str()
                                            .unwrap_or("Diagnostic")
                                            .lines()
                                            .next()
                                            .unwrap_or("Diagnostic")
                                            .to_string();

                                        let token =
                                            extract_slice_at(&file_text, line, start_col, end_col);
                                        let suggestion = suggest_typo_fix(lang, &token, &file_text);
                                        let message = if let Some(ref sug) = suggestion {
                                            format!("{raw_msg}  → Did you mean '{sug}'? (Ctrl+.)")
                                        } else {
                                            raw_msg
                                        };

                                        parsed.push(Diagnostic {
                                            line,
                                            start_col,
                                            end_col: end_col.max(start_col + 1),
                                            severity,
                                            message,
                                            suggestion,
                                        });
                                    }
                                }
                                if let Ok(mut guard) = diagnostics.lock() {
                                    let canon = path.canonicalize().unwrap_or(path);
                                    guard.insert(canon, parsed);
                                }
                                on_event(LspEvent::DiagnosticsUpdated);
                            }
                        }
                    }
                    continue;
                }

                if let Some(id) = msg.get("id").and_then(|v| v.as_i64()) {
                    let req = pending_bg.lock().ok().and_then(|mut g| g.remove(&id));
                    if let Some(req) = req {
                        let result = &msg["result"];
                        match req {
                            PendingRequest::Initialize => {
                                let kind = parse_sync_kind(result);
                                if let Ok(mut sk) = sync_kind_bg.lock() {
                                    *sk = kind;
                                }
                                if let Ok(mut guard) = stdin_bg.lock() {
                                    let _ = write_lsp_message(
                                        &mut *guard,
                                        &json!({
                                            "jsonrpc": "2.0",
                                            "method": "initialized",
                                            "params": {}
                                        }),
                                    );
                                }
                                init_received_bg.store(true, Ordering::SeqCst);
                            }
                            PendingRequest::Completion => {
                                let items = parse_completions(result);
                                on_event(LspEvent::CompletionsReady(items));
                            }
                            PendingRequest::Definition => {
                                if let Some((path, line, col)) = parse_definition(result) {
                                    on_event(LspEvent::DefinitionReady { path, line, col });
                                }
                            }
                            PendingRequest::Hover => {
                                if let Some(text) = parse_hover(result) {
                                    on_event(LspEvent::HoverReady(text));
                                }
                            }
                            PendingRequest::Formatting {
                                path,
                                original_text,
                            } => {
                                let edits = parse_text_edits(result);
                                if !edits.is_empty() {
                                    let new_text = apply_text_edits(&original_text, &edits);
                                    on_event(LspEvent::FormattingReady { path, new_text });
                                }
                            }
                            PendingRequest::References => {
                                let locs = parse_locations(result);
                                on_event(LspEvent::ReferencesReady(locs));
                            }
                            PendingRequest::Rename => {
                                if let Some(edit) = parse_workspace_edit(result) {
                                    on_event(LspEvent::RenameReady(edit));
                                }
                            }
                            PendingRequest::CodeAction => {
                                let actions = parse_code_actions(result);
                                on_event(LspEvent::CodeActionsReady(actions));
                            }
                            PendingRequest::DocumentSymbol { path } => {
                                let symbols = parse_document_symbols(result);
                                on_event(LspEvent::DocumentSymbolsReady { path, symbols });
                            }
                            PendingRequest::WorkspaceSymbol => {
                                let symbols = parse_workspace_symbols(result);
                                on_event(LspEvent::WorkspaceSymbolsReady(symbols));
                            }
                            PendingRequest::SignatureHelp => {
                                if let Some(help) = parse_signature_help(result) {
                                    on_event(LspEvent::SignatureHelpReady(help));
                                }
                            }
                            PendingRequest::InlayHint { path } => {
                                let hints = parse_inlay_hints(result);
                                on_event(LspEvent::InlayHintsReady { path, hints });
                            }
                        }
                    }
                }
            }
            alive_bg.store(false, Ordering::SeqCst);
        });

        let mut server = Self {
            _child: child,
            stdin,
            next_id,
            pending,
            opened_docs: HashMap::new(),
            doc_texts: HashMap::new(),
            sync_kind,
            alive,
            name: cmd.to_string(),
        };

        let root_uri = path_to_uri(root);
        let init_id = server.next_id.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut g) = server.pending.lock() {
            g.insert(init_id, PendingRequest::Initialize);
        }
        let init_req = json!({
            "jsonrpc": "2.0",
            "id": init_id,
            "method": "initialize",
            "params": {
                "processId": std::process::id(),
                "rootUri": root_uri,
                "capabilities": {
                    "textDocument": {
                        "synchronization": {
                            "didSave": true
                        },
                        "completion": { "completionItem": { "snippetSupport": false } },
                        "hover": { "contentFormat": ["plaintext", "markdown"] },
                        "formatting": {},
                        "publishDiagnostics": {},
                        "references": {},
                        "rename": { "prepareSupport": false },
                        "codeAction": {
                            "codeActionLiteralSupport": {
                                "codeActionKind": {
                                    "valueSet": ["quickfix", "refactor", "source"]
                                }
                            }
                        },
                        "documentSymbol": {
                            "hierarchicalDocumentSymbolSupport": true
                        },
                        "signatureHelp": {
                            "signatureInformation": {
                                "documentationFormat": ["plaintext", "markdown"],
                                "parameterInformation": { "labelOffsetSupport": true }
                            }
                        },
                        "inlayHint": {}
                    },
                    "workspace": {
                        "symbol": {}
                    }
                }
            }
        });
        server.send_json(&init_req);

        // Wait for either the `initialize` response or early process exit (e.g., broken rustup
        // proxy stub). Returns immediately once initialized or exited; caps wait at ~500ms.
        for _ in 0..50 {
            if let Ok(Some(status)) = server._child.try_wait() {
                return Err(format!("{cmd} exited immediately with {status}"));
            }
            if !server.alive.load(Ordering::SeqCst) {
                return Err(format!("{cmd} closed stdout immediately"));
            }
            if init_received.load(Ordering::SeqCst) {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }

        if let Ok(Some(status)) = server._child.try_wait() {
            return Err(format!("{cmd} exited during initialization with {status}"));
        }
        if !server.alive.load(Ordering::SeqCst) {
            return Err(format!("{cmd} closed stdout during initialization"));
        }

        Ok(server)
    }

    fn is_alive(&mut self) -> bool {
        if !self.alive.load(Ordering::SeqCst) {
            return false;
        }
        matches!(self._child.try_wait(), Ok(None))
    }

    fn sync_kind(&self) -> TextDocumentSyncKind {
        self.sync_kind
            .lock()
            .map(|g| *g)
            .unwrap_or(TextDocumentSyncKind::Full)
    }

    fn send_json(&self, val: &Value) {
        if let Ok(mut guard) = self.stdin.lock() {
            let _ = write_lsp_message(&mut *guard, val);
        }
    }

    /// Opens `path` if not already open. Returns `true` if `didOpen` was newly sent.
    fn did_open(&mut self, path: &Path, lang: Language, text: &str) -> bool {
        if self.opened_docs.contains_key(path) {
            return false;
        }
        self.opened_docs.insert(path.to_path_buf(), 1);
        self.doc_texts.insert(path.to_path_buf(), text.to_string());
        let msg = json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": {
                "textDocument": {
                    "uri": path_to_uri(path),
                    "languageId": lang.lsp_language_id(Some(path)),
                    "version": 1,
                    "text": text,
                }
            }
        });
        self.send_json(&msg);
        true
    }

    fn did_change(&mut self, path: &Path, text: &str) {
        let sync = self.sync_kind();
        if sync == TextDocumentSyncKind::None {
            self.doc_texts.insert(path.to_path_buf(), text.to_string());
            return;
        }

        let content_change = if sync == TextDocumentSyncKind::Incremental {
            if let Some(prev) = self.doc_texts.get(path) {
                match compute_incremental_change(prev, text) {
                    Some(change) => json!({
                        "range": range_to_json(change.range),
                        "text": change.text,
                    }),
                    None => return,
                }
            } else {
                json!({ "text": text })
            }
        } else {
            json!({ "text": text })
        };

        let ver = self.opened_docs.entry(path.to_path_buf()).or_insert(1);
        *ver += 1;
        let version = *ver;
        self.doc_texts.insert(path.to_path_buf(), text.to_string());

        let msg = json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": {
                "textDocument": {
                    "uri": path_to_uri(path),
                    "version": version,
                },
                "contentChanges": [content_change]
            }
        });
        self.send_json(&msg);
    }

    fn did_change_incremental(
        &mut self,
        path: &Path,
        change: &IncrementalChange,
        new_full_text: Option<&str>,
    ) {
        let sync = self.sync_kind();
        if sync == TextDocumentSyncKind::None {
            if let Some(full) = new_full_text {
                self.doc_texts.insert(path.to_path_buf(), full.to_string());
            }
            return;
        }

        let updated_full = if let Some(full) = new_full_text {
            Some(full.to_string())
        } else {
            self.doc_texts.get(path).map(|prev| {
                apply_text_edits(
                    prev,
                    &[TextEdit {
                        range: change.range,
                        new_text: change.text.clone(),
                    }],
                )
            })
        };

        let content_change = if sync == TextDocumentSyncKind::Incremental {
            json!({
                "range": range_to_json(change.range),
                "text": change.text,
            })
        } else if let Some(ref full) = updated_full {
            json!({ "text": full })
        } else {
            json!({
                "range": range_to_json(change.range),
                "text": change.text,
            })
        };

        let ver = self.opened_docs.entry(path.to_path_buf()).or_insert(1);
        *ver += 1;
        let version = *ver;
        if let Some(full) = updated_full {
            self.doc_texts.insert(path.to_path_buf(), full);
        }

        let msg = json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": {
                "textDocument": {
                    "uri": path_to_uri(path),
                    "version": version,
                },
                "contentChanges": [content_change]
            }
        });
        self.send_json(&msg);
    }

    fn request_completion(&self, path: &Path, line: usize, col: usize) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut g) = self.pending.lock() {
            g.insert(id, PendingRequest::Completion);
        }
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/completion",
            "params": {
                "textDocument": { "uri": path_to_uri(path) },
                "position": { "line": line, "character": col }
            }
        });
        self.send_json(&msg);
    }

    fn did_save(&self, path: &Path, text: &str) {
        let msg = json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didSave",
            "params": {
                "textDocument": { "uri": path_to_uri(path) },
                "text": text,
            }
        });
        self.send_json(&msg);
    }

    fn did_close(&mut self, path: &Path) {
        self.opened_docs.remove(path);
        self.doc_texts.remove(path);
        let msg = json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didClose",
            "params": {
                "textDocument": { "uri": path_to_uri(path) }
            }
        });
        self.send_json(&msg);
    }

    fn request_definition(&self, path: &Path, line: usize, col: usize) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut g) = self.pending.lock() {
            g.insert(id, PendingRequest::Definition);
        }
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/definition",
            "params": {
                "textDocument": { "uri": path_to_uri(path) },
                "position": { "line": line, "character": col }
            }
        });
        self.send_json(&msg);
    }

    fn request_hover(&self, path: &Path, line: usize, col: usize) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut g) = self.pending.lock() {
            g.insert(id, PendingRequest::Hover);
        }
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/hover",
            "params": {
                "textDocument": { "uri": path_to_uri(path) },
                "position": { "line": line, "character": col }
            }
        });
        self.send_json(&msg);
    }

    fn request_formatting(
        &self,
        path: &Path,
        original_text: &str,
        tab_size: usize,
        insert_spaces: bool,
    ) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut g) = self.pending.lock() {
            g.insert(
                id,
                PendingRequest::Formatting {
                    path: path.to_path_buf(),
                    original_text: original_text.to_string(),
                },
            );
        }
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/formatting",
            "params": {
                "textDocument": { "uri": path_to_uri(path) },
                "options": {
                    "tabSize": tab_size,
                    "insertSpaces": insert_spaces
                }
            }
        });
        self.send_json(&msg);
    }

    fn request_references(
        &self,
        path: &Path,
        line: usize,
        col: usize,
        include_declaration: bool,
    ) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut g) = self.pending.lock() {
            g.insert(id, PendingRequest::References);
        }
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/references",
            "params": {
                "textDocument": { "uri": path_to_uri(path) },
                "position": { "line": line, "character": col },
                "context": { "includeDeclaration": include_declaration }
            }
        });
        self.send_json(&msg);
    }

    fn request_rename(&self, path: &Path, line: usize, col: usize, new_name: &str) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut g) = self.pending.lock() {
            g.insert(id, PendingRequest::Rename);
        }
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/rename",
            "params": {
                "textDocument": { "uri": path_to_uri(path) },
                "position": { "line": line, "character": col },
                "newName": new_name
            }
        });
        self.send_json(&msg);
    }

    fn request_code_actions(&self, path: &Path, range: LspRange, diagnostics: &[Diagnostic]) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut g) = self.pending.lock() {
            g.insert(id, PendingRequest::CodeAction);
        }
        let diag_values: Vec<Value> = diagnostics
            .iter()
            .map(|d| {
                json!({
                    "range": {
                        "start": { "line": d.line, "character": d.start_col },
                        "end": { "line": d.line, "character": d.end_col }
                    },
                    "severity": match d.severity {
                        DiagnosticSeverity::Error => 1,
                        DiagnosticSeverity::Warning => 2,
                        DiagnosticSeverity::Info => 3,
                    },
                    "message": d.message,
                })
            })
            .collect();
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/codeAction",
            "params": {
                "textDocument": { "uri": path_to_uri(path) },
                "range": range_to_json(range),
                "context": {
                    "diagnostics": diag_values
                }
            }
        });
        self.send_json(&msg);
    }

    fn request_document_symbols(&self, path: &Path) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut g) = self.pending.lock() {
            g.insert(
                id,
                PendingRequest::DocumentSymbol {
                    path: path.to_path_buf(),
                },
            );
        }
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/documentSymbol",
            "params": {
                "textDocument": { "uri": path_to_uri(path) }
            }
        });
        self.send_json(&msg);
    }

    fn request_workspace_symbols(&self, query: &str) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut g) = self.pending.lock() {
            g.insert(id, PendingRequest::WorkspaceSymbol);
        }
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "workspace/symbol",
            "params": {
                "query": query
            }
        });
        self.send_json(&msg);
    }

    fn request_signature_help(&self, path: &Path, line: usize, col: usize) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut g) = self.pending.lock() {
            g.insert(id, PendingRequest::SignatureHelp);
        }
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/signatureHelp",
            "params": {
                "textDocument": { "uri": path_to_uri(path) },
                "position": { "line": line, "character": col }
            }
        });
        self.send_json(&msg);
    }

    fn request_inlay_hints(&self, path: &Path, range: LspRange) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut g) = self.pending.lock() {
            g.insert(
                id,
                PendingRequest::InlayHint {
                    path: path.to_path_buf(),
                },
            );
        }
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/inlayHint",
            "params": {
                "textDocument": { "uri": path_to_uri(path) },
                "range": range_to_json(range)
            }
        });
        self.send_json(&msg);
    }
}

pub struct LspManager {
    root: PathBuf,
    servers: HashMap<Language, Option<LspServer>>,
    custom_servers: HashMap<Language, (String, Vec<String>)>,
    open_docs: HashMap<PathBuf, (Language, String)>,
    diagnostics: Arc<Mutex<HashMap<PathBuf, Vec<Diagnostic>>>>,
    callback: Arc<dyn Fn(LspEvent) + Send + Sync>,
}

impl LspManager {
    pub fn new<F>(root: PathBuf, on_event: F) -> Self
    where
        F: Fn(LspEvent) + Send + Sync + 'static,
    {
        Self {
            root,
            servers: HashMap::new(),
            custom_servers: HashMap::new(),
            open_docs: HashMap::new(),
            diagnostics: Arc::new(Mutex::new(HashMap::new())),
            callback: Arc::new(on_event),
        }
    }

    /// Registers a custom LSP server command/args override for a language (e.g., from a plugin
    /// or test harness). Clears any previously cached server instance for that language.
    pub fn register_server(&mut self, lang: Language, cmd: impl Into<String>, args: Vec<String>) {
        let key = normalize_lang(lang);
        self.custom_servers.insert(key, (cmd.into(), args));
        self.servers.remove(&key);
    }

    pub fn set_root(&mut self, root: PathBuf) {
        self.root = root;
        self.servers.clear();
        if let Ok(mut g) = self.diagnostics.lock() {
            g.clear();
        }
    }

    fn ensure_server(&mut self, lang: Language) -> Option<&mut LspServer> {
        let key = normalize_lang(lang);
        if let Some(Some(srv)) = self.servers.get_mut(&key) {
            if !srv.is_alive() {
                self.servers.insert(key, None);
            }
        }
        if !self.servers.contains_key(&key) {
            let mut candidates: Vec<(String, Vec<String>)> = Vec::new();
            if let Some((cmd, args)) = self.custom_servers.get(&key) {
                candidates.push((cmd.clone(), args.clone()));
            }
            // Prefer project-local node_modules/.bin/typescript-language-server for JS/TS
            if matches!(key, Language::TypeScript | Language::JavaScript) {
                let local_tsls = self
                    .root
                    .join("node_modules/.bin/typescript-language-server");
                if local_tsls.is_file() {
                    candidates.push((
                        local_tsls.to_string_lossy().to_string(),
                        vec!["--stdio".to_string()],
                    ));
                }
            }
            for (cmd, args) in server_candidates(key) {
                candidates.push((
                    cmd.to_string(),
                    args.iter().map(|s| (*s).to_string()).collect(),
                ));
            }
            let spawned = candidates.into_iter().find_map(|(cmd, args)| {
                let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
                let cb = Arc::clone(&self.callback);
                LspServer::spawn(
                    &cmd,
                    &arg_refs,
                    &self.root,
                    lang,
                    Arc::clone(&self.diagnostics),
                    Arc::new(move |ev| cb(ev)),
                )
                .ok()
            });
            self.servers.insert(key, spawned);
        }
        self.servers.get_mut(&key).and_then(|opt| opt.as_mut())
    }

    pub fn active_server_name(&self, lang: Language) -> Option<&str> {
        let key = normalize_lang(lang);
        self.servers
            .get(&key)
            .and_then(|opt| opt.as_ref())
            .map(|s| s.name.as_str())
    }

    pub fn sync_kind(&self, lang: Language) -> Option<TextDocumentSyncKind> {
        let key = normalize_lang(lang);
        self.servers
            .get(&key)
            .and_then(|opt| opt.as_ref())
            .map(|s| s.sync_kind())
    }

    pub fn notify_open(&mut self, path: &Path, lang: Language, text: &str) {
        self.open_docs
            .insert(path.to_path_buf(), (lang, text.to_string()));
        if let Some(srv) = self.ensure_server(lang) {
            srv.did_open(path, lang, text);
        } else {
            self.run_fallback_diagnostics(path, lang, text);
        }
    }

    pub fn notify_change(&mut self, path: &Path, lang: Language, text: &str) {
        self.open_docs
            .insert(path.to_path_buf(), (lang, text.to_string()));
        if let Some(srv) = self.ensure_server(lang) {
            let newly_opened = srv.did_open(path, lang, text);
            if !newly_opened {
                srv.did_change(path, text);
            }
        } else {
            self.run_fallback_diagnostics(path, lang, text);
        }
    }

    /// Sends an explicit incremental change to the LSP server (or falls back to full sync when the
    /// server only supports `Full`, or runs local fallback diagnostics when no server is running).
    pub fn notify_change_incremental(
        &mut self,
        path: &Path,
        lang: Language,
        change: IncrementalChange,
        new_full_text: Option<&str>,
    ) {
        let updated_text = if let Some(full) = new_full_text {
            Some(full.to_string())
        } else {
            self.open_docs.get(path).map(|(_, prev)| {
                apply_text_edits(
                    prev,
                    &[TextEdit {
                        range: change.range,
                        new_text: change.text.clone(),
                    }],
                )
            })
        };
        if let Some(ref full) = updated_text {
            self.open_docs
                .insert(path.to_path_buf(), (lang, full.clone()));
        }

        if let Some(srv) = self.ensure_server(lang) {
            srv.did_change_incremental(path, &change, updated_text.as_deref());
        } else if let Some(ref full) = updated_text {
            self.run_fallback_diagnostics(path, lang, full);
        }
    }

    pub fn notify_save(&mut self, path: &Path, lang: Language, text: &str) {
        self.open_docs
            .insert(path.to_path_buf(), (lang, text.to_string()));
        if let Some(srv) = self.ensure_server(lang) {
            srv.did_open(path, lang, text);
            srv.did_save(path, text);
        } else {
            self.run_fallback_diagnostics(path, lang, text);
        }
    }

    pub fn notify_close(&mut self, path: &Path, lang: Language) {
        self.open_docs.remove(path);
        let key = normalize_lang(lang);
        if let Some(Some(srv)) = self.servers.get_mut(&key) {
            srv.did_close(path);
        }
    }

    pub fn request_hover(&mut self, path: &Path, lang: Language, line: usize, col: usize) {
        if let Some(srv) = self.ensure_server(lang) {
            srv.request_hover(path, line, col);
        }
    }

    pub fn request_references(
        &mut self,
        path: &Path,
        lang: Language,
        line: usize,
        col: usize,
        include_declaration: bool,
    ) {
        if let Some(srv) = self.ensure_server(lang) {
            srv.request_references(path, line, col, include_declaration);
        } else if let Some((_, text)) = self.open_docs.get(path) {
            let locs = local_references(path, lang, text, line, col);
            (self.callback)(LspEvent::ReferencesReady(locs));
        } else if let Ok(text) = std::fs::read_to_string(path) {
            let locs = local_references(path, lang, &text, line, col);
            (self.callback)(LspEvent::ReferencesReady(locs));
        } else {
            (self.callback)(LspEvent::ReferencesReady(Vec::new()));
        }
    }

    pub fn request_rename(
        &mut self,
        path: &Path,
        lang: Language,
        line: usize,
        col: usize,
        new_name: &str,
    ) {
        if let Some(srv) = self.ensure_server(lang) {
            srv.request_rename(path, line, col, new_name);
        } else if let Some((_, text)) = self.open_docs.get(path) {
            if let Some(edit) = local_rename(path, lang, text, line, col, new_name) {
                (self.callback)(LspEvent::RenameReady(edit));
            }
        } else if let Ok(text) = std::fs::read_to_string(path) {
            if let Some(edit) = local_rename(path, lang, &text, line, col, new_name) {
                (self.callback)(LspEvent::RenameReady(edit));
            }
        }
    }

    pub fn request_code_actions(&mut self, path: &Path, lang: Language, range: LspRange) {
        let diags = self.diagnostics_for(path);
        if let Some(srv) = self.ensure_server(lang) {
            srv.request_code_actions(path, range, &diags);
        } else {
            let actions = local_code_actions(path, &diags, range);
            (self.callback)(LspEvent::CodeActionsReady(actions));
        }
    }

    pub fn request_document_symbols(&mut self, path: &Path, lang: Language) {
        if let Some(srv) = self.ensure_server(lang) {
            srv.request_document_symbols(path);
        } else {
            let symbols = if let Some((_, text)) = self.open_docs.get(path) {
                local_document_symbols(lang, text)
            } else if let Ok(text) = std::fs::read_to_string(path) {
                local_document_symbols(lang, &text)
            } else {
                Vec::new()
            };
            (self.callback)(LspEvent::DocumentSymbolsReady {
                path: path.to_path_buf(),
                symbols,
            });
        }
    }

    pub fn request_workspace_symbols(&mut self, lang: Language, query: &str) {
        if let Some(srv) = self.ensure_server(lang) {
            srv.request_workspace_symbols(query);
        } else {
            let symbols = local_workspace_symbols(query, &self.open_docs);
            (self.callback)(LspEvent::WorkspaceSymbolsReady(symbols));
        }
    }

    pub fn request_signature_help(
        &mut self,
        path: &Path,
        lang: Language,
        line: usize,
        col: usize,
    ) {
        if let Some(srv) = self.ensure_server(lang) {
            srv.request_signature_help(path, line, col);
        }
    }

    pub fn request_inlay_hints(&mut self, path: &Path, lang: Language, range: LspRange) {
        if let Some(srv) = self.ensure_server(lang) {
            srv.request_inlay_hints(path, range);
        } else {
            (self.callback)(LspEvent::InlayHintsReady {
                path: path.to_path_buf(),
                hints: Vec::new(),
            });
        }
    }

    pub fn request_formatting(
        &mut self,
        path: &Path,
        lang: Language,
        text: &str,
        tab_size: usize,
        insert_spaces: bool,
    ) {
        if let Some(srv) = self.ensure_server(lang) {
            srv.did_open(path, lang, text);
            srv.request_formatting(path, text, tab_size, insert_spaces);
            return;
        }
        // Built-in & CLI fallback formatters when no LSP is running
        let path_buf = path.to_path_buf();
        let src = text.to_string();
        let cb = Arc::clone(&self.callback);
        thread::spawn(move || {
            let formatted = match lang {
                Language::Json => {
                    let is_jsonc = path_buf
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("jsonc"));
                    if !is_jsonc {
                        serde_json::from_str::<Value>(&src)
                            .ok()
                            .and_then(|v| serde_json::to_string_pretty(&v).ok())
                            .map(|mut s| {
                                s.push('\n');
                                s
                            })
                    } else {
                        None
                    }
                }
                Language::Rust => run_stdin_formatter("rustfmt", &["--edition", "2024"], &src)
                    .or_else(|| run_stdin_formatter("rustfmt", &[], &src)),
                Language::Go => run_stdin_formatter("gofmt", &[], &src),
                Language::C | Language::Cpp => run_stdin_formatter("clang-format", &[], &src),
                Language::Python => run_stdin_formatter("ruff", &["format", "-"], &src)
                    .or_else(|| run_stdin_formatter("black", &["-q", "-"], &src)),
                Language::Shell => run_stdin_formatter("shfmt", &[], &src),
                _ => None,
            };
            if let Some(new_text) = formatted {
                if new_text != src {
                    cb(LspEvent::FormattingReady {
                        path: path_buf,
                        new_text,
                    });
                }
            }
        });
    }

    fn run_fallback_diagnostics(&self, path: &Path, lang: Language, text: &str) {
        match lang {
            Language::PlainText | Language::Markdown => {
                let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
                if let Ok(mut guard) = self.diagnostics.lock() {
                    guard.insert(canon, Vec::new());
                }
                (self.callback)(LspEvent::DiagnosticsUpdated);
            }
            Language::Python => self.run_python_fallback_check(path, text),
            Language::Json => self.run_json_check(path, text),
            Language::Toml => self.run_toml_check(path, text),
            Language::Shell => self.run_shell_check(path, text),
            Language::Html => self.run_html_fallback_check(path, text),
            _ => self.run_generic_fallback_check(path, lang, text),
        }
    }

    fn run_json_check(&self, path: &Path, text: &str) {
        let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let mut diags = Vec::new();
        let is_jsonc = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("jsonc"));
        if !text.trim().is_empty() {
            let check_text = if is_jsonc {
                strip_jsonc_comments_and_trailing_commas(text)
            } else {
                text.to_string()
            };
            if let Err(err) = serde_json::from_str::<Value>(&check_text) {
                let line = err.line().saturating_sub(1);
                let byte_col = err.column().saturating_sub(1);
                let col = text
                    .lines()
                    .nth(line)
                    .map(|l| byte_col_to_char_col(l, byte_col))
                    .unwrap_or(byte_col);
                diags.push(Diagnostic {
                    line,
                    start_col: col,
                    end_col: col + 1,
                    severity: DiagnosticSeverity::Error,
                    message: format!("JSON syntax error: {err}"),
                    suggestion: None,
                });
            }
        }
        if let Ok(mut guard) = self.diagnostics.lock() {
            guard.insert(canon, diags);
        }
        (self.callback)(LspEvent::DiagnosticsUpdated);
    }

    fn run_toml_check(&self, path: &Path, text: &str) {
        let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let mut diags = Vec::new();
        if !text.trim().is_empty() {
            if let Err(err) = toml::from_str::<toml::Value>(text) {
                let (line, col, end_col) = if let Some(span) = err.span() {
                    let start_byte = span.start.min(text.len());
                    let end_byte = span.end.min(text.len()).max(start_byte);
                    let prefix = &text[..start_byte];
                    let l = prefix.bytes().filter(|&b| b == b'\n').count();
                    let c = prefix
                        .rsplit('\n')
                        .next()
                        .map(|s| s.chars().count())
                        .unwrap_or(0);
                    let span_slice = &text[start_byte..end_byte];
                    let same_line_chars = span_slice
                        .split('\n')
                        .next()
                        .map(|s| s.chars().count())
                        .unwrap_or(1)
                        .max(1);
                    (l, c, c + same_line_chars)
                } else {
                    (0, 0, 1)
                };
                diags.push(Diagnostic {
                    line,
                    start_col: col,
                    end_col,
                    severity: DiagnosticSeverity::Error,
                    message: format!("TOML error: {}", err.message()),
                    suggestion: None,
                });
            }
        }
        if let Ok(mut guard) = self.diagnostics.lock() {
            guard.insert(canon, diags);
        }
        (self.callback)(LspEvent::DiagnosticsUpdated);
    }

    fn run_shell_check(&self, path: &Path, text: &str) {
        let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let src = text.to_string();
        let diags_arc = Arc::clone(&self.diagnostics);
        let cb = Arc::clone(&self.callback);

        // Pick shell interpreter based on shebang or extension
        let first_line = text.lines().next().unwrap_or("").trim();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase());
        let shell_cmd: &'static str = if first_line.starts_with("#!") && first_line.contains("zsh")
            || ext.as_deref() == Some("zsh")
        {
            "zsh"
        } else if first_line.starts_with("#!")
            && (first_line.ends_with("/sh") || first_line.ends_with(" sh"))
        {
            "sh"
        } else {
            "bash"
        };

        thread::spawn(move || {
            let Ok(mut child) = Command::new(shell_cmd)
                .args(["-n"])
                .env("LC_ALL", "C")
                .env("LANG", "C")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
            else {
                return;
            };
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(src.as_bytes());
            }
            let Ok(output) = child.wait_with_output() else {
                return;
            };
            let mut diags = Vec::new();
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                for err_line in stderr.lines() {
                    let mut line_num = 0usize;
                    if let Some(idx) = err_line.find("line ") {
                        let rest = &err_line[idx + 5..];
                        let digits: String =
                            rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                        if let Ok(n) = digits.parse::<usize>() {
                            line_num = n.saturating_sub(1);
                        }
                    } else if let Some(rest) = err_line.strip_prefix("zsh:") {
                        let digits: String =
                            rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                        if let Ok(n) = digits.parse::<usize>() {
                            line_num = n.saturating_sub(1);
                        }
                    }
                    let line_len = src
                        .lines()
                        .nth(line_num)
                        .map(|l| l.chars().count())
                        .unwrap_or(1)
                        .max(1);
                    diags.push(Diagnostic {
                        line: line_num,
                        start_col: 0,
                        end_col: line_len,
                        severity: DiagnosticSeverity::Error,
                        message: format!("Shell: {}", err_line.trim()),
                        suggestion: None,
                    });
                }
            }
            if let Ok(mut guard) = diags_arc.lock() {
                guard.insert(canon, diags);
            }
            cb(LspEvent::DiagnosticsUpdated);
        });
    }

    fn run_html_fallback_check(&self, path: &Path, text: &str) {
        let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let mut diags = Vec::new();
        let void_tags: HashSet<&str> = [
            "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param",
            "source", "track", "wbr",
        ]
        .into_iter()
        .collect();

        let mut stack: Vec<(String, usize, usize)> = Vec::new();
        let bytes = text.as_bytes();
        let len = bytes.len();
        let mut i = 0usize;
        let mut line = 0usize;
        let mut col = 0usize;

        while i < len {
            let b = bytes[i];
            if b == b'\n' {
                line += 1;
                col = 0;
                i += 1;
                continue;
            }
            // Skip HTML comments <!-- ... -->
            if bytes[i..].starts_with(b"<!--") {
                i += 4;
                col += 4;
                while i < len && !bytes[i..].starts_with(b"-->") {
                    if bytes[i] == b'\n' {
                        line += 1;
                        col = 0;
                        i += 1;
                    } else {
                        let ch_len = text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                        i += ch_len;
                        col += 1;
                    }
                }
                if i + 3 <= len {
                    i += 3;
                    col += 3;
                }
                continue;
            }
            if b == b'<' && i + 1 < len {
                let next = bytes[i + 1];
                // Skip <!DOCTYPE ...>, <?xml ...?>, <![CDATA[...]]>
                if next == b'!' || next == b'?' {
                    while i < len && bytes[i] != b'>' {
                        if bytes[i] == b'\n' {
                            line += 1;
                            col = 0;
                            i += 1;
                        } else {
                            let ch_len = text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                            i += ch_len;
                            col += 1;
                        }
                    }
                    if i < len {
                        i += 1;
                        col += 1;
                    }
                    continue;
                }
                let tag_line = line;
                let tag_col = col;
                let is_closing = next == b'/';
                let name_start = if is_closing { i + 2 } else { i + 1 };
                if name_start < len && bytes[name_start].is_ascii_alphabetic() {
                    let mut name_end = name_start;
                    while name_end < len
                        && (bytes[name_end].is_ascii_alphanumeric()
                            || bytes[name_end] == b'-'
                            || bytes[name_end] == b':')
                    {
                        name_end += 1;
                    }
                    let tag_name = text[name_start..name_end].to_ascii_lowercase();
                    // Scan until closing `>`, respecting quoted attribute values
                    let mut j = name_end;
                    let mut in_q: Option<u8> = None;
                    let mut self_closing = false;
                    while j < len {
                        let c = bytes[j];
                        if c == b'\n' {
                            line += 1;
                            col = 0;
                            j += 1;
                            continue;
                        }
                        if let Some(q) = in_q {
                            if c == q {
                                in_q = None;
                            }
                        } else if c == b'"' || c == b'\'' {
                            in_q = Some(c);
                        } else if c == b'>' {
                            if j > name_end && bytes[j - 1] == b'/' {
                                self_closing = true;
                            }
                            j += 1;
                            col += 1;
                            break;
                        }
                        let ch_len = text[j..].chars().next().map(|ch| ch.len_utf8()).unwrap_or(1);
                        j += ch_len;
                        col += 1;
                    }
                    i = j;

                    if is_closing {
                        if let Some(pos) = stack.iter().rposition(|(n, _, _)| n == &tag_name) {
                            for (unclosed, ul, uc) in stack.drain((pos + 1)..) {
                                diags.push(Diagnostic {
                                    line: ul,
                                    start_col: uc,
                                    end_col: uc + unclosed.len() + 2,
                                    severity: DiagnosticSeverity::Warning,
                                    message: format!("Unclosed tag '<{unclosed}>' before '</{tag_name}>'"),
                                    suggestion: None,
                                });
                            }
                            stack.pop();
                        } else {
                            diags.push(Diagnostic {
                                line: tag_line,
                                start_col: tag_col,
                                end_col: tag_col + tag_name.len() + 3,
                                severity: DiagnosticSeverity::Error,
                                message: format!("Unexpected closing tag '</{tag_name}>'"),
                                suggestion: None,
                            });
                        }
                    } else if !self_closing && !void_tags.contains(tag_name.as_str()) {
                        // Skip raw content of <script> and <style> blocks
                        if tag_name == "script" || tag_name == "style" {
                            let close_pat = format!("</{tag_name}");
                            let lower_rest = text[i..].to_ascii_lowercase();
                            if let Some(rel) = lower_rest.find(&close_pat) {
                                for ch in text[i..i + rel].chars() {
                                    if ch == '\n' {
                                        line += 1;
                                        col = 0;
                                    } else {
                                        col += 1;
                                    }
                                }
                                i += rel;
                                stack.push((tag_name, tag_line, tag_col));
                            } else {
                                stack.push((tag_name, tag_line, tag_col));
                            }
                        } else {
                            stack.push((tag_name, tag_line, tag_col));
                        }
                    }
                    continue;
                }
            }
            let ch_len = text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
            i += ch_len;
            col += 1;
        }

        for (tag, l, c) in stack {
            diags.push(Diagnostic {
                line: l,
                start_col: c,
                end_col: c + tag.len() + 2,
                severity: DiagnosticSeverity::Warning,
                message: format!("Unclosed tag '<{tag}>'"),
                suggestion: None,
            });
        }

        if let Ok(mut guard) = self.diagnostics.lock() {
            guard.insert(canon, diags);
        }
        (self.callback)(LspEvent::DiagnosticsUpdated);
    }

    pub fn request_completion(
        &mut self,
        path: &Path,
        lang: Language,
        line: usize,
        col: usize,
        prefix: &str,
        buffer_text: &str,
    ) {
        if let Some(srv) = self.ensure_server(lang) {
            srv.request_completion(path, line, col);
        } else {
            let items = Self::local_completions(lang, prefix, buffer_text, true);
            (self.callback)(LspEvent::CompletionsReady(items));
        }
    }

    /// Rich fuzzy/similarity-ranked completions across full language dictionaries + buffer symbols.
    /// When `include_all` is true (Ctrl+Space), returns the entire ranked catalog (100+ items).
    pub fn local_completions(
        lang: Language,
        prefix: &str,
        buffer_text: &str,
        include_all: bool,
    ) -> Vec<CompletionItem> {
        let mut seen = HashSet::new();
        let mut candidates: Vec<CompletionItem> = Vec::new();

        for (label, detail) in language_symbol_catalog(lang) {
            if seen.insert((*label).to_string()) {
                candidates.push(CompletionItem {
                    label: (*label).to_string(),
                    detail: (*detail).to_string(),
                });
            }
        }

        // Add all identifiers defined/used in the current buffer
        for tok in buffer_text.split(|c: char| !lang.is_word_char(c)) {
            if tok.len() >= 2
                && tok
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '-' || c == '$')
                && tok != prefix
                && seen.insert(tok.to_string())
            {
                candidates.push(CompletionItem {
                    label: tok.to_string(),
                    detail: "local".to_string(),
                });
            }
        }

        let p = prefix.trim();
        if p.is_empty() {
            candidates.sort_by(|a, b| a.label.to_lowercase().cmp(&b.label.to_lowercase()));
            if !include_all {
                candidates.truncate(12);
            }
            return candidates;
        }

        // Special instant HTML5 boilerplate suggestion when typing `!` on an otherwise empty HTML page
        if lang == Language::Html && p == "!" {
            if buffer_text.trim() == "!" {
                return vec![
                    CompletionItem {
                        label: "!".to_string(),
                        detail: "HTML5 boilerplate".to_string(),
                    },
                    CompletionItem {
                        label: "html:5".to_string(),
                        detail: "HTML5 boilerplate".to_string(),
                    },
                ];
            }
            return Vec::new();
        }

        let p_lower = p.to_lowercase();
        let exact_match_exists = candidates
            .iter()
            .any(|item| item.label.eq_ignore_ascii_case(&p_lower));

        let mut scored: Vec<(i32, CompletionItem)> = candidates
            .into_iter()
            .filter_map(|item| {
                let l_lower = item.label.to_lowercase();
                if l_lower == p_lower && !include_all {
                    return None;
                }
                let score = similarity_score(&p_lower, &l_lower, include_all);
                if include_all {
                    Some((score, item))
                } else if exact_match_exists {
                    // Already typed an exact valid symbol (e.g. "print"): only keep longer prefix extensions
                    if l_lower.starts_with(&p_lower) {
                        Some((score, item))
                    } else {
                        None
                    }
                } else if score >= 300 {
                    Some((score, item))
                } else {
                    None
                }
            })
            .collect();

        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.label.len().cmp(&b.1.label.len()))
                .then_with(|| a.1.label.cmp(&b.1.label))
        });

        if !include_all {
            scored.truncate(16);
        }
        scored.into_iter().map(|(_, item)| item).collect()
    }

    pub fn request_definition(&mut self, path: &Path, lang: Language, line: usize, col: usize) {
        if let Some(srv) = self.ensure_server(lang) {
            srv.request_definition(path, line, col);
        }
    }

    pub fn diagnostics_for(&self, path: &Path) -> Vec<Diagnostic> {
        let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        self.diagnostics
            .lock()
            .ok()
            .and_then(|g| g.get(&canon).or_else(|| g.get(path)).cloned())
            .unwrap_or_default()
    }

    /// Universal lightweight syntax & typo checker for languages without an installed LSP server.
    fn run_generic_fallback_check(&self, path: &Path, lang: Language, text: &str) {
        let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let mut diags = Vec::new();

        // 1. Comment/string/raw-string/regex/text-block-aware bracket balance check
        let mut stack: Vec<(char, usize, usize)> = Vec::new();
        let mut in_block_comment_depth: usize = 0;
        let mut in_backtick = false;
        let mut in_triple_quote = false;
        let allow_c_comments = matches!(
            lang,
            Language::Rust
                | Language::JavaScript
                | Language::TypeScript
                | Language::C
                | Language::Cpp
                | Language::Go
                | Language::Java
                | Language::Css
        );
        let allow_line_slash = allow_c_comments && lang != Language::Css;
        let nested_block_comments = lang == Language::Rust;
        let allow_backtick = matches!(
            lang,
            Language::JavaScript | Language::TypeScript | Language::Go
        );
        let allow_regex = matches!(lang, Language::JavaScript | Language::TypeScript);
        let allow_triple_quote = matches!(lang, Language::Java | Language::Python);

        for (line_idx, line) in text.lines().enumerate() {
            let chars: Vec<char> = line.chars().collect();
            let mut col = 0usize;
            let mut in_str: Option<char> = None;
            let mut prev_esc = false;
            let mut prev_sig_char: Option<char> = None;

            while col < chars.len() {
                let ch = chars[col];

                if in_block_comment_depth > 0 {
                    if nested_block_comments && ch == '/' && col + 1 < chars.len() && chars[col + 1] == '*' {
                        in_block_comment_depth += 1;
                        col += 2;
                        continue;
                    }
                    if ch == '*' && col + 1 < chars.len() && chars[col + 1] == '/' {
                        in_block_comment_depth -= 1;
                        col += 2;
                        continue;
                    }
                    col += 1;
                    continue;
                }

                if in_triple_quote {
                    if ch == '"' && col + 2 < chars.len() && chars[col + 1] == '"' && chars[col + 2] == '"' {
                        in_triple_quote = false;
                        col += 3;
                        continue;
                    }
                    col += 1;
                    continue;
                }

                if in_backtick {
                    if lang != Language::Go && ch == '\\' && col + 1 < chars.len() {
                        col += 2;
                        continue;
                    }
                    if ch == '`' {
                        in_backtick = false;
                    }
                    col += 1;
                    continue;
                }

                if let Some(q) = in_str {
                    if !prev_esc && ch == q {
                        in_str = None;
                    }
                    prev_esc = !prev_esc && ch == '\\';
                    col += 1;
                    continue;
                }

                // Line comment `//`
                if allow_line_slash && ch == '/' && col + 1 < chars.len() && chars[col + 1] == '/' {
                    break;
                }
                // Block comment `/*`
                if allow_c_comments && ch == '/' && col + 1 < chars.len() && chars[col + 1] == '*' {
                    in_block_comment_depth = 1;
                    col += 2;
                    continue;
                }
                // Triple quote `"""`
                if allow_triple_quote
                    && ch == '"'
                    && col + 2 < chars.len()
                    && chars[col + 1] == '"'
                    && chars[col + 2] == '"'
                {
                    in_triple_quote = true;
                    col += 3;
                    continue;
                }
                // Backtick raw/template string
                if allow_backtick && ch == '`' {
                    in_backtick = true;
                    col += 1;
                    continue;
                }
                // JS/TS regex literal `/.../`
                if allow_regex
                    && ch == '/'
                    && (prev_sig_char.is_none()
                        || matches!(
                            prev_sig_char,
                            Some('=' | '(' | '[' | ',' | ':' | ';' | '!' | '&' | '|' | '?' | '{' | '}' | '\n')
                        ))
                {
                    let mut j = col + 1;
                    let mut in_class = false;
                    let mut closed = false;
                    while j < chars.len() {
                        if chars[j] == '\\' && j + 1 < chars.len() {
                            j += 2;
                            continue;
                        }
                        if chars[j] == '[' {
                            in_class = true;
                        } else if chars[j] == ']' {
                            in_class = false;
                        } else if chars[j] == '/' && !in_class {
                            j += 1;
                            while j < chars.len() && chars[j].is_ascii_alphabetic() {
                                j += 1;
                            }
                            closed = true;
                            break;
                        }
                        j += 1;
                    }
                    if closed {
                        col = j;
                        prev_sig_char = Some('/');
                        continue;
                    }
                }
                // C/C++ digit separator `1'000'000`
                let is_c_digit_sep = matches!(lang, Language::C | Language::Cpp)
                    && ch == '\''
                    && col > 0
                    && chars[col - 1].is_ascii_hexdigit()
                    && col + 1 < chars.len()
                    && chars[col + 1].is_ascii_hexdigit();
                if is_c_digit_sep {
                    col += 1;
                    continue;
                }

                // Rust char literals like `'{'`, `'"'`, `'\\'` (distinct from lifetimes like `'a`)
                if lang == Language::Rust && ch == '\'' {
                    if col + 2 < chars.len() && chars[col + 1] != '\\' && chars[col + 2] == '\'' {
                        col += 3;
                        continue;
                    }
                    if col + 3 < chars.len() && chars[col + 1] == '\\' && chars[col + 3] == '\'' {
                        col += 4;
                        continue;
                    }
                }

                if ch == '"' || (ch == '\'' && lang != Language::Rust) {
                    in_str = Some(ch);
                    prev_esc = false;
                    col += 1;
                    continue;
                }

                if matches!(ch, '(' | '[' | '{') {
                    stack.push((ch, line_idx, col));
                } else if matches!(ch, ')' | ']' | '}') {
                    let expected = match ch {
                        ')' => '(',
                        ']' => '[',
                        _ => '{',
                    };
                    if let Some((open, _, _)) = stack.last().copied() {
                        if open == expected {
                            stack.pop();
                        } else {
                            diags.push(Diagnostic {
                                line: line_idx,
                                start_col: col,
                                end_col: col + 1,
                                severity: DiagnosticSeverity::Error,
                                message: format!("Mismatched closing '{ch}'"),
                                suggestion: None,
                            });
                        }
                    } else {
                        diags.push(Diagnostic {
                            line: line_idx,
                            start_col: col,
                            end_col: col + 1,
                            severity: DiagnosticSeverity::Error,
                            message: format!("Unexpected closing '{ch}'"),
                            suggestion: None,
                        });
                    }
                }
                if !ch.is_whitespace() {
                    prev_sig_char = Some(ch);
                }
                col += 1;
            }
        }
        for (open, l, c) in stack {
            diags.push(Diagnostic {
                line: l,
                start_col: c,
                end_col: c + 1,
                severity: DiagnosticSeverity::Error,
                message: format!("Unclosed '{open}'"),
                suggestion: None,
            });
        }

        // 2. Check obvious function-call typos against known language builtins (skipping definitions & member calls)
        if matches!(
            lang,
            Language::JavaScript
                | Language::TypeScript
                | Language::Go
                | Language::Java
                | Language::Rust
                | Language::C
                | Language::Cpp
        ) {
            let dict: HashSet<&str> = language_symbol_catalog(lang)
                .iter()
                .map(|(w, _)| *w)
                .collect();
            for (line_idx, line) in text.lines().enumerate() {
                let trimmed = line.trim();
                if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*') {
                    continue;
                }
                let chars: Vec<char> = line.chars().collect();
                let mut i = 0;
                while i < chars.len() {
                    if chars[i].is_alphabetic() || chars[i] == '_' {
                        let start = i;
                        while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                            i += 1;
                        }
                        let word: String = chars[start..i].iter().collect();
                        let next_is_call = i < chars.len() && chars[i] == '(';
                        let is_member_call = start > 0 && chars[start - 1] == '.';
                        let looks_like_definition = trimmed.contains(&format!("function {word}"))
                            || trimmed.contains(&format!("func {word}"))
                            || trimmed.contains(&format!("fn {word}"))
                            || (next_is_call && trimmed.ends_with('{'));
                        let declared_elsewhere = text.contains(&format!("function {word}"))
                            || text.contains(&format!("const {word}"))
                            || text.contains(&format!("let {word}"))
                            || text.contains(&format!("func {word}"))
                            || text.contains(&format!("fn {word}"))
                            || text.contains(&format!(" {word}("))
                            || text.contains(&format!("def {word}"));
                        if next_is_call
                            && !is_member_call
                            && !looks_like_definition
                            && !dict.contains(word.as_str())
                            && !declared_elsewhere
                        {
                            if let Some(sug) = suggest_typo_fix(lang, &word, "") {
                                diags.push(Diagnostic {
                                    line: line_idx,
                                    start_col: start,
                                    end_col: i,
                                    severity: DiagnosticSeverity::Warning,
                                    message: format!(
                                        "Unknown symbol '{word}'  → Did you mean '{sug}'? (Ctrl+.)"
                                    ),
                                    suggestion: Some(sug),
                                });
                            }
                        }
                    } else {
                        i += 1;
                    }
                }
            }
        }

        if let Ok(mut guard) = self.diagnostics.lock() {
            guard.insert(canon, diags);
        }
        (self.callback)(LspEvent::DiagnosticsUpdated);
    }

    fn run_python_fallback_check(&self, path: &Path, text: &str) {
        let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let src = text.to_string();
        let diags_arc = Arc::clone(&self.diagnostics);
        let cb = Arc::clone(&self.callback);
        let venv_py = self.root.join(".venv/bin/python");
        let py_cmd = if venv_py.is_file() {
            venv_py.to_string_lossy().to_string()
        } else {
            "python3".to_string()
        };

        thread::spawn(move || {
            let script = r#"
import ast, builtins, json, sys
src = sys.stdin.read()
out = []
try:
    tree = ast.parse(src)
except SyntaxError as e:
    line = max(0, (e.lineno or 1) - 1)
    col = max(0, (e.offset or 1) - 1)
    out.append({"line": line, "start": col, "end": col + 1, "name": "", "msg": f"SyntaxError: {e.msg}"})
    print(json.dumps(out))
    sys.exit(0)

defined = set(dir(builtins))
def add_args(args):
    for a in getattr(args, "posonlyargs", []) + args.args + args.kwonlyargs:
        defined.add(a.arg)
    if args.vararg: defined.add(args.vararg.arg)
    if args.kwarg: defined.add(args.kwarg.arg)

for node in ast.walk(tree):
    if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
        defined.add(node.name)
        add_args(node.args)
    elif isinstance(node, ast.Lambda):
        add_args(node.args)
    elif isinstance(node, ast.ClassDef):
        defined.add(node.name)
    elif isinstance(node, ast.Import):
        for alias in node.names:
            defined.add((alias.asname or alias.name).split(".")[0])
    elif isinstance(node, ast.ImportFrom):
        for alias in node.names:
            defined.add(alias.asname or alias.name)
    elif isinstance(node, ast.Name) and isinstance(node.ctx, ast.Store):
        defined.add(node.id)
    elif isinstance(node, ast.ExceptHandler) and node.name:
        defined.add(node.name)
    elif hasattr(ast, "MatchAs") and isinstance(node, ast.MatchAs) and node.name:
        defined.add(node.name)
    elif hasattr(ast, "MatchStar") and isinstance(node, ast.MatchStar) and node.name:
        defined.add(node.name)
    elif hasattr(ast, "MatchMapping") and isinstance(node, ast.MatchMapping) and node.rest:
        defined.add(node.rest)

for node in ast.walk(tree):
    if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load):
        if node.id not in defined:
            line = max(0, node.lineno - 1)
            col = max(0, node.col_offset)
            out.append({"line": line, "start": col, "end": col + len(node.id), "name": node.id, "msg": f"Undefined name '{node.id}'"})

print(json.dumps(out))
"#;
            let Ok(mut child) = Command::new(&py_cmd)
                .args(["-c", script])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            else {
                return;
            };
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(src.as_bytes());
            }
            let Ok(output) = child.wait_with_output() else {
                return;
            };
            let mut parsed = Vec::new();
            if let Ok(arr) = serde_json::from_slice::<Vec<Value>>(&output.stdout) {
                for item in arr {
                    let line = item["line"].as_u64().unwrap_or(0) as usize;
                    let start_col = item["start"].as_u64().unwrap_or(0) as usize;
                    let end_col = item["end"].as_u64().unwrap_or((start_col + 1) as u64) as usize;
                    let bad_name = item["name"].as_str().unwrap_or("");
                    let raw_msg = item["msg"].as_str().unwrap_or("Error").to_string();
                    let suggestion = if !bad_name.is_empty() {
                        suggest_typo_fix(Language::Python, bad_name, &src)
                    } else {
                        None
                    };
                    let message = if let Some(ref sug) = suggestion {
                        format!("{raw_msg}  → Did you mean '{sug}'? (Ctrl+.)")
                    } else {
                        raw_msg
                    };
                    parsed.push(Diagnostic {
                        line,
                        start_col,
                        end_col: end_col.max(start_col + 1),
                        severity: DiagnosticSeverity::Error,
                        message,
                        suggestion,
                    });
                }
            }
            if let Ok(mut guard) = diags_arc.lock() {
                guard.insert(canon, parsed);
            }
            cb(LspEvent::DiagnosticsUpdated);
        });
    }
}

fn extract_slice_at(text: &str, line: usize, start_col: usize, end_col: usize) -> String {
    let Some(l) = text.lines().nth(line) else {
        return String::new();
    };
    let chars: Vec<char> = l.chars().collect();
    let s = start_col.min(chars.len());
    let e = end_col.min(chars.len());
    if s < e {
        chars[s..e].iter().collect()
    } else {
        String::new()
    }
}

/// Finds the closest valid symbol in the language catalog or buffer using Levenshtein distance.
pub fn suggest_typo_fix(lang: Language, bad: &str, buffer_text: &str) -> Option<String> {
    let bad = bad.trim();
    if bad.len() < 2 {
        return None;
    }
    let bad_lower = bad.to_lowercase();
    let max_dist = if bad.len() <= 4 { 1 } else { 2 };

    let mut best: Option<(usize, String)> = None;
    let mut check = |cand: &str| {
        if cand.eq_ignore_ascii_case(bad) || cand.len() < 2 {
            return;
        }
        let d = levenshtein(&bad_lower, &cand.to_lowercase());
        if d <= max_dist && best.as_ref().is_none_or(|(bd, _)| d < *bd) {
            best = Some((d, cand.to_string()));
        }
    };

    for (sym, _) in language_symbol_catalog(lang) {
        check(sym);
    }
    for tok in buffer_text.split(|c: char| !c.is_alphanumeric() && c != '_') {
        if tok.len() >= 3 && tok != bad {
            check(tok);
        }
    }

    best.map(|(_, s)| s)
}

/// Damerau-Levenshtein distance (treats adjacent transpositions like `fucn`->`func` as distance 1).
fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let m = a.len();
    let n = b.len();
    let mut dp = vec![vec![0usize; n + 1]; m + 1];
    for (i, row) in dp.iter_mut().enumerate().take(m + 1) {
        row[0] = i;
    }
    for j in 0..=n {
        dp[0][j] = j;
    }
    for i in 1..=m {
        for j in 1..=n {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut val = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                val = val.min(dp[i - 2][j - 2] + 1);
            }
            dp[i][j] = val;
        }
    }
    dp[m][n]
}

fn similarity_score(query: &str, cand: &str, include_typo_fallback: bool) -> i32 {
    if cand == query {
        return 1000;
    }
    if cand.starts_with(query) {
        return 800 - (cand.len() as i32 - query.len() as i32).min(100);
    }
    if cand.contains(query) {
        return 500 - (cand.len() as i32 - query.len() as i32).min(100);
    }
    // Subsequence fuzzy match (e.g. "prn" -> "println!")
    let mut qi = query.chars().peekable();
    for ch in cand.chars() {
        if qi.peek() == Some(&ch) {
            qi.next();
        }
    }
    if qi.peek().is_none() {
        return 300 - (cand.len() as i32 - query.len() as i32).min(80);
    }
    // Levenshtein typo ranking (used on explicit Ctrl+Space, not for live typing popup)
    if include_typo_fallback {
        let dist = levenshtein(query, cand);
        if dist <= 2 {
            return 220 - (dist as i32 * 60);
        }
    }
    0
}

fn normalize_lang(lang: Language) -> Language {
    match lang {
        Language::JavaScript | Language::TypeScript => Language::TypeScript,
        Language::C | Language::Cpp => Language::Cpp,
        other => other,
    }
}

fn server_candidates(lang: Language) -> Vec<(&'static str, &'static [&'static str])> {
    match lang {
        Language::Rust => vec![("rust-analyzer", &[])],
        Language::Python => vec![
            ("basedpyright-langserver", &["--stdio"]),
            ("pyright-langserver", &["--stdio"]),
            ("pylsp", &[]),
            ("ruff", &["server"]),
        ],
        Language::TypeScript | Language::JavaScript => vec![
            ("typescript-language-server", &["--stdio"]),
            ("deno", &["lsp"]),
        ],
        Language::C | Language::Cpp => vec![("clangd", &[])],
        Language::Go => vec![("gopls", &[])],
        Language::Java => vec![("jdtls", &[])],
        Language::Html => vec![("vscode-html-language-server", &["--stdio"])],
        Language::Css => vec![("vscode-css-language-server", &["--stdio"])],
        Language::Json => vec![("vscode-json-language-server", &["--stdio"])],
        Language::Toml => vec![("taplo", &["lsp", "stdio"]), ("tombi", &["lsp"])],
        Language::Markdown => vec![("marksman", &["server"])],
        Language::Shell => vec![("bash-language-server", &["start"])],
        _ => vec![],
    }
}

fn byte_col_to_char_col(line: &str, byte_col: usize) -> usize {
    let clamped = byte_col.min(line.len());
    let mut boundary = clamped;
    while boundary > 0 && !line.is_char_boundary(boundary) {
        boundary -= 1;
    }
    line[..boundary].chars().count()
}

fn strip_jsonc_comments_and_trailing_commas(src: &str) -> String {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0usize;
    let mut in_str = false;
    let mut prev_esc = false;

    while i < len {
        let b = bytes[i];
        if in_str {
            let ch = src[i..].chars().next().unwrap();
            out.push(ch);
            if !prev_esc && b == b'"' {
                in_str = false;
            }
            prev_esc = !prev_esc && b == b'\\';
            i += ch.len_utf8();
            continue;
        }
        if b == b'"' {
            in_str = true;
            prev_esc = false;
            out.push('"');
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            while i < len && bytes[i] != b'\n' {
                out.push(' ');
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            out.push_str("  ");
            i += 2;
            while i < len {
                if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
                    out.push_str("  ");
                    i += 2;
                    break;
                }
                if bytes[i] == b'\n' {
                    out.push('\n');
                    i += 1;
                } else {
                    let ch = src[i..].chars().next().unwrap();
                    out.push(' ');
                    i += ch.len_utf8();
                }
            }
            continue;
        }
        let ch = src[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    // Replace trailing commas before `}` or `]` with space (preserving line/col offsets)
    let mut chars: Vec<char> = out.chars().collect();
    let mut k = 0;
    let mut in_s = false;
    let mut esc = false;
    while k < chars.len() {
        let c = chars[k];
        if in_s {
            if !esc && c == '"' {
                in_s = false;
            }
            esc = !esc && c == '\\';
            k += 1;
            continue;
        }
        if c == '"' {
            in_s = true;
            esc = false;
        } else if c == ',' {
            let mut j = k + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                chars[k] = ' ';
            }
        }
        k += 1;
    }
    chars.into_iter().collect()
}

fn run_stdin_formatter(cmd: &str, args: &[&str], src: &str) -> Option<String> {
    let mut child = Command::new(cmd)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(src.as_bytes());
    }
    let output = child.wait_with_output().ok()?;
    if output.status.success() {
        String::from_utf8(output.stdout).ok()
    } else {
        None
    }
}

/// Comprehensive multi-language symbol dictionary for rich Ctrl+Space & fuzzy ranking.
fn language_symbol_catalog(lang: Language) -> &'static [(&'static str, &'static str)] {
    match lang {
        Language::Python => &[
            ("print", "fn"), ("len", "fn"), ("range", "fn"), ("input", "fn"), ("open", "fn"),
            ("int", "type"), ("str", "type"), ("float", "type"), ("bool", "type"), ("bytes", "type"),
            ("list", "type"), ("dict", "type"), ("set", "type"), ("tuple", "type"), ("frozenset", "type"),
            ("object", "type"), ("type", "fn"), ("isinstance", "fn"), ("issubclass", "fn"),
            ("enumerate", "fn"), ("zip", "fn"), ("map", "fn"), ("filter", "fn"), ("sorted", "fn"),
            ("reversed", "fn"), ("sum", "fn"), ("min", "fn"), ("max", "fn"), ("abs", "fn"),
            ("round", "fn"), ("pow", "fn"), ("divmod", "fn"), ("all", "fn"), ("any", "fn"),
            ("chr", "fn"), ("ord", "fn"), ("hex", "fn"), ("bin", "fn"), ("oct", "fn"),
            ("id", "fn"), ("hash", "fn"), ("repr", "fn"), ("format", "fn"), ("dir", "fn"),
            ("vars", "fn"), ("locals", "fn"), ("globals", "fn"), ("getattr", "fn"), ("setattr", "fn"),
            ("hasattr", "fn"), ("delattr", "fn"), ("callable", "fn"), ("iter", "fn"), ("next", "fn"),
            ("super", "fn"), ("property", "dec"), ("staticmethod", "dec"), ("classmethod", "dec"),
            ("def", "kw"), ("class", "kw"), ("return", "kw"), ("yield", "kw"), ("import", "kw"),
            ("from", "kw"), ("as", "kw"), ("if", "kw"), ("elif", "kw"), ("else", "kw"),
            ("for", "kw"), ("while", "kw"), ("break", "kw"), ("continue", "kw"), ("pass", "kw"),
            ("try", "kw"), ("except", "kw"), ("finally", "kw"), ("raise", "kw"), ("with", "kw"),
            ("async", "kw"), ("await", "kw"), ("lambda", "kw"), ("match", "kw"), ("case", "kw"),
            ("True", "const"), ("False", "const"), ("None", "const"), ("self", "var"),
            ("Exception", "err"), ("ValueError", "err"), ("TypeError", "err"), ("KeyError", "err"),
            ("IndexError", "err"), ("AttributeError", "err"), ("RuntimeError", "err"),
            ("FileNotFoundError", "err"), ("ImportError", "err"), ("StopIteration", "err"),
            ("os", "mod"), ("sys", "mod"), ("json", "mod"), ("math", "mod"), ("random", "mod"),
            ("datetime", "mod"), ("pathlib", "mod"), ("re", "mod"), ("time", "mod"), ("asyncio", "mod"),
            ("collections", "mod"), ("itertools", "mod"), ("functools", "mod"), ("typing", "mod"),
            ("subprocess", "mod"), ("threading", "mod"), ("dataclasses", "mod"), ("enum", "mod"),
            ("__init__", "dunder"), ("__str__", "dunder"), ("__repr__", "dunder"), ("__main__", "const"),
        ],
        Language::Rust => &[
            ("println!", "macro"), ("eprintln!", "macro"), ("print!", "macro"), ("format!", "macro"),
            ("vec!", "macro"), ("dbg!", "macro"), ("assert!", "macro"), ("assert_eq!", "macro"),
            ("panic!", "macro"), ("todo!", "macro"), ("unimplemented!", "macro"), ("unreachable!", "macro"),
            ("matches!", "macro"), ("include_str!", "macro"), ("include_bytes!", "macro"), ("cfg!", "macro"),
            ("fn", "kw"), ("let", "kw"), ("mut", "kw"), ("const", "kw"), ("static", "kw"),
            ("pub", "kw"), ("struct", "kw"), ("enum", "kw"), ("trait", "kw"), ("impl", "kw"),
            ("for", "kw"), ("in", "kw"), ("while", "kw"), ("loop", "kw"), ("if", "kw"),
            ("else", "kw"), ("match", "kw"), ("return", "kw"), ("break", "kw"), ("continue", "kw"),
            ("use", "kw"), ("mod", "kw"), ("crate", "kw"), ("super", "kw"), ("self", "kw"),
            ("Self", "type"), ("where", "kw"), ("async", "kw"), ("await", "kw"), ("move", "kw"),
            ("type", "kw"), ("as", "kw"), ("unsafe", "kw"), ("dyn", "kw"), ("extern", "kw"),
            ("String", "type"), ("str", "type"), ("Vec", "type"), ("Option", "type"), ("Result", "type"),
            ("Some", "var"), ("None", "var"), ("Ok", "var"), ("Err", "var"), ("Box", "type"),
            ("Arc", "type"), ("Rc", "type"), ("Mutex", "type"), ("RwLock", "type"), ("RefCell", "type"),
            ("HashMap", "type"), ("HashSet", "type"), ("BTreeMap", "type"), ("VecDeque", "type"),
            ("Path", "type"), ("PathBuf", "type"), ("Duration", "type"), ("Instant", "type"),
            ("i8", "type"), ("i16", "type"), ("i32", "type"), ("i64", "type"), ("isize", "type"),
            ("u8", "type"), ("u16", "type"), ("u32", "type"), ("u64", "type"), ("usize", "type"),
            ("f32", "type"), ("f64", "type"), ("bool", "type"), ("char", "type"),
            ("unwrap", "fn"), ("unwrap_or", "fn"), ("unwrap_or_else", "fn"), ("expect", "fn"),
            ("clone", "fn"), ("to_string", "fn"), ("into", "fn"), ("from", "fn"), ("iter", "fn"),
            ("into_iter", "fn"), ("collect", "fn"), ("map", "fn"), ("filter", "fn"), ("push", "fn"),
            ("len", "fn"), ("is_empty", "fn"), ("contains", "fn"), ("Default", "trait"),
            ("Clone", "trait"), ("Copy", "trait"), ("Debug", "trait"), ("Display", "trait"),
            ("PartialEq", "trait"), ("Eq", "trait"), ("Hash", "trait"), ("Iterator", "trait"),
        ],
        Language::JavaScript => &[
            ("console", "var"), ("console.log", "fn"), ("console.error", "fn"), ("console.warn", "fn"), ("console.table", "fn"),
            ("function", "kw"), ("const", "kw"), ("let", "kw"), ("var", "kw"), ("return", "kw"),
            ("if", "kw"), ("else", "kw"), ("for", "kw"), ("while", "kw"), ("switch", "kw"),
            ("case", "kw"), ("break", "kw"), ("continue", "kw"), ("class", "kw"), ("extends", "kw"),
            ("new", "kw"), ("this", "kw"), ("super", "kw"), ("import", "kw"), ("export", "kw"),
            ("default", "kw"), ("from", "kw"), ("async", "kw"), ("await", "kw"), ("try", "kw"),
            ("catch", "kw"), ("finally", "kw"), ("throw", "kw"), ("typeof", "kw"), ("instanceof", "kw"),
            ("delete", "kw"), ("yield", "kw"), ("static", "kw"), ("debugger", "kw"),
            ("Promise", "type"), ("Array", "type"), ("Object", "type"), ("Map", "type"), ("Set", "type"),
            ("Date", "type"), ("RegExp", "type"), ("Error", "type"), ("Symbol", "type"), ("BigInt", "type"),
            ("JSON.stringify", "fn"), ("JSON.parse", "fn"), ("Math.max", "fn"), ("Math.min", "fn"),
            ("Math.floor", "fn"), ("Math.round", "fn"), ("Math.random", "fn"), ("fetch", "fn"),
            ("setTimeout", "fn"), ("setInterval", "fn"), ("clearTimeout", "fn"), ("addEventListener", "fn"),
            ("document.querySelector", "fn"), ("document.getElementById", "fn"), ("window", "var"),
            ("parseInt", "fn"), ("parseFloat", "fn"), ("isNaN", "fn"), ("Array.isArray", "fn"),
            ("Object.keys", "fn"), ("Object.values", "fn"), ("Object.entries", "fn"),
            ("map", "fn"), ("filter", "fn"), ("reduce", "fn"), ("forEach", "fn"), ("find", "fn"),
            ("includes", "fn"), ("push", "fn"), ("slice", "fn"), ("splice", "fn"), ("join", "fn"),
            ("split", "fn"), ("trim", "fn"), ("startsWith", "fn"), ("endsWith", "fn"), ("length", "prop"),
        ],
        Language::TypeScript => &[
            ("console", "var"), ("console.log", "fn"), ("console.error", "fn"), ("console.warn", "fn"), ("console.table", "fn"),
            ("function", "kw"), ("const", "kw"), ("let", "kw"), ("var", "kw"), ("return", "kw"),
            ("if", "kw"), ("else", "kw"), ("for", "kw"), ("while", "kw"), ("switch", "kw"),
            ("case", "kw"), ("break", "kw"), ("continue", "kw"), ("class", "kw"), ("extends", "kw"),
            ("new", "kw"), ("this", "kw"), ("super", "kw"), ("import", "kw"), ("export", "kw"),
            ("default", "kw"), ("from", "kw"), ("async", "kw"), ("await", "kw"), ("try", "kw"),
            ("catch", "kw"), ("finally", "kw"), ("throw", "kw"), ("typeof", "kw"), ("instanceof", "kw"),
            ("interface", "kw"), ("type", "kw"), ("enum", "kw"), ("implements", "kw"), ("readonly", "kw"),
            ("keyof", "kw"), ("infer", "kw"), ("satisfies", "kw"), ("declare", "kw"), ("namespace", "kw"),
            ("abstract", "kw"), ("override", "kw"), ("asserts", "kw"), ("unique", "kw"),
            ("string", "type"), ("number", "type"), ("boolean", "type"), ("void", "type"), ("unknown", "type"),
            ("never", "type"), ("bigint", "type"), ("symbol", "type"),
            ("Promise", "type"), ("Array", "type"), ("Object", "type"), ("Map", "type"), ("Set", "type"),
            ("Record", "type"), ("Partial", "type"), ("Required", "type"), ("Pick", "type"), ("Omit", "type"),
            ("Exclude", "type"), ("Extract", "type"), ("ReturnType", "type"), ("Parameters", "type"), ("Awaited", "type"),
            ("Date", "type"), ("RegExp", "type"),
            ("JSON.stringify", "fn"), ("JSON.parse", "fn"), ("Math.max", "fn"), ("Math.min", "fn"),
            ("Math.floor", "fn"), ("Math.round", "fn"), ("Math.random", "fn"), ("fetch", "fn"),
            ("setTimeout", "fn"), ("setInterval", "fn"), ("clearTimeout", "fn"), ("addEventListener", "fn"),
            ("document.querySelector", "fn"), ("document.getElementById", "fn"), ("window", "var"),
            ("parseInt", "fn"), ("parseFloat", "fn"), ("isNaN", "fn"), ("Array.isArray", "fn"),
            ("Object.keys", "fn"), ("Object.values", "fn"), ("Object.entries", "fn"),
            ("map", "fn"), ("filter", "fn"), ("reduce", "fn"), ("forEach", "fn"), ("find", "fn"),
            ("includes", "fn"), ("push", "fn"), ("slice", "fn"), ("splice", "fn"), ("join", "fn"),
            ("split", "fn"), ("trim", "fn"), ("startsWith", "fn"), ("endsWith", "fn"), ("length", "prop"),
        ],
        Language::C => &[
            ("printf", "fn"), ("fprintf", "fn"), ("sprintf", "fn"), ("snprintf", "fn"), ("scanf", "fn"),
            ("malloc", "fn"), ("calloc", "fn"), ("realloc", "fn"), ("free", "fn"), ("memcpy", "fn"),
            ("memmove", "fn"), ("memset", "fn"), ("strlen", "fn"), ("strcmp", "fn"), ("strncmp", "fn"),
            ("strcpy", "fn"), ("strncpy", "fn"), ("fopen", "fn"), ("fclose", "fn"), ("fread", "fn"),
            ("fwrite", "fn"), ("sizeof", "kw"), ("#include", "pp"), ("#define", "pp"),
            ("int", "type"), ("long", "type"), ("short", "type"), ("char", "type"), ("float", "type"),
            ("double", "type"), ("void", "type"), ("bool", "type"), ("size_t", "type"), ("ssize_t", "type"),
            ("uint8_t", "type"), ("uint16_t", "type"), ("uint32_t", "type"), ("uint64_t", "type"),
            ("int32_t", "type"), ("int64_t", "type"), ("FILE", "type"), ("NULL", "const"),
            ("struct", "kw"), ("union", "kw"), ("enum", "kw"), ("typedef", "kw"), ("restrict", "kw"),
            ("const", "kw"), ("static", "kw"), ("extern", "kw"), ("volatile", "kw"), ("inline", "kw"),
            ("signed", "kw"), ("unsigned", "kw"), ("return", "kw"), ("if", "kw"), ("else", "kw"),
            ("for", "kw"), ("while", "kw"), ("do", "kw"), ("switch", "kw"), ("case", "kw"),
            ("default", "kw"), ("break", "kw"), ("continue", "kw"), ("goto", "kw"),
        ],
        Language::Cpp => &[
            ("printf", "fn"), ("fprintf", "fn"), ("snprintf", "fn"), ("sizeof", "kw"),
            ("int", "type"), ("long", "type"), ("short", "type"), ("char", "type"), ("float", "type"),
            ("double", "type"), ("void", "type"), ("bool", "type"), ("size_t", "type"), ("uint32_t", "type"),
            ("int32_t", "type"), ("uint64_t", "type"), ("struct", "kw"), ("enum", "kw"), ("typedef", "kw"),
            ("const", "kw"), ("static", "kw"), ("extern", "kw"), ("return", "kw"), ("if", "kw"),
            ("else", "kw"), ("for", "kw"), ("while", "kw"), ("switch", "kw"), ("break", "kw"),
            ("continue", "kw"), ("class", "kw"), ("public", "kw"), ("private", "kw"), ("protected", "kw"),
            ("namespace", "kw"), ("using", "kw"), ("template", "kw"), ("typename", "kw"), ("auto", "kw"),
            ("virtual", "kw"), ("override", "kw"), ("final", "kw"), ("noexcept", "kw"), ("explicit", "kw"),
            ("mutable", "kw"), ("friend", "kw"), ("concept", "kw"), ("requires", "kw"), ("consteval", "kw"),
            ("constexpr", "kw"), ("nullptr", "const"), ("static_cast", "kw"), ("dynamic_cast", "kw"),
            ("std::cout", "var"), ("std::cerr", "var"), ("std::endl", "var"), ("std::string", "type"),
            ("std::string_view", "type"), ("std::vector", "type"), ("std::map", "type"),
            ("std::unordered_map", "type"), ("std::unique_ptr", "type"), ("std::shared_ptr", "type"),
            ("std::optional", "type"), ("std::variant", "type"), ("std::span", "type"),
        ],
        Language::Go => &[
            ("fmt.Println", "fn"), ("fmt.Printf", "fn"), ("fmt.Sprintf", "fn"), ("fmt.Errorf", "fn"),
            ("package", "kw"), ("import", "kw"), ("func", "kw"), ("var", "kw"), ("const", "kw"),
            ("type", "kw"), ("struct", "kw"), ("interface", "kw"), ("map", "kw"), ("chan", "kw"),
            ("go", "kw"), ("defer", "kw"), ("select", "kw"), ("case", "kw"), ("default", "kw"),
            ("if", "kw"), ("else", "kw"), ("for", "kw"), ("range", "kw"), ("switch", "kw"),
            ("return", "kw"), ("break", "kw"), ("continue", "kw"), ("make", "fn"), ("new", "fn"),
            ("len", "fn"), ("cap", "fn"), ("append", "fn"), ("copy", "fn"), ("delete", "fn"),
            ("close", "fn"), ("panic", "fn"), ("recover", "fn"), ("string", "type"), ("error", "type"),
            ("int", "type"), ("int64", "type"), ("float64", "type"), ("bool", "type"), ("byte", "type"),
        ],
        Language::Java => &[
            ("public", "kw"), ("private", "kw"), ("protected", "kw"), ("class", "kw"), ("interface", "kw"),
            ("enum", "kw"), ("record", "kw"), ("extends", "kw"), ("implements", "kw"), ("static", "kw"),
            ("final", "kw"), ("abstract", "kw"), ("void", "type"), ("return", "kw"), ("new", "kw"),
            ("this", "kw"), ("super", "kw"), ("package", "kw"), ("import", "kw"), ("try", "kw"),
            ("catch", "kw"), ("finally", "kw"), ("throw", "kw"), ("throws", "kw"), ("if", "kw"),
            ("else", "kw"), ("for", "kw"), ("while", "kw"), ("switch", "kw"), ("case", "kw"),
            ("break", "kw"), ("continue", "kw"), ("true", "const"), ("false", "const"), ("null", "const"),
            ("String", "type"), ("Integer", "type"), ("Double", "type"), ("Boolean", "type"),
            ("Object", "type"), ("List", "type"), ("ArrayList", "type"), ("Map", "type"),
            ("HashMap", "type"), ("Set", "type"), ("HashSet", "type"), ("Optional", "type"),
            ("Stream", "type"), ("System.out.println", "fn"), ("System.out.printf", "fn"),
            ("@Override", "ann"), ("@Deprecated", "ann"), ("@SuppressWarnings", "ann"),
            ("Exception", "err"), ("RuntimeException", "err"), ("IllegalArgumentException", "err"),
        ],
        Language::Html => &[
            // Snippets & Emmet shortcuts
            ("!", "snip"), ("html:5", "snip"), ("html5", "snip"), ("doc", "snip"),
            ("link:css", "snip"), ("script:src", "snip"), ("meta:vp", "snip"),
            ("a:blank", "snip"), ("form:post", "snip"), ("ul>li*3", "snip"), ("btn", "snip"),
            // Document & Semantic Tags
            ("html", "tag"), ("head", "tag"), ("body", "tag"), ("title", "tag"), ("meta", "tag"),
            ("link", "tag"), ("script", "tag"), ("style", "tag"), ("base", "tag"), ("noscript", "tag"),
            ("div", "tag"), ("span", "tag"), ("section", "tag"), ("article", "tag"),
            ("header", "tag"), ("footer", "tag"), ("nav", "tag"), ("main", "tag"), ("aside", "tag"),
            ("h1", "tag"), ("h2", "tag"), ("h3", "tag"), ("h4", "tag"), ("h5", "tag"), ("h6", "tag"),
            ("p", "tag"), ("a", "tag"), ("img", "tag"), ("picture", "tag"), ("figure", "tag"),
            ("figcaption", "tag"), ("br", "tag"), ("hr", "tag"), ("pre", "tag"), ("code", "tag"),
            ("blockquote", "tag"), ("strong", "tag"), ("em", "tag"), ("small", "tag"), ("mark", "tag"),
            ("time", "tag"), ("sub", "tag"), ("sup", "tag"), ("abbr", "tag"), ("cite", "tag"),
            // Lists & Tables
            ("ul", "tag"), ("ol", "tag"), ("li", "tag"), ("dl", "tag"), ("dt", "tag"), ("dd", "tag"),
            ("table", "tag"), ("thead", "tag"), ("tbody", "tag"), ("tfoot", "tag"), ("tr", "tag"),
            ("th", "tag"), ("td", "tag"), ("caption", "tag"), ("colgroup", "tag"), ("col", "tag"),
            // Forms & Interactive
            ("form", "tag"), ("input", "tag"), ("button", "tag"), ("label", "tag"), ("select", "tag"),
            ("option", "tag"), ("optgroup", "tag"), ("textarea", "tag"), ("fieldset", "tag"),
            ("legend", "tag"), ("datalist", "tag"), ("output", "tag"), ("progress", "tag"),
            ("meter", "tag"), ("dialog", "tag"), ("details", "tag"), ("summary", "tag"),
            ("template", "tag"), ("slot", "tag"),
            // Media & SVG
            ("video", "tag"), ("audio", "tag"), ("source", "tag"), ("track", "tag"),
            ("iframe", "tag"), ("embed", "tag"), ("object", "tag"), ("canvas", "tag"),
            ("svg", "tag"), ("path", "tag"), ("circle", "tag"), ("rect", "tag"), ("line", "tag"),
            ("polygon", "tag"), ("polyline", "tag"), ("g", "tag"), ("defs", "tag"), ("use", "tag"),
            // Attributes
            ("class", "attr"), ("id", "attr"), ("style", "attr"), ("title", "attr"), ("lang", "attr"),
            ("dir", "attr"), ("href", "attr"), ("src", "attr"), ("alt", "attr"), ("rel", "attr"),
            ("type", "attr"), ("name", "attr"), ("value", "attr"), ("placeholder", "attr"),
            ("target", "attr"), ("download", "attr"), ("loading", "attr"), ("decoding", "attr"),
            ("defer", "attr"), ("async", "attr"), ("charset", "attr"), ("content", "attr"),
            ("http-equiv", "attr"), ("width", "attr"), ("height", "attr"), ("sizes", "attr"),
            ("srcset", "attr"), ("media", "attr"), ("crossorigin", "attr"), ("integrity", "attr"),
            ("action", "attr"), ("method", "attr"), ("enctype", "attr"), ("for", "attr"),
            ("required", "attr"), ("disabled", "attr"), ("readonly", "attr"), ("checked", "attr"),
            ("selected", "attr"), ("multiple", "attr"), ("hidden", "attr"), ("autofocus", "attr"),
            ("autocomplete", "attr"), ("novalidate", "attr"), ("min", "attr"), ("max", "attr"),
            ("step", "attr"), ("pattern", "attr"), ("maxlength", "attr"), ("minlength", "attr"),
            ("rows", "attr"), ("cols", "attr"), ("colspan", "attr"), ("rowspan", "attr"),
            ("controls", "attr"), ("autoplay", "attr"), ("loop", "attr"), ("muted", "attr"),
            ("poster", "attr"), ("open", "attr"), ("tabindex", "attr"), ("role", "attr"),
            ("aria-label", "attr"), ("aria-hidden", "attr"), ("aria-expanded", "attr"),
            ("aria-controls", "attr"), ("aria-describedby", "attr"), ("aria-live", "attr"),
            ("data-", "attr"), ("onclick", "attr"), ("onchange", "attr"), ("oninput", "attr"),
            ("onsubmit", "attr"), ("viewBox", "attr"), ("xmlns", "attr"), ("fill", "attr"),
            ("stroke", "attr"), ("stroke-width", "attr"),
            // Common Attribute Values
            ("stylesheet", "val"), ("noopener noreferrer", "val"), ("_blank", "val"),
            ("module", "val"), ("text/javascript", "val"), ("text/css", "val"), ("UTF-8", "val"),
            ("lazy", "val"), ("eager", "val"), ("checkbox", "val"), ("radio", "val"),
            ("email", "val"), ("password", "val"), ("submit", "val"), ("number", "val"),
            ("date", "val"), ("file", "val"), ("search", "val"), ("tel", "val"), ("url", "val"),
        ],
        Language::Css => &[
            ("display", "prop"), ("position", "prop"), ("flex", "val"), ("grid", "val"), ("block", "val"),
            ("inline-block", "val"), ("none", "val"), ("relative", "val"), ("absolute", "val"),
            ("fixed", "val"), ("sticky", "val"), ("flex-direction", "prop"), ("justify-content", "prop"),
            ("align-items", "prop"), ("gap", "prop"), ("grid-template-columns", "prop"),
            ("width", "prop"), ("height", "prop"), ("min-width", "prop"), ("max-width", "prop"),
            ("margin", "prop"), ("padding", "prop"), ("border", "prop"), ("border-radius", "prop"),
            ("background", "prop"), ("background-color", "prop"), ("color", "prop"), ("opacity", "prop"),
            ("font-family", "prop"), ("font-size", "prop"), ("font-weight", "prop"), ("line-height", "prop"),
            ("text-align", "prop"), ("overflow", "prop"), ("z-index", "prop"), ("cursor", "prop"),
            ("transition", "prop"), ("transform", "prop"), ("box-shadow", "prop"), ("box-sizing", "prop"),
            ("pointer", "val"), ("center", "val"), ("space-between", "val"), ("column", "val"),
            ("@media", "at"), ("@keyframes", "at"), ("@import", "at"), ("var()", "fn"), ("calc()", "fn"),
        ],
        Language::Shell => &[
            ("echo", "cmd"), ("printf", "cmd"), ("export", "kw"), ("local", "kw"), ("readonly", "kw"),
            ("if", "kw"), ("then", "kw"), ("else", "kw"), ("elif", "kw"), ("fi", "kw"),
            ("for", "kw"), ("in", "kw"), ("do", "kw"), ("done", "kw"), ("while", "kw"),
            ("case", "kw"), ("esac", "kw"), ("function", "kw"), ("return", "kw"), ("exit", "cmd"),
            ("cd", "cmd"), ("ls", "cmd"), ("mkdir", "cmd"), ("rm", "cmd"), ("cp", "cmd"), ("mv", "cmd"),
            ("cat", "cmd"), ("grep", "cmd"), ("sed", "cmd"), ("awk", "cmd"), ("find", "cmd"),
            ("chmod", "cmd"), ("chown", "cmd"), ("curl", "cmd"), ("tar", "cmd"), ("git", "cmd"),
            ("set -euo pipefail", "snip"), ("true", "const"), ("false", "const"),
        ],
        Language::Json => &[
            ("true", "const"), ("false", "const"), ("null", "const"),
            ("\"name\"", "key"), ("\"version\"", "key"), ("\"description\"", "key"),
            ("\"scripts\"", "key"), ("\"dependencies\"", "key"), ("\"devDependencies\"", "key"),
        ],
        Language::Toml => &[
            ("true", "const"), ("false", "const"), ("[package]", "sec"), ("[dependencies]", "sec"),
            ("[workspace]", "sec"), ("[profile.release]", "sec"), ("[ui]", "sec"), ("[syntax]", "sec"),
            ("name", "key"), ("version", "key"), ("edition", "key"), ("authors", "key"), ("license", "key"),
        ],
        Language::Markdown => &[
            ("# ", "h1"), ("## ", "h2"), ("### ", "h3"), ("```rust", "code"), ("```python", "code"),
            ("```bash", "code"), ("- [ ] ", "task"), ("- [x] ", "done"), ("**bold**", "fmt"),
            ("> ", "quote"), ("---", "hr"),
        ],
        _ => &[],
    }
}
