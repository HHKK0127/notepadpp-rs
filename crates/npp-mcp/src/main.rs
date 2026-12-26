//! MCP-over-stdio server for notepadpp-rs.
//!
//! Implements the Model Context Protocol (MCP) over stdin/stdout. Unlike a
//! shell + Python string-replacement workflow, arguments travel as JSON, so
//! backticks, quotes and backslashes need no escaping. Tools operate directly
//! on files, so they work with or without the GUI running.
//!
//! # Protocol
//! Each line on stdin is a JSON-RPC request; the response is one JSON line.
//! Supported methods: `initialize`, `tools/list`, `tools/call`.

use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

mod edit;

/// JSON-RPC request.
#[derive(Debug, Deserialize)]
struct Request {
    /// Notification when absent, standard request otherwise.
    id: Option<Value>,
    method: String,
    params: Option<Value>,
    /// Must be `"2.0"` when present.
    jsonrpc: Option<String>,
}

/// JSON-RPC response.
#[derive(Debug, Serialize)]
struct Response {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<Value>,
    /// JSON-RPC version. Always `"2.0"` for a valid response.
    jsonrpc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<RpcError>,
}

#[derive(Debug, Serialize)]
struct RpcError {
    code: i32,
    message: String,
}

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut stdout = stdout.lock();

    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }

        let req: Request = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(e) => {
                let resp = Response {
                    id: None,
                    jsonrpc: "2.0".to_string(),
                    result: None,
                    error: Some(RpcError {
                        code: -32700,
                        message: format!("Parse error: {e}"),
                    }),
                };
                let _ = writeln!(stdout, "{}", serde_json::to_string(&resp).unwrap());
                let _ = stdout.flush();
                continue;
            }
        };

        if let Some(resp) = handle_request(&req) {
            let _ = writeln!(stdout, "{}", serde_json::to_string(&resp).unwrap());
            let _ = stdout.flush();
        }
    }
}

/// A successful MCP `tools/call` result carrying one text block.
fn tool_text(id: Option<Value>, text: impl Into<String>) -> Response {
    ok(
        id,
        serde_json::json!({
            "content": [{ "type": "text", "text": text.into() }],
            "isError": false,
        }),
    )
}

/// A failed MCP `tools/call` result (reported in-band, not as a JSON-RPC error).
fn tool_error(id: Option<Value>, message: impl Into<String>) -> Response {
    ok(
        id,
        serde_json::json!({
            "content": [{ "type": "text", "text": message.into() }],
            "isError": true,
        }),
    )
}

fn handle_request(req: &Request) -> Option<Response> {
    // Validate jsonrpc version.
    if let Some(ver) = &req.jsonrpc
        && ver != "2.0"
    {
        return Some(Response {
            id: req.id.clone(),
            jsonrpc: "2.0".to_string(),
            result: None,
            error: Some(RpcError {
                code: -32600,
                message: format!("Invalid jsonrpc version: {ver}"),
            }),
        });
    }
    // Notifications: no id → no response.
    req.id.as_ref()?;
    Some(match req.method.as_str() {
        "initialize" => Response {
            id: req.id.clone(),
            jsonrpc: "2.0".to_string(),
            result: Some(serde_json::json!({
                "protocolVersion": "2025-03-26",
                "serverInfo": {
                    "name": "npp-mcp",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "capabilities": {
                    "tools": { "listChanged": false },
                },
            })),
            error: None,
        },
        "tools/list" => Response {
            id: req.id.clone(),
            jsonrpc: "2.0".to_string(),
            result: Some(serde_json::json!({ "tools": tool_definitions() })),
            error: None,
        },
        "tools/call" => {
            let name = req
                .params
                .as_ref()
                .and_then(|p| p.get("name"))
                .and_then(|n| n.as_str())
                .unwrap_or("");
            let args = req
                .params
                .as_ref()
                .and_then(|p| p.get("arguments"))
                .cloned()
                .unwrap_or(Value::Null);
            match name {
                "read_file" => call_read_file(req.id.clone(), &args),
                "write_file" => call_write_file(req.id.clone(), &args),
                "edit" => call_edit(req.id.clone(), &args),
                "replace_string" => call_replace_string(req.id.clone(), &args),
                "replace_lines" => call_replace_lines(req.id.clone(), &args),
                "replace_range" => call_replace_range(req.id.clone(), &args),
                "insert_at" => call_insert_at(req.id.clone(), &args),
                "search" => call_search(req.id.clone(), &args),
                "list_dir" => call_list_dir(req.id.clone(), &args),
                "open_file" => call_open_file(req.id.clone(), &args),
                other => tool_error(req.id.clone(), format!("Unknown tool: {other}")),
            }
        }
        other => Response {
            id: req.id.clone(),
            jsonrpc: "2.0".to_string(),
            result: None,
            error: Some(RpcError {
                code: -32601,
                message: format!("Unknown method: {other}"),
            }),
        },
    })
}

/// The tool catalog advertised to clients.
fn tool_definitions() -> Value {
    // Read-only tools (mcpproxy routes these to `call_tool_read`).
    let read_only = serde_json::json!({ "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false });
    // Tools that modify a file in place (not destructive: the change is a
    // normal edit the user can undo).
    let writer = serde_json::json!({ "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false });
    // `write_file` overwrites the whole file.
    let overwrite = serde_json::json!({ "readOnlyHint": false, "destructiveHint": true, "openWorldHint": false });
    serde_json::json!([
        {
            "name": "read_file",
            "description": "Read a file as UTF-8 text. Set line_numbers=true to prefix each line with its 1-based number.",
            "annotations": read_only,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "line_numbers": { "type": "boolean" }
                },
                "required": ["path"]
            }
        },
        {
            "name": "write_file",
            "description": "Overwrite a file with the given text (UTF-8).",
            "annotations": overwrite,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "text": { "type": "string" }
                },
                "required": ["path", "text"]
            }
        },
        {
            "name": "edit",
            "description": "Edit the contents of a file by finding and replacing exact text. When editing text from read_file output with line_numbers=true, preserve the exact indentation (tabs or spaces) and omit the line-number prefix and its tab (such as `1: ` or `     1\t`). Never include the prefix in oldString or newString. Write line breaks as \\n; the file's existing CRLF or LF line endings are matched and preserved. To change line endings themselves, make oldString and newString differ only in \\r; that edit applies to the exact bytes. If there is no exact match, the edit retries while ignoring typographic quote, dash, and space variants, then trailing whitespace on each line. The edit fails if oldString is not found. By default, oldString must identify a UNIQUE location. Multiple matches FAIL unless replaceAll is true. Add more surrounding context to disambiguate, or set replaceAll to true to replace every occurrence.",
            "annotations": writer,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "File to edit" },
                    "oldString": { "type": "string", "description": "Exact text to find and replace" },
                    "newString": { "type": "string", "description": "Text to replace oldString with (must differ from oldString)" },
                    "replaceAll": {
                        "type": "boolean",
                        "description": "Whether to replace every occurrence of oldString. When false, oldString must match exactly once. Defaults to false."
                    }
                },
                "required": ["path", "oldString", "newString"]
            }
        },
        {
            "name": "replace_string",
            "description": "Replace every exact occurrence of `old` with `new`. No regex, no escaping. Returns the number of replacements.",
            "annotations": writer,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "old": { "type": "string" },
                    "new": { "type": "string" },
                    "count": { "type": "integer", "description": "Max replacements (default: all)" }
                },
                "required": ["path", "old", "new"]
            }
        },
        {
            "name": "replace_lines",
            "description": "Replace lines start_line..=end_line (1-based, inclusive) with `text`.",
            "annotations": writer,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "start_line": { "type": "integer" },
                    "end_line": { "type": "integer" },
                    "text": { "type": "string" }
                },
                "required": ["path", "start_line", "end_line", "text"]
            }
        },
        {
            "name": "replace_range",
            "description": "Replace the character range [start, end) (0-based character offsets) with `text`.",
            "annotations": writer,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "start": { "type": "integer" },
                    "end": { "type": "integer" },
                    "text": { "type": "string" }
                },
                "required": ["path", "start", "end", "text"]
            }
        },
        {
            "name": "insert_at",
            "description": "Insert `text` at line/column (line is 1-based, column is 0-based).",
            "annotations": writer,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "line": { "type": "integer" },
                    "column": { "type": "integer" },
                    "text": { "type": "string" }
                },
                "required": ["path", "line", "column", "text"]
            }
        },
        {
            "name": "search",
            "description": "Find `query` in a file. regex=true treats it as a regex. Returns matches as line:column: text.",
            "annotations": read_only,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "query": { "type": "string" },
                    "regex": { "type": "boolean" }
                },
                "required": ["path", "query"]
            }
        },
        {
            "name": "list_dir",
            "description": "List directory entries (name, is_dir, size).",
            "annotations": read_only,
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"]
            }
        },
        {
            "name": "open_file",
            "description": "Open a file in the running GUI editor via IPC.",
            "annotations": writer,
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"]
            }
        }
    ])
}

// ---- argument helpers ----

fn arg_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| format!("missing string argument '{key}'"))
}

fn arg_usize(args: &Value, key: &str) -> Result<usize, String> {
    args.get(key)
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .ok_or_else(|| format!("missing integer argument '{key}'"))
}

fn arg_bool(args: &Value, key: &str) -> bool {
    args.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}

fn read_text(path: &str) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("read {path} failed: {e}"))
}

/// Convert a 0-based character offset to a `(line, column)` pair (both 0-based).
#[cfg(test)]
fn offset_to_line_col(text: &str, offset: usize) -> (usize, usize) {
    let mut line = 0usize;
    let mut col = 0usize;
    for (i, c) in text.chars().enumerate() {
        if i == offset {
            return (line, col);
        }
        if c == '\n' {
            line += 1;
            col = 0;
        } else {
            col += 1;
        }
    }
    (line, col)
}

// ---- tool implementations ----

fn call_read_file(id: Option<Value>, args: &Value) -> Response {
    let path = match arg_str(args, "path") {
        Ok(p) => p,
        Err(e) => return tool_error(id, e),
    };
    let text = match read_text(&path) {
        Ok(t) => t,
        Err(e) => return tool_error(id, e),
    };
    if arg_bool(args, "line_numbers") {
        let mut out = String::new();
        let mut line_no = 1usize;
        for segment in text.split_inclusive('\n') {
            let line = segment.strip_suffix('\n').unwrap_or(segment);
            let line = line.strip_suffix('\r').unwrap_or(line);
            out.push_str(&format!("{:>6}\t{}\n", line_no, line));
            line_no += 1;
        }
        if text.is_empty() || text.ends_with('\n') {
            out.push_str(&format!("{:>6}\t\n", line_no));
        }
        tool_text(id, out)
    } else {
        tool_text(id, text)
    }
}

fn call_write_file(id: Option<Value>, args: &Value) -> Response {
    let path = match arg_str(args, "path") {
        Ok(p) => p,
        Err(e) => return tool_error(id, e),
    };
    let text = match arg_str(args, "text") {
        Ok(t) => t,
        Err(e) => return tool_error(id, e),
    };
    match npp_core::atomic::atomic_write(std::path::Path::new(&path), text.as_bytes()) {
        Ok(()) => tool_text(id, format!("Wrote {} bytes to {path}", text.len())),
        Err(e) => tool_error(id, format!("write {path} failed: {e}")),
    }
}

fn call_edit(id: Option<Value>, args: &Value) -> Response {
    let path = match arg_str(args, "path") {
        Ok(p) => p,
        Err(e) => return tool_error(id, e),
    };
    let old_string = match arg_str(args, "oldString") {
        Ok(t) => t,
        Err(e) => return tool_error(id, e),
    };
    let new_string = match arg_str(args, "newString") {
        Ok(t) => t,
        Err(e) => return tool_error(id, e),
    };
    let replace_all = arg_bool(args, "replaceAll");
    if Path::new(&path).is_dir() {
        return tool_error(id, format!("Path is a directory, not a file: {path}"));
    }
    let source = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return tool_error(id, format!("File not found: {path}"));
        }
        Err(error) => {
            return tool_error(id, format!("Unable to edit {path}: {error}"));
        }
    };
    let output = match edit::edit_text(&source, &path, &old_string, &new_string, replace_all) {
        Ok(output) => output,
        Err(message) => return tool_error(id, message),
    };
    match npp_core::atomic::atomic_write(Path::new(&path), output.text.as_bytes()) {
        Ok(()) => {
            let suffix = if output.replacements == 1 { "" } else { "s" };
            tool_text(
                id,
                format!(
                    "Edited {path} ({} replacement{suffix})",
                    output.replacements
                ),
            )
        }
        Err(error) => tool_error(id, format!("write {path} failed: {error}")),
    }
}

fn call_replace_string(id: Option<Value>, args: &Value) -> Response {
    let path = match arg_str(args, "path") {
        Ok(p) => p,
        Err(e) => return tool_error(id, e),
    };
    let old = match arg_str(args, "old") {
        Ok(t) => t,
        Err(e) => return tool_error(id, e),
    };
    let new = match arg_str(args, "new") {
        Ok(t) => t,
        Err(e) => return tool_error(id, e),
    };
    if old.is_empty() {
        return tool_error(id, "'old' must not be empty");
    }
    let text = match read_text(&path) {
        Ok(t) => t,
        Err(e) => return tool_error(id, e),
    };
    let limit = match args.get("count") {
        None | Some(Value::Null) => usize::MAX,
        Some(v) => match v.as_u64() {
            Some(n) => n as usize,
            None => return tool_error(id, "'count' must be a non-negative integer"),
        },
    };
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    let mut count = 0usize;
    while count < limit {
        match rest.find(&old) {
            Some(pos) => {
                out.push_str(&rest[..pos]);
                out.push_str(&new);
                rest = &rest[pos + old.len()..];
                count += 1;
            }
            None => break,
        }
    }
    out.push_str(rest);
    if count == 0 {
        return tool_text(id, "No matches; file unchanged");
    }
    match npp_core::atomic::atomic_write(std::path::Path::new(&path), out.as_bytes()) {
        Ok(()) => tool_text(id, format!("Replaced {count} occurrence(s) in {path}")),
        Err(e) => tool_error(id, format!("write {path} failed: {e}")),
    }
}

/// Split `content` into lines that keep their terminators, including the
/// trailing empty line after a final newline.
fn split_lines_keep(content: &str) -> Vec<&str> {
    if content.is_empty() {
        return vec![""];
    }
    let mut lines: Vec<&str> = content.split_inclusive('\n').collect();
    if content.ends_with('\n') {
        lines.push("");
    }
    lines
}

/// Split one line into `(body, line_ending)` where ending is `\r\n`, `\n` or `""`.
fn split_line_ending(raw: &str) -> (&str, &str) {
    if let Some(body) = raw.strip_suffix("\r\n") {
        (body, "\r\n")
    } else if let Some(body) = raw.strip_suffix('\n') {
        (body, "\n")
    } else {
        (raw, "")
    }
}

fn call_replace_lines(id: Option<Value>, args: &Value) -> Response {
    let path = match arg_str(args, "path") {
        Ok(p) => p,
        Err(e) => return tool_error(id, e),
    };
    let start = match arg_usize(args, "start_line") {
        Ok(n) => n,
        Err(e) => return tool_error(id, e),
    };
    let end = match arg_usize(args, "end_line") {
        Ok(n) => n,
        Err(e) => return tool_error(id, e),
    };
    let text = match arg_str(args, "text") {
        Ok(t) => t,
        Err(e) => return tool_error(id, e),
    };
    if start == 0 || end < start {
        return tool_error(id, "require 1 <= start_line <= end_line");
    }
    let content = match read_text(&path) {
        Ok(t) => t,
        Err(e) => return tool_error(id, e),
    };
    let lines: Vec<&str> = split_lines_keep(&content);
    if start > lines.len() {
        return tool_error(
            id,
            format!("start_line {start} beyond EOF ({} lines)", lines.len()),
        );
    }
    let end = end.min(lines.len());
    let mut out = String::new();
    for line in &lines[..start - 1] {
        out.push_str(line);
    }
    out.push_str(&text);
    if !text.ends_with('\n') && end < lines.len() {
        // Preserve the original line ending of the replaced range.
        let ending = if end > start - 1 {
            let (_, e) = split_line_ending(lines[end - 1]);
            e
        } else {
            ""
        };
        if ending.is_empty() {
            out.push('\n');
        } else {
            out.push_str(ending);
        }
    }
    for line in &lines[end..] {
        out.push_str(line);
    }
    match npp_core::atomic::atomic_write(std::path::Path::new(&path), out.as_bytes()) {
        Ok(()) => tool_text(id, format!("Replaced lines {start}..={end} in {path}")),
        Err(e) => tool_error(id, format!("write {path} failed: {e}")),
    }
}

fn call_replace_range(id: Option<Value>, args: &Value) -> Response {
    let path = match arg_str(args, "path") {
        Ok(p) => p,
        Err(e) => return tool_error(id, e),
    };
    let start = match arg_usize(args, "start") {
        Ok(n) => n,
        Err(e) => return tool_error(id, e),
    };
    let end = match arg_usize(args, "end") {
        Ok(n) => n,
        Err(e) => return tool_error(id, e),
    };
    let text = match arg_str(args, "text") {
        Ok(t) => t,
        Err(e) => return tool_error(id, e),
    };
    let content = match read_text(&path) {
        Ok(t) => t,
        Err(e) => return tool_error(id, e),
    };
    let chars: Vec<char> = content.chars().collect();
    if end > chars.len() || start > end {
        return tool_error(
            id,
            format!("invalid range {start}..{end} (len {})", chars.len()),
        );
    }
    let mut out: String = chars[..start].iter().collect();
    out.push_str(&text);
    out.extend(chars[end..].iter());
    match npp_core::atomic::atomic_write(std::path::Path::new(&path), out.as_bytes()) {
        Ok(()) => tool_text(id, format!("Replaced chars {start}..{end} in {path}")),
        Err(e) => tool_error(id, format!("write {path} failed: {e}")),
    }
}

fn call_insert_at(id: Option<Value>, args: &Value) -> Response {
    let path = match arg_str(args, "path") {
        Ok(p) => p,
        Err(e) => return tool_error(id, e),
    };
    let line = match arg_usize(args, "line") {
        Ok(n) => n,
        Err(e) => return tool_error(id, e),
    };
    let col = match arg_usize(args, "column") {
        Ok(n) => n,
        Err(e) => return tool_error(id, e),
    };
    let text = match arg_str(args, "text") {
        Ok(t) => t,
        Err(e) => return tool_error(id, e),
    };
    if line == 0 {
        return tool_error(id, "line is 1-based; use line >= 1");
    }
    let content = match read_text(&path) {
        Ok(t) => t,
        Err(e) => return tool_error(id, e),
    };
    let lines = split_lines_keep(&content);
    let total_lines = lines.len();
    if line > total_lines {
        return tool_error(id, format!("line {line} beyond EOF ({total_lines} lines)"));
    }
    let mut out = String::new();
    for (i, raw) in lines.iter().enumerate() {
        if i == line - 1 {
            let (body, ending) = split_line_ending(raw);
            let chars: Vec<char> = body.chars().collect();
            let c = col.min(chars.len());
            out.extend(chars[..c].iter());
            out.push_str(&text);
            out.extend(chars[c..].iter());
            out.push_str(ending);
        } else {
            out.push_str(raw);
        }
    }
    match npp_core::atomic::atomic_write(std::path::Path::new(&path), out.as_bytes()) {
        Ok(()) => tool_text(id, format!("Inserted at {line}:{col} in {path}")),
        Err(e) => tool_error(id, format!("write {path} failed: {e}")),
    }
}

fn call_search(id: Option<Value>, args: &Value) -> Response {
    let path = match arg_str(args, "path") {
        Ok(p) => p,
        Err(e) => return tool_error(id, e),
    };
    let query = match arg_str(args, "query") {
        Ok(t) => t,
        Err(e) => return tool_error(id, e),
    };
    if query.is_empty() {
        return tool_error(id, "query must not be empty");
    }
    let use_regex = arg_bool(args, "regex");
    let content = match read_text(&path) {
        Ok(t) => t,
        Err(e) => return tool_error(id, e),
    };

    let mut out = String::new();
    let mut count = 0usize;
    if use_regex {
        let re = match regex::Regex::new(&query) {
            Ok(r) => r,
            Err(e) => return tool_error(id, format!("invalid regex: {e}")),
        };
        for (i, line) in content.lines().enumerate() {
            for m in re.find_iter(line) {
                count += 1;
                let col = line[..m.start()].chars().count() + 1;
                out.push_str(&format!("{}:{}: {}\n", i + 1, col, line));
            }
        }
    } else {
        for (i, line) in content.lines().enumerate() {
            let mut from = 0usize;
            while let Some(pos) = line[from..].find(&query) {
                let at = from + pos;
                count += 1;
                let col = line[..at].chars().count() + 1;
                out.push_str(&format!("{}:{}: {}\n", i + 1, col, line));
                from = at + query.len().max(1);
            }
        }
    }
    if count == 0 {
        tool_text(id, "No matches")
    } else {
        tool_text(id, format!("{count} match(es):\n{out}"))
    }
}

fn call_list_dir(id: Option<Value>, args: &Value) -> Response {
    let path = match arg_str(args, "path") {
        Ok(p) => p,
        Err(e) => return tool_error(id, e),
    };
    let entries = match fs::read_dir(&path) {
        Ok(e) => e,
        Err(e) => return tool_error(id, format!("read_dir {path} failed: {e}")),
    };
    let mut rows: Vec<(bool, u64, String)> = Vec::new();
    for entry in entries.flatten() {
        let p: PathBuf = entry.path();
        let is_dir = p.is_dir();
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        rows.push((is_dir, size, name));
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
    let mut out = String::new();
    for (is_dir, size, name) in rows {
        if is_dir {
            out.push_str(&format!("[dir]  {name}\n"));
        } else {
            out.push_str(&format!("{size:>10}  {name}\n"));
        }
    }
    tool_text(id, out)
}

fn call_open_file(id: Option<Value>, args: &Value) -> Response {
    let path = match arg_str(args, "path") {
        Ok(p) => p,
        Err(e) => return tool_error(id, e),
    };
    let config_dir = npp_core::Config::config_dir();
    let abs = std::path::absolute(Path::new(&path)).unwrap_or_else(|_| PathBuf::from(&path));
    if npp_core::ipc::try_send_files(&config_dir, &[abs]) {
        tool_text(id, format!("Opened {path} in the running editor"))
    } else {
        tool_error(
            id,
            "No running editor instance found (start notepadpp-rs first)",
        )
    }
}

fn ok(id: Option<Value>, result: Value) -> Response {
    Response {
        id,
        jsonrpc: "2.0".to_string(),
        result: Some(result),
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_to_line_col_basic() {
        let text = "ab\ncde\n";
        assert_eq!(offset_to_line_col(text, 0), (0, 0));
        assert_eq!(offset_to_line_col(text, 2), (0, 2));
        assert_eq!(offset_to_line_col(text, 3), (1, 0));
        // Offset 6 is the position just before the trailing newline.
        assert_eq!(offset_to_line_col(text, 6), (1, 3));
        // One past the end is the start of the next (empty) line.
        assert_eq!(offset_to_line_col(text, 7), (2, 0));
    }

    #[test]
    fn edit_tool_requires_unique_match_and_supports_replace_all() {
        let dir = std::env::temp_dir().join(format!("npp-mcp-edit-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("f.txt");
        fs::write(&path, "a b a\r\n").unwrap();
        let args = serde_json::json!({
            "path": path.to_str().unwrap(),
            "oldString": "a",
            "newString": "x"
        });
        let resp = call_edit(Some(serde_json::json!(1)), &args);
        let text = resp.result.as_ref().unwrap()["content"][0]["text"]
            .as_str()
            .unwrap();
        assert!(text.contains("Found 2 matches"), "{text}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "a b a\r\n");
        let args = serde_json::json!({
            "path": path.to_str().unwrap(),
            "oldString": "a",
            "newString": "x",
            "replaceAll": true
        });
        let resp = call_edit(Some(serde_json::json!(1)), &args);
        let text = resp.result.as_ref().unwrap()["content"][0]["text"]
            .as_str()
            .unwrap();
        assert!(text.contains("2 replacements"), "{text}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "x b x\r\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn edit_tool_preserves_crlf_and_matches_typographic_variants() {
        let dir = std::env::temp_dir().join(format!("npp-mcp-edit2-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("f.txt");
        fs::write(&path, "say \u{201C}hello\u{201D}\r\nnext\r\n").unwrap();
        let args = serde_json::json!({
            "path": path.to_str().unwrap(),
            "oldString": "\"hello\"\nnext",
            "newString": "\"world\"\nNEXT"
        });
        let resp = call_edit(Some(serde_json::json!(1)), &args);
        let text = resp.result.as_ref().unwrap()["content"][0]["text"]
            .as_str()
            .unwrap();
        assert!(text.contains("1 replacement"), "{text}");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "say \"world\"\r\nNEXT\r\n"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_string_handles_backticks_and_quotes() {
        // The exact characters that break shell/Python heredocs.
        let dir = std::env::temp_dir().join(format!("npp-mcp-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("f.txt");
        fs::write(&path, "let x = '`';").unwrap();
        let args = serde_json::json!({
            "path": path.to_str().unwrap(),
            "old": "'`'",
            "new": "\"backtick\""
        });
        let resp = call_replace_string(Some(serde_json::json!(1)), &args);
        assert!(resp.result.is_some());
        assert_eq!(fs::read_to_string(&path).unwrap(), "let x = \"backtick\";");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_lines_is_one_based_inclusive() {
        let dir = std::env::temp_dir().join(format!("npp-mcp2-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("f.txt");
        fs::write(&path, "a\nb\nc\nd\n").unwrap();
        let args = serde_json::json!({
            "path": path.to_str().unwrap(),
            "start_line": 2,
            "end_line": 3,
            "text": "B\nC\n"
        });
        let _ = call_replace_lines(Some(serde_json::json!(1)), &args);
        assert_eq!(fs::read_to_string(&path).unwrap(), "a\nB\nC\nd\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_range_uses_char_offsets() {
        let dir = std::env::temp_dir().join(format!("npp-mcp3-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("f.txt");
        fs::write(&path, "hello world").unwrap();
        let args = serde_json::json!({
            "path": path.to_str().unwrap(),
            "start": 6,
            "end": 11,
            "text": "rust"
        });
        let _ = call_replace_range(Some(serde_json::json!(1)), &args);
        assert_eq!(fs::read_to_string(&path).unwrap(), "hello rust");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn insert_at_beyond_eof_is_an_error() {
        let dir = std::env::temp_dir().join(format!("npp-mcp4-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("f.txt");
        fs::write(&path, "a\nb\n").unwrap();
        let args = serde_json::json!({
            "path": path.to_str().unwrap(),
            "line": 5,
            "column": 0,
            "text": "X"
        });
        let resp = call_insert_at(Some(serde_json::json!(1)), &args);
        // isError=true is reported in-band as content text; assert error flag.
        let is_error = resp
            .result
            .as_ref()
            .and_then(|r| r.get("isError"))
            .and_then(|b| b.as_bool())
            .unwrap_or(false);
        assert!(is_error, "line beyond EOF should fail");
        assert_eq!(fs::read_to_string(&path).unwrap(), "a\nb\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn insert_at_empty_and_trailing_newline_line() {
        let dir = std::env::temp_dir().join(format!("npp-mcp6-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let empty = dir.join("empty.txt");
        fs::write(&empty, "").unwrap();
        let args = serde_json::json!({
            "path": empty.to_str().unwrap(), "line": 1, "column": 0, "text": "x"
        });
        let _ = call_insert_at(Some(serde_json::json!(1)), &args);
        assert_eq!(fs::read_to_string(&empty).unwrap(), "x");
        let file = dir.join("a.txt");
        fs::write(&file, "a\n").unwrap();
        let args = serde_json::json!({
            "path": file.to_str().unwrap(), "line": 2, "column": 0, "text": "b"
        });
        let _ = call_insert_at(Some(serde_json::json!(1)), &args);
        assert_eq!(fs::read_to_string(&file).unwrap(), "a\nb");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_lines_preserves_trailing_newline_and_crlf() {
        let dir = std::env::temp_dir().join(format!("npp-mcp7-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("f.txt");
        fs::write(&path, "a\nb\n").unwrap();
        let args = serde_json::json!({
            "path": path.to_str().unwrap(), "start_line": 2, "end_line": 2, "text": "B"
        });
        let _ = call_replace_lines(Some(serde_json::json!(1)), &args);
        assert_eq!(fs::read_to_string(&path).unwrap(), "a\nB\n");
        fs::write(&path, "a\r\nb\r\n").unwrap();
        let args = serde_json::json!({
            "path": path.to_str().unwrap(), "start_line": 1, "end_line": 1, "text": "A"
        });
        let _ = call_replace_lines(Some(serde_json::json!(1)), &args);
        assert_eq!(fs::read_to_string(&path).unwrap(), "A\r\nb\r\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_reports_char_columns() {
        let dir = std::env::temp_dir().join(format!("npp-mcp5-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("f.txt");
        // "日本語hello" : 'h' is char column 4 (byte offset 9).
        fs::write(&path, "日本語hello\n").unwrap();
        let args = serde_json::json!({
            "path": path.to_str().unwrap(),
            "query": "hello"
        });
        let resp = call_search(Some(serde_json::json!(1)), &args);
        let text = resp.result.as_ref().unwrap()["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(text.contains("1:4:"), "expected char column 4, got: {text}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tools_list_has_editing_tools() {
        let defs = tool_definitions();
        let names: Vec<&str> = defs
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t.get("name").and_then(|n| n.as_str()))
            .collect();
        for expected in [
            "read_file",
            "write_file",
            "edit",
            "replace_string",
            "replace_lines",
            "replace_range",
            "insert_at",
            "search",
            "list_dir",
        ] {
            assert!(names.contains(&expected), "missing {expected}");
        }
    }
}
