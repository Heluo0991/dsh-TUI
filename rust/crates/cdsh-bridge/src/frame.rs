//! Newline-delimited JSON-RPC 2.0 frames — the same wire convention the
//! official `dsh-sdk-jsonrpc-server` uses: `{id, method, params}` requests,
//! `{id, result|error}` responses, `{method, params}` notifications. One JSON
//! value per line; malformed lines are ignored (never fatal).

use serde::Deserialize;
use serde_json::{json, Map, Value};

/// A decoded wire frame.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    /// `{id, method, params?}` — a call expecting a response.
    Request {
        id: u64,
        method: String,
        params: Value,
    },
    /// `{id, result}` or `{id, error}` — a response to a prior request.
    Response {
        id: u64,
        result: Option<Value>,
        error: Option<RpcError>,
    },
    /// `{method, params?}` — a one-way message.
    Notification { method: String, params: Value },
}

/// The `error` object of a JSON-RPC error response.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RpcError {
    #[serde(default)]
    pub code: Option<i64>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub data: Value,
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (&self.code, &self.message) {
            (Some(c), Some(m)) => write!(f, "rpc error {c}: {m}"),
            (None, Some(m)) => write!(f, "rpc error: {m}"),
            _ => write!(f, "rpc error"),
        }
    }
}

impl std::error::Error for RpcError {}

#[derive(Deserialize)]
struct WireFrame {
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    params: Value,
    #[serde(default)]
    result: Option<Value>,
    #[serde(default)]
    error: Option<RpcError>,
}

/// Parse one line. Returns `None` for empty/malformed/non-frame lines —
/// the bridge loop skips them like the official transport does.
pub fn decode(line: &str) -> Option<Frame> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let wire: WireFrame = serde_json::from_str(trimmed).ok()?;
    match (wire.id, wire.method) {
        (Some(id), Some(method)) => Some(Frame::Request {
            id,
            method,
            params: wire.params,
        }),
        (Some(id), None) => Some(Frame::Response {
            id,
            result: wire.result,
            error: wire.error,
        }),
        (None, Some(method)) => Some(Frame::Notification {
            method,
            params: wire.params,
        }),
        (None, None) => None,
    }
}

/// Serialize one frame to a single line (no trailing newline).
pub fn encode(frame: &Frame) -> String {
    let mut obj = Map::new();
    obj.insert("jsonrpc".into(), json!("2.0"));
    match frame {
        Frame::Request { id, method, params } => {
            obj.insert("id".into(), json!(id));
            obj.insert("method".into(), json!(method));
            if !params.is_null() {
                obj.insert("params".into(), params.clone());
            }
        }
        Frame::Response { id, result, error } => {
            obj.insert("id".into(), json!(id));
            if let Some(err) = error {
                let mut e = Map::new();
                if let Some(code) = err.code {
                    e.insert("code".into(), json!(code));
                }
                e.insert(
                    "message".into(),
                    json!(err.message.clone().unwrap_or_default()),
                );
                if !err.data.is_null() {
                    e.insert("data".into(), err.data.clone());
                }
                obj.insert("error".into(), Value::Object(e));
            } else {
                obj.insert("result".into(), result.clone().unwrap_or(Value::Null));
            }
        }
        Frame::Notification { method, params } => {
            obj.insert("method".into(), json!(method));
            if !params.is_null() {
                obj.insert("params".into(), params.clone());
            }
        }
    }
    Value::Object(obj).to_string()
}
