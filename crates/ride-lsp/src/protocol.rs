use crate::types::{
    CodeAction, CodeActionCommand, CompletionItem, DocumentSymbol, InlayHint, InlayHintKind,
    Location, LspPosition, LspRange, ParameterInfo, SignatureHelp, SignatureInfo, SymbolKind,
    TextDocumentSyncKind, TextEdit, WorkspaceEdit, WorkspaceSymbol,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

pub fn path_to_uri(path: &Path) -> String {
    let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let raw = abs.to_string_lossy();
    let mut encoded = String::with_capacity(raw.len() + 7);
    encoded.push_str("file://");
    for b in raw.bytes() {
        match b {
            b' ' => encoded.push_str("%20"),
            b'#' => encoded.push_str("%23"),
            b'%' => encoded.push_str("%25"),
            b'?' => encoded.push_str("%3F"),
            _ => encoded.push(b as char),
        }
    }
    encoded
}

pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let raw = uri.strip_prefix("file://")?;
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    decoded.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(decoded).ok().map(PathBuf::from)
}

pub fn write_lsp_message<W: Write>(writer: &mut W, val: &Value) -> std::io::Result<()> {
    let body = val.to_string();
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    writer.write_all(header.as_bytes())?;
    writer.write_all(body.as_bytes())?;
    writer.flush()
}

pub fn read_lsp_message<R: BufRead>(reader: &mut R) -> Option<Value> {
    let mut content_length: usize = 0;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).ok()?;
        if n == 0 {
            return None;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
            content_length = rest.trim().parse().unwrap_or(0);
        }
    }
    if content_length == 0 {
        return None;
    }
    let mut body = vec![0u8; content_length];
    reader.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

pub fn range_to_json(range: LspRange) -> Value {
    json!({
        "start": { "line": range.start.line, "character": range.start.character },
        "end": { "line": range.end.line, "character": range.end.character },
    })
}

pub fn parse_position(val: &Value) -> Option<LspPosition> {
    let line = val.get("line")?.as_u64()? as usize;
    let character = val.get("character")?.as_u64()? as usize;
    Some(LspPosition { line, character })
}

pub fn parse_range(val: &Value) -> Option<LspRange> {
    let start = parse_position(val.get("start")?)?;
    let end = parse_position(val.get("end")?)?;
    Some(LspRange { start, end })
}

/// Extracts `TextDocumentSyncKind` from an LSP `initialize` result.
/// Defaults to `Incremental` when advertised as 2, `None` when 0, and `Full` otherwise.
pub fn parse_sync_kind(init_result: &Value) -> TextDocumentSyncKind {
    let sync = init_result
        .get("capabilities")
        .and_then(|c| c.get("textDocumentSync"));
    let code = match sync {
        Some(Value::Number(n)) => n.as_u64(),
        Some(Value::Object(obj)) => obj.get("change").and_then(|v| v.as_u64()),
        _ => None,
    };
    match code {
        Some(0) => TextDocumentSyncKind::None,
        Some(2) => TextDocumentSyncKind::Incremental,
        _ => TextDocumentSyncKind::Full,
    }
}

pub fn parse_completions(result: &Value) -> Vec<CompletionItem> {
    let arr = if let Some(a) = result.as_array() {
        a
    } else if let Some(a) = result.get("items").and_then(|v| v.as_array()) {
        a
    } else {
        return Vec::new();
    };
    arr.iter()
        .take(250)
        .filter_map(|item| {
            let label = item.get("label")?.as_str()?.to_string();
            let detail = item
                .get("detail")
                .and_then(|d| d.as_str())
                .unwrap_or("lsp")
                .to_string();
            Some(CompletionItem { label, detail })
        })
        .collect()
}

pub fn parse_definition(result: &Value) -> Option<(PathBuf, usize, usize)> {
    let loc = if let Some(arr) = result.as_array() {
        arr.first()?
    } else {
        result
    };
    let uri = loc
        .get("uri")
        .or_else(|| loc.get("targetUri"))
        .and_then(|u| u.as_str())?;
    let range = loc
        .get("range")
        .or_else(|| loc.get("targetSelectionRange"))?;
    let line = range["start"]["line"].as_u64()? as usize;
    let col = range["start"]["character"].as_u64()? as usize;
    Some((uri_to_path(uri)?, line, col))
}

pub fn parse_hover(result: &Value) -> Option<String> {
    let contents = result.get("contents")?;
    if let Some(s) = contents.as_str() {
        let t = s.trim();
        return (!t.is_empty()).then(|| t.to_string());
    }
    if let Some(s) = contents.get("value").and_then(|v| v.as_str()) {
        let t = s.trim();
        return (!t.is_empty()).then(|| t.to_string());
    }
    if let Some(arr) = contents.as_array() {
        let joined: Vec<String> = arr
            .iter()
            .filter_map(|item| {
                item.as_str()
                    .or_else(|| item.get("value").and_then(|v| v.as_str()))
                    .map(|s| s.trim().to_string())
            })
            .filter(|s| !s.is_empty())
            .collect();
        if !joined.is_empty() {
            return Some(joined.join("\n"));
        }
    }
    None
}

pub fn parse_text_edits(val: &Value) -> Vec<TextEdit> {
    let Some(arr) = val.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|e| {
            let range = parse_range(e.get("range")?)?;
            let new_text = e.get("newText")?.as_str()?.to_string();
            Some(TextEdit { range, new_text })
        })
        .collect()
}

pub fn parse_locations(result: &Value) -> Vec<Location> {
    let items: Vec<&Value> = if let Some(arr) = result.as_array() {
        arr.iter().collect()
    } else if result.is_object() {
        vec![result]
    } else {
        return Vec::new();
    };

    items
        .into_iter()
        .filter_map(|loc| {
            let uri = loc
                .get("uri")
                .or_else(|| loc.get("targetUri"))
                .and_then(|u| u.as_str())?;
            let range_val = loc
                .get("range")
                .or_else(|| loc.get("targetSelectionRange"))
                .or_else(|| loc.get("targetRange"))?;
            Some(Location {
                path: uri_to_path(uri)?,
                range: parse_range(range_val)?,
            })
        })
        .collect()
}

pub fn parse_workspace_edit(result: &Value) -> Option<WorkspaceEdit> {
    if result.is_null() || !result.is_object() {
        return None;
    }
    let mut changes: HashMap<PathBuf, Vec<TextEdit>> = HashMap::new();

    if let Some(obj) = result.get("changes").and_then(|v| v.as_object()) {
        for (uri, edits_val) in obj {
            if let Some(path) = uri_to_path(uri) {
                let edits = parse_text_edits(edits_val);
                if !edits.is_empty() {
                    changes.entry(path).or_default().extend(edits);
                }
            }
        }
    }

    if let Some(doc_changes) = result.get("documentChanges").and_then(|v| v.as_array()) {
        for dc in doc_changes {
            if let (Some(uri), Some(edits_val)) = (
                dc.get("textDocument")
                    .and_then(|td| td.get("uri"))
                    .and_then(|u| u.as_str()),
                dc.get("edits"),
            ) {
                if let Some(path) = uri_to_path(uri) {
                    let edits = parse_text_edits(edits_val);
                    if !edits.is_empty() {
                        changes.entry(path).or_default().extend(edits);
                    }
                }
            }
        }
    }

    Some(WorkspaceEdit { changes })
}

fn parse_command(val: &Value) -> Option<CodeActionCommand> {
    let command = val.get("command")?.as_str()?.to_string();
    let title = val
        .get("title")
        .and_then(|t| t.as_str())
        .unwrap_or(&command)
        .to_string();
    let arguments = val
        .get("arguments")
        .and_then(|a| a.as_array())
        .cloned()
        .unwrap_or_default();
    Some(CodeActionCommand {
        title,
        command,
        arguments,
    })
}

pub fn parse_code_actions(result: &Value) -> Vec<CodeAction> {
    let Some(arr) = result.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let title = item.get("title")?.as_str()?.to_string();
            // Distinguish legacy Command (has string `command` field at top level, no `edit`/`kind`)
            if item.get("command").and_then(|c| c.as_str()).is_some() {
                let cmd = parse_command(item)?;
                return Some(CodeAction {
                    title,
                    kind: None,
                    is_preferred: false,
                    edit: None,
                    command: Some(cmd),
                });
            }
            let kind = item
                .get("kind")
                .and_then(|k| k.as_str())
                .map(|s| s.to_string());
            let is_preferred = item
                .get("isPreferred")
                .and_then(|b| b.as_bool())
                .unwrap_or(false);
            let edit = item.get("edit").and_then(parse_workspace_edit);
            let command = item.get("command").and_then(parse_command);
            Some(CodeAction {
                title,
                kind,
                is_preferred,
                edit,
                command,
            })
        })
        .collect()
}

fn parse_document_symbol_item(item: &Value) -> Option<DocumentSymbol> {
    let name = item.get("name")?.as_str()?.to_string();
    let kind = SymbolKind::from_lsp(item.get("kind").and_then(|k| k.as_u64()).unwrap_or(0));
    let detail = item
        .get("detail")
        .and_then(|d| d.as_str())
        .map(|s| s.to_string());

    // Hierarchical DocumentSymbol has `range` and `selectionRange`;
    // flat SymbolInformation has `location.range`.
    let (range, selection_range) = if let Some(r) = item.get("range").and_then(parse_range) {
        let sel = item
            .get("selectionRange")
            .and_then(parse_range)
            .unwrap_or(r);
        (r, sel)
    } else if let Some(r) = item
        .get("location")
        .and_then(|l| l.get("range"))
        .and_then(parse_range)
    {
        (r, r)
    } else {
        return None;
    };

    let children = item
        .get("children")
        .and_then(|c| c.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(parse_document_symbol_item)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    Some(DocumentSymbol {
        name,
        detail,
        kind,
        range,
        selection_range,
        children,
    })
}

pub fn parse_document_symbols(result: &Value) -> Vec<DocumentSymbol> {
    let Some(arr) = result.as_array() else {
        return Vec::new();
    };
    arr.iter().filter_map(parse_document_symbol_item).collect()
}

pub fn parse_workspace_symbols(result: &Value) -> Vec<WorkspaceSymbol> {
    let Some(arr) = result.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let name = item.get("name")?.as_str()?.to_string();
            let kind = SymbolKind::from_lsp(item.get("kind").and_then(|k| k.as_u64()).unwrap_or(0));
            let container_name = item
                .get("containerName")
                .and_then(|c| c.as_str())
                .map(|s| s.to_string());
            let loc = item.get("location")?;
            let uri = loc.get("uri")?.as_str()?;
            let path = uri_to_path(uri)?;
            let range = loc
                .get("range")
                .and_then(parse_range)
                .unwrap_or_default();
            Some(WorkspaceSymbol {
                name,
                kind,
                container_name,
                location: Location { path, range },
            })
        })
        .collect()
}

fn parse_doc_string(val: Option<&Value>) -> Option<String> {
    let v = val?;
    if let Some(s) = v.as_str() {
        let t = s.trim();
        return (!t.is_empty()).then(|| t.to_string());
    }
    if let Some(s) = v.get("value").and_then(|x| x.as_str()) {
        let t = s.trim();
        return (!t.is_empty()).then(|| t.to_string());
    }
    None
}

pub fn parse_signature_help(result: &Value) -> Option<SignatureHelp> {
    let sigs_arr = result.get("signatures")?.as_array()?;
    if sigs_arr.is_empty() {
        return None;
    }
    let signatures: Vec<SignatureInfo> = sigs_arr
        .iter()
        .filter_map(|sig| {
            let label = sig.get("label")?.as_str()?.to_string();
            let documentation = parse_doc_string(sig.get("documentation"));
            let active_parameter = sig
                .get("activeParameter")
                .and_then(|v| v.as_u64())
                .map(|v| v as usize);
            let parameters = sig
                .get("parameters")
                .and_then(|p| p.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|param| {
                            let param_label = match param.get("label")? {
                                Value::String(s) => s.clone(),
                                Value::Array(bounds) if bounds.len() == 2 => {
                                    let s = bounds[0].as_u64()? as usize;
                                    let e = bounds[1].as_u64()? as usize;
                                    label
                                        .chars()
                                        .skip(s)
                                        .take(e.saturating_sub(s))
                                        .collect::<String>()
                                }
                                _ => return None,
                            };
                            Some(ParameterInfo {
                                label: param_label,
                                documentation: parse_doc_string(param.get("documentation")),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(SignatureInfo {
                label,
                documentation,
                parameters,
                active_parameter,
            })
        })
        .collect();

    if signatures.is_empty() {
        return None;
    }
    let active_signature = result
        .get("activeSignature")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let active_parameter = result
        .get("activeParameter")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;

    let clamped_sig = active_signature.min(signatures.len().saturating_sub(1));
    Some(SignatureHelp {
        signatures,
        active_signature: clamped_sig,
        active_parameter,
    })
}

pub fn parse_inlay_hints(result: &Value) -> Vec<InlayHint> {
    let Some(arr) = result.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let position = parse_position(item.get("position")?)?;
            let label = match item.get("label")? {
                Value::String(s) => s.clone(),
                Value::Array(parts) => parts
                    .iter()
                    .filter_map(|p| p.get("value").and_then(|v| v.as_str()))
                    .collect::<Vec<_>>()
                    .join(""),
                _ => return None,
            };
            let kind = item.get("kind").and_then(|k| k.as_u64()).map(|k| match k {
                1 => InlayHintKind::Type,
                2 => InlayHintKind::Parameter,
                _ => InlayHintKind::Other,
            });
            let padding_left = item
                .get("paddingLeft")
                .and_then(|b| b.as_bool())
                .unwrap_or(false);
            let padding_right = item
                .get("paddingRight")
                .and_then(|b| b.as_bool())
                .unwrap_or(false);
            Some(InlayHint {
                position,
                label,
                kind,
                padding_left,
                padding_right,
            })
        })
        .collect()
}
