//! MCP-over-stdio server for notepadpp-rs.
//!
//! Implements the Model Context Protocol (MCP) over stdin/stdout.
//! Tools expose editor file operations to AI agents.
//!
//! # Protocol
//! Each line on stdin is a JSON-RPC request. The server responds on stdout
//! with a JSON-RPC response.

use std::io::{self, BufRead, Write};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// JSON-RPC request.
#[derive(Debug, Deserialize)]
struct Request {
    id: u64,
    method: String,
    params: Option<Value>,
}

/// JSON-RPC response.
#[derive(Debug, Serialize)]
struct Response {
    id: u64,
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

    // Announce server capabilities via initialize result.
    // (Simplified — real MCP uses a multi-step handshake.)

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
                    id: 0,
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

        let resp = handle_request(&req);
        let _ = writeln!(stdout, "{}", serde_json::to_string(&resp).unwrap());
        let _ = stdout.flush();
    }
}

fn handle_request(req: &Request) -> Response {
    match req.method.as_str() {
        "initialize" => Response {
            id: req.id,
            result: Some(serde_json::json!({
                "protocolVersion": "2025-03-26",
                "serverInfo": {
                    "name": "npp-mcp",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "capabilities": {
                    "tools": {
                        "listChanged": false,
                    },
                    "resources": {},
                },
            })),
            error: None,
        },
        "tools/list" => Response {
            id: req.id,
            result: Some(serde_json::json!({
                "tools": [
                    {
                        "name": "open_file",
                        "description": "Open a file in the editor",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "path": {
                                    "type": "string",
                                    "description": "Absolute path to the file"
                                }
                            },
                            "required": ["path"]
                        }
                    },
                    {
                        "name": "get_text",
                        "description": "Get the full text of the active document",
                        "inputSchema": {
                            "type": "object",
                            "properties": {}
                        }
                    },
                    {
                        "name": "get_cursor",
                        "description": "Get the current cursor position (line, column)",
                        "inputSchema": {
                            "type": "object",
                            "properties": {}
                        }
                    },
                    {
                        "name": "search",
                        "description": "Search for text in the active document",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "query": {
                                    "type": "string",
                                    "description": "Text to search for"
                                }
                            },
                            "required": ["query"]
                        }
                    },
                    {
                        "name": "replace",
                        "description": "Replace text in the active document",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "start": { "type": "integer" },
                                "end": { "type": "integer" },
                                "text": { "type": "string" }
                            },
                            "required": ["start", "end", "text"]
                        }
                    }
                ]
            })),
            error: None,
        },
        "tools/call" => {
            let tool_name = req
                .params
                .as_ref()
                .and_then(|p| p.get("name"))
                .and_then(|n| n.as_str())
                .unwrap_or("");
            let _arguments = req
                .params
                .as_ref()
                .and_then(|p| p.get("arguments"));

            match tool_name {
                "open_file" => {
                    let path = _arguments
                        .and_then(|a| a.get("path"))
                        .and_then(|p| p.as_str())
                        .unwrap_or("");
                    // Open the file via IPC to the running instance.
                    let config_dir = npp_core::Config::config_dir();
                    let sent = npp_core::ipc::try_send_files(
                        &config_dir,
                        &[std::path::PathBuf::from(path)],
                    );
                    if sent {
                        ok(req.id, serde_json::json!({ "status": "opened" }))
                    } else {
                        err(req.id, -1, "No running editor instance found")
                    }
                }
                _ => err(req.id, -32601, format!("Unknown tool: {tool_name}")),
            }
        }
        _ => Response {
            id: req.id,
            result: None,
            error: Some(RpcError {
                code: -32601,
                message: format!("Unknown method: {}", req.method),
            }),
        },
    }
}

fn ok(id: u64, result: Value) -> Response {
    Response {
        id,
        result: Some(result),
        error: None,
    }
}

fn err(id: u64, code: i32, message: impl Into<String>) -> Response {
    Response {
        id,
        result: None,
        error: Some(RpcError {
            code,
            message: message.into(),
        }),
    }
}