use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceBreakpoint {
    pub line: usize,
    pub condition: Option<String>,
    pub hit_condition: Option<String>,
    pub log_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Breakpoint {
    pub id: Option<i64>,
    pub verified: bool,
    pub line: Option<usize>,
    pub message: Option<String>,
    pub source: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackFrame {
    pub id: i64,
    pub name: String,
    pub source: Option<PathBuf>,
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    pub name: String,
    pub variables_reference: i64,
    pub expensive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variable {
    pub name: String,
    pub value: String,
    pub var_type: Option<String>,
    pub variables_reference: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DapEvent {
    Stopped {
        reason: String,
        thread_id: Option<i64>,
        description: Option<String>,
        all_threads_stopped: bool,
    },
    Continued {
        thread_id: i64,
        all_threads_continued: bool,
    },
    Output {
        category: String,
        output: String,
    },
    Terminated {
        restart: bool,
    },
    Exited {
        exit_code: i64,
    },
    Thread {
        reason: String,
        thread_id: i64,
    },
    Breakpoint {
        reason: String,
        breakpoint: Breakpoint,
    },
    StackFrames {
        thread_id: i64,
        frames: Vec<StackFrame>,
    },
    Variables {
        variables_reference: i64,
        variables: Vec<Variable>,
    },
    Error(String),
}

/// Manages source breakpoints across files in the workspace.
#[derive(Debug, Clone, Default)]
pub struct BreakpointManager {
    by_file: HashMap<PathBuf, Vec<SourceBreakpoint>>,
}

impl BreakpointManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Toggles a breakpoint at `(path, line)`. Returns `true` if added, `false` if removed.
    pub fn toggle(&mut self, path: &Path, line: usize) -> bool {
        let entry = self.by_file.entry(path.to_path_buf()).or_default();
        if let Some(pos) = entry.iter().position(|bp| bp.line == line) {
            entry.remove(pos);
            if entry.is_empty() {
                self.by_file.remove(path);
            }
            false
        } else {
            entry.push(SourceBreakpoint {
                line,
                condition: None,
                hit_condition: None,
                log_message: None,
            });
            entry.sort_by_key(|bp| bp.line);
            true
        }
    }

    /// Updates the condition on an existing breakpoint. Returns `true` if found.
    pub fn set_condition(&mut self, path: &Path, line: usize, condition: Option<String>) -> bool {
        if let Some(list) = self.by_file.get_mut(path) {
            if let Some(bp) = list.iter_mut().find(|bp| bp.line == line) {
                bp.condition = condition;
                return true;
            }
        }
        false
    }

    pub fn list_for_file(&self, path: &Path) -> Vec<SourceBreakpoint> {
        self.by_file.get(path).cloned().unwrap_or_default()
    }

    pub fn list_all(&self) -> Vec<(PathBuf, SourceBreakpoint)> {
        let mut all = Vec::new();
        for (path, bps) in &self.by_file {
            for bp in bps {
                all.push((path.clone(), bp.clone()));
            }
        }
        all.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.line.cmp(&b.1.line)));
        all
    }

    pub fn clear_file(&mut self, path: &Path) {
        self.by_file.remove(path);
    }

    pub fn clear_all(&mut self) {
        self.by_file.clear();
    }
}

/// Encodes a DAP JSON payload with `Content-Length` framing.
pub fn encode_dap_message(payload: &Value) -> Vec<u8> {
    let body = payload.to_string();
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    let mut out = Vec::with_capacity(header.len() + body.len());
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(body.as_bytes());
    out
}

/// Reads a single `Content-Length` framed DAP JSON message from `reader`.
/// Returns `Ok(None)` cleanly on EOF before any header bytes are read.
pub fn read_dap_message<R: BufRead>(reader: &mut R) -> Result<Option<Value>, String> {
    let mut content_length: Option<usize> = None;
    let mut line = String::new();
    let mut saw_any_header = false;

    loop {
        line.clear();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("DAP read header error: {e}"))?;
        if n == 0 {
            if !saw_any_header {
                return Ok(None);
            }
            return Err("Unexpected EOF while reading DAP headers".to_string());
        }
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.is_empty() {
            if saw_any_header {
                break;
            }
            continue;
        }
        saw_any_header = true;
        if let Some((k, v)) = trimmed.split_once(':') {
            if k.trim().eq_ignore_ascii_case("Content-Length") {
                content_length = Some(
                    v.trim()
                        .parse::<usize>()
                        .map_err(|e| format!("Invalid Content-Length header: {e}"))?,
                );
            }
        }
    }

    let len = content_length.ok_or_else(|| "Missing Content-Length header in DAP message".to_string())?;
    let mut buf = vec![0u8; len];
    reader
        .read_exact(&mut buf)
        .map_err(|e| format!("DAP read body error: {e}"))?;
    let val: Value =
        serde_json::from_slice(&buf).map_err(|e| format!("DAP JSON parse error: {e}"))?;
    Ok(Some(val))
}

type PendingMap = Arc<Mutex<HashMap<i64, mpsc::Sender<Value>>>>;

/// Debug Adapter Protocol client speaking `Content-Length` JSON-RPC over stdio (or custom streams).
pub struct DapClient {
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    next_seq: AtomicI64,
    pending: PendingMap,
    event_rx: Mutex<mpsc::Receiver<DapEvent>>,
    event_tx: mpsc::Sender<DapEvent>,
    child: Mutex<Option<Child>>,
    timeout: Duration,
}

impl DapClient {
    /// Spawns a DAP adapter executable communicating over stdin/stdout.
    pub fn spawn(program: &str, args: &[&str], cwd: Option<&Path>) -> Result<Self, String> {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn DAP adapter '{program}': {e}"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "Failed to capture DAP adapter stdin".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Failed to capture DAP adapter stdout".to_string())?;

        let client = Self::from_io(stdout, stdin);
        if let Ok(mut guard) = client.child.lock() {
            *guard = Some(child);
        }
        Ok(client)
    }

    /// Creates a `DapClient` over arbitrary `Read` and `Write` streams (ideal for testing/mocking).
    pub fn from_io<R, W>(reader: R, writer: W) -> Self
    where
        R: Read + Send + 'static,
        W: Write + Send + 'static,
    {
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let (event_tx, event_rx) = mpsc::channel();

        let reader_pending = Arc::clone(&pending);
        let reader_events = event_tx.clone();

        thread::spawn(move || {
            let mut buf_reader = BufReader::new(reader);
            loop {
                match read_dap_message(&mut buf_reader) {
                    Ok(Some(msg)) => {
                        let msg_type = msg.get("type").and_then(Value::as_str).unwrap_or("");
                        match msg_type {
                            "response" => {
                                if let Some(req_seq) =
                                    msg.get("request_seq").and_then(Value::as_i64)
                                {
                                    let tx = reader_pending
                                        .lock()
                                        .ok()
                                        .and_then(|mut map| map.remove(&req_seq));
                                    if let Some(tx) = tx {
                                        let _ = tx.send(msg);
                                    }
                                }
                            }
                            "event" => {
                                if let Some(ev) = parse_dap_event(&msg) {
                                    let _ = reader_events.send(ev);
                                }
                            }
                            _ => {}
                        }
                    }
                    Ok(None) => break,
                    Err(e) => {
                        let _ = reader_events.send(DapEvent::Error(e));
                        break;
                    }
                }
            }
        });

        Self {
            writer: Arc::new(Mutex::new(Box::new(writer))),
            next_seq: AtomicI64::new(1),
            pending,
            event_rx: Mutex::new(event_rx),
            event_tx,
            child: Mutex::new(None),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
    }

    /// Drains all currently queued DAP events without blocking.
    pub fn poll_events(&self) -> Vec<DapEvent> {
        let mut out = Vec::new();
        if let Ok(rx) = self.event_rx.lock() {
            while let Ok(ev) = rx.try_recv() {
                out.push(ev);
            }
        }
        out
    }

    /// Waits up to `timeout` for the next DAP event.
    pub fn recv_event_timeout(&self, timeout: Duration) -> Option<DapEvent> {
        self.event_rx
            .lock()
            .ok()
            .and_then(|rx| rx.recv_timeout(timeout).ok())
    }

    /// Sends a DAP request and waits for the matching response body.
    pub fn send_request(&self, command: &str, arguments: Option<Value>) -> Result<Value, String> {
        let seq = self.next_seq.fetch_add(1, Ordering::SeqCst);
        let mut req = json!({
            "seq": seq,
            "type": "request",
            "command": command,
        });
        if let Some(args) = arguments {
            req["arguments"] = args;
        }

        let (tx, rx) = mpsc::channel();
        self.pending
            .lock()
            .map_err(|_| "DAP pending map poisoned".to_string())?
            .insert(seq, tx);

        let frame = encode_dap_message(&req);
        {
            let mut w = self
                .writer
                .lock()
                .map_err(|_| "DAP writer mutex poisoned".to_string())?;
            if let Err(e) = w.write_all(&frame).and_then(|_| w.flush()) {
                if let Ok(mut map) = self.pending.lock() {
                    map.remove(&seq);
                }
                return Err(format!("Failed to write DAP request '{command}': {e}"));
            }
        }

        let resp = rx.recv_timeout(self.timeout).map_err(|_| {
            if let Ok(mut map) = self.pending.lock() {
                map.remove(&seq);
            }
            format!("Timed out waiting for DAP '{command}' response")
        })?;

        let success = resp.get("success").and_then(Value::as_bool).unwrap_or(false);
        if !success {
            let msg = resp
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("DAP request failed");
            return Err(format!("DAP '{command}' failed: {msg}"));
        }
        Ok(resp.get("body").cloned().unwrap_or(Value::Null))
    }

    pub fn initialize(&self, adapter_id: &str) -> Result<Value, String> {
        self.send_request(
            "initialize",
            Some(json!({
                "clientID": "ride",
                "clientName": "RIDE",
                "adapterID": adapter_id,
                "linesStartAt1": true,
                "columnsStartAt1": true,
                "pathFormat": "path",
                "supportsVariableType": true,
                "supportsRunInTerminalRequest": false,
            })),
        )
    }

    pub fn launch(&self, args: Value) -> Result<Value, String> {
        self.send_request("launch", Some(args))
    }

    pub fn attach(&self, args: Value) -> Result<Value, String> {
        self.send_request("attach", Some(args))
    }

    pub fn set_breakpoints(
        &self,
        source_path: &Path,
        lines: &[usize],
    ) -> Result<Vec<Breakpoint>, String> {
        let bps: Vec<Value> = lines.iter().map(|&l| json!({ "line": l })).collect();
        let body = self.send_request(
            "setBreakpoints",
            Some(json!({
                "source": {
                    "path": source_path.to_string_lossy(),
                    "name": source_path.file_name().and_then(|n| n.to_str()).unwrap_or(""),
                },
                "breakpoints": bps,
            })),
        )?;
        let parsed = body
            .get("breakpoints")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().map(parse_breakpoint).collect())
            .unwrap_or_default();
        Ok(parsed)
    }

    pub fn configuration_done(&self) -> Result<(), String> {
        self.send_request("configurationDone", None)?;
        Ok(())
    }

    pub fn continue_exec(&self, thread_id: i64) -> Result<bool, String> {
        let body = self.send_request("continue", Some(json!({ "threadId": thread_id })))?;
        Ok(body
            .get("allThreadsContinued")
            .and_then(Value::as_bool)
            .unwrap_or(true))
    }

    pub fn next(&self, thread_id: i64) -> Result<(), String> {
        self.send_request("next", Some(json!({ "threadId": thread_id })))?;
        Ok(())
    }

    pub fn step_in(&self, thread_id: i64) -> Result<(), String> {
        self.send_request("stepIn", Some(json!({ "threadId": thread_id })))?;
        Ok(())
    }

    pub fn step_out(&self, thread_id: i64) -> Result<(), String> {
        self.send_request("stepOut", Some(json!({ "threadId": thread_id })))?;
        Ok(())
    }

    pub fn pause(&self, thread_id: i64) -> Result<(), String> {
        self.send_request("pause", Some(json!({ "threadId": thread_id })))?;
        Ok(())
    }

    pub fn stack_trace(&self, thread_id: i64) -> Result<Vec<StackFrame>, String> {
        let body = self.send_request(
            "stackTrace",
            Some(json!({ "threadId": thread_id, "startFrame": 0, "levels": 50 })),
        )?;
        let frames: Vec<StackFrame> = body
            .get("stackFrames")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|f| StackFrame {
                        id: f.get("id").and_then(Value::as_i64).unwrap_or(0),
                        name: f
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("<unknown>")
                            .to_string(),
                        source: f
                            .get("source")
                            .and_then(|s| s.get("path"))
                            .and_then(Value::as_str)
                            .map(PathBuf::from),
                        line: f.get("line").and_then(Value::as_u64).unwrap_or(0) as usize,
                        column: f.get("column").and_then(Value::as_u64).unwrap_or(0) as usize,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let _ = self.event_tx.send(DapEvent::StackFrames {
            thread_id,
            frames: frames.clone(),
        });
        Ok(frames)
    }

    pub fn scopes(&self, frame_id: i64) -> Result<Vec<Scope>, String> {
        let body = self.send_request("scopes", Some(json!({ "frameId": frame_id })))?;
        let scopes = body
            .get("scopes")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|s| Scope {
                        name: s
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        variables_reference: s
                            .get("variablesReference")
                            .and_then(Value::as_i64)
                            .unwrap_or(0),
                        expensive: s.get("expensive").and_then(Value::as_bool).unwrap_or(false),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(scopes)
    }

    pub fn variables(&self, variables_reference: i64) -> Result<Vec<Variable>, String> {
        let body = self.send_request(
            "variables",
            Some(json!({ "variablesReference": variables_reference })),
        )?;
        let vars: Vec<Variable> = body
            .get("variables")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|v| Variable {
                        name: v
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        value: v
                            .get("value")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        var_type: v.get("type").and_then(Value::as_str).map(ToString::to_string),
                        variables_reference: v
                            .get("variablesReference")
                            .and_then(Value::as_i64)
                            .unwrap_or(0),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let _ = self.event_tx.send(DapEvent::Variables {
            variables_reference,
            variables: vars.clone(),
        });
        Ok(vars)
    }

    pub fn evaluate(
        &self,
        expression: &str,
        frame_id: Option<i64>,
        context: Option<&str>,
    ) -> Result<String, String> {
        let mut args = json!({ "expression": expression });
        if let Some(fid) = frame_id {
            args["frameId"] = json!(fid);
        }
        if let Some(ctx) = context {
            args["context"] = json!(ctx);
        }
        let body = self.send_request("evaluate", Some(args))?;
        Ok(body
            .get("result")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string())
    }

    pub fn disconnect(&self, terminate_debuggee: bool) -> Result<(), String> {
        self.send_request(
            "disconnect",
            Some(json!({ "terminateDebuggee": terminate_debuggee })),
        )?;
        Ok(())
    }
}

impl Drop for DapClient {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

fn parse_breakpoint(val: &Value) -> Breakpoint {
    Breakpoint {
        id: val.get("id").and_then(Value::as_i64),
        verified: val.get("verified").and_then(Value::as_bool).unwrap_or(false),
        line: val.get("line").and_then(Value::as_u64).map(|l| l as usize),
        message: val
            .get("message")
            .and_then(Value::as_str)
            .map(ToString::to_string),
        source: val
            .get("source")
            .and_then(|s| s.get("path"))
            .and_then(Value::as_str)
            .map(PathBuf::from),
    }
}

fn parse_dap_event(msg: &Value) -> Option<DapEvent> {
    let event = msg.get("event").and_then(Value::as_str)?;
    let body = msg.get("body").cloned().unwrap_or(Value::Null);
    match event {
        "stopped" => Some(DapEvent::Stopped {
            reason: body
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string(),
            thread_id: body.get("threadId").and_then(Value::as_i64),
            description: body
                .get("description")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            all_threads_stopped: body
                .get("allThreadsStopped")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }),
        "continued" => Some(DapEvent::Continued {
            thread_id: body.get("threadId").and_then(Value::as_i64).unwrap_or(0),
            all_threads_continued: body
                .get("allThreadsContinued")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        }),
        "output" => Some(DapEvent::Output {
            category: body
                .get("category")
                .and_then(Value::as_str)
                .unwrap_or("console")
                .to_string(),
            output: body
                .get("output")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        }),
        "terminated" => Some(DapEvent::Terminated {
            restart: body.get("restart").and_then(Value::as_bool).unwrap_or(false),
        }),
        "exited" => Some(DapEvent::Exited {
            exit_code: body.get("exitCode").and_then(Value::as_i64).unwrap_or(0),
        }),
        "thread" => Some(DapEvent::Thread {
            reason: body
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            thread_id: body.get("threadId").and_then(Value::as_i64).unwrap_or(0),
        }),
        "breakpoint" => Some(DapEvent::Breakpoint {
            reason: body
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("changed")
                .to_string(),
            breakpoint: body
                .get("breakpoint")
                .map(parse_breakpoint)
                .unwrap_or(Breakpoint {
                    id: None,
                    verified: false,
                    line: None,
                    message: None,
                    source: None,
                }),
        }),
        _ => None,
    }
}
