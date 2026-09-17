//! Session projection: folds `session/event` records (durable DSH log — the
//! transcript source of truth) and transient `stream/frame` deltas into the
//! transcript item list the view renders.
//!
//! This is an *independent* projection — it does not consume the Node-side
//! channel's row model, only raw events. Unknown event types are skipped
//! (the `ignorable` envelope flag governs replayers, not renderers).

use cdsh_bridge::{SessionEvent, StreamFrame};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};

/// One transcript row. Items are immutable once settled; only the streaming
/// tail mutates in place.
#[derive(Debug)]
pub enum Item {
    /// A human prompt (`user/message` with `source.kind == "user"`).
    User { text: String },
    /// Injected/plugin context on the model surface.
    Context { label: String, text: String },
    /// Assistant output (visible text blocks).
    Assistant { text: String, streaming: bool },
    /// Reasoning/thinking output.
    Reasoning { text: String, streaming: bool },
    /// One tool invocation card, paired to its result by `call_id`.
    Tool {
        call_id: String,
        name: String,
        args: String,
        status: ToolStatus,
        result: String,
        error: Option<String>,
        started_ms: u64,
        duration_ms: Option<u64>,
        /// The producing tool's `presentCall` render intent (bridge `view`).
        call_view: Option<Value>,
        /// Its `presentResult` render intent — wins over `call_view` once set.
        result_view: Option<Value>,
    },
    /// An interruption marker (turn ended aborted).
    Interrupt,
    /// A local report block (`/status`, question summaries, errors…).
    Local {
        title: String,
        lines: Vec<String>,
        accent: Accent,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    Running,
    Ok,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accent {
    Plain,
    Warn,
    Error,
}

/// The live streaming assembly: one transient `agent/assistant-stream`
/// attempt's blocks keyed by block index.
#[derive(Debug, Default)]
struct StreamAssembly {
    /// `index → (kind, text)`; kinds: text / reasoning.
    blocks: HashMap<u64, (BlockKind, String)>,
    order: Vec<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    Text,
    Reasoning,
    Other,
}

/// The transcript model: bounded deque of items plus pairing indexes.
pub struct Projection {
    pub items: VecDeque<Item>,
    /// `callId → items index` for open tool calls.
    open_tools: HashMap<String, usize>,
    /// Item index of the in-flight streaming assistant/reasoning rows.
    stream_text_item: Option<usize>,
    stream_reason_item: Option<usize>,
    /// Live stream blocks of the current attempt.
    stream: StreamAssembly,
    /// Monotonic item id (for stable keys in the view).
    next_id: u64,
    /// Bounded transcript: drop oldest settled items past this cap.
    cap: usize,
    /// Session currently projected (reset boundaries).
    pub session_id: String,
    /// Whether a turn is open (drives the working indicator).
    pub working: bool,
    /// Highest seq forwarded for the current session (live dedupe).
    pub last_seq: u64,
    /// Accumulated token totals (input/output) for the footer.
    pub tokens: (u64, u64),
}

impl Projection {
    pub fn new() -> Self {
        Self {
            items: VecDeque::new(),
            open_tools: HashMap::new(),
            stream_text_item: None,
            stream_reason_item: None,
            stream: StreamAssembly::default(),
            next_id: 0,
            cap: 2000,
            session_id: String::new(),
            working: false,
            last_seq: 0,
            tokens: (0, 0),
        }
    }

    /// Start a fresh projection (session reset / resume / new / rewind).
    pub fn reset(&mut self, session_id: &str) {
        self.items.clear();
        self.open_tools.clear();
        self.stream_text_item = None;
        self.stream_reason_item = None;
        self.stream = StreamAssembly::default();
        self.session_id = session_id.to_string();
        self.working = false;
        self.last_seq = 0;
        self.tokens = (0, 0);
    }

    /// Fold one durable session event. `view` is the bridge-forwarded tool
    /// presentation (`tool/call` → `presentCall`, `tool/result` →
    /// `presentResult`). Returns true when the transcript visibly changed.
    pub fn apply(&mut self, event: &SessionEvent, view: Option<&Value>, replay: bool) -> bool {
        if event.seq > self.last_seq {
            self.last_seq = event.seq;
        }
        match event.kind.as_str() {
            "turn/start" => {
                self.working = true;
                true
            }
            "turn/end" => {
                self.working = false;
                self.settle_stream_items();
                let reason = event.data.get("reason").cloned().unwrap_or(Value::Null);
                match reason.get("kind").and_then(Value::as_str) {
                    Some("aborted") => {
                        self.push(Item::Interrupt);
                        true
                    }
                    Some("error") => {
                        let message = reason
                            .get("error")
                            .and_then(|e| e.get("message"))
                            .and_then(Value::as_str)
                            .unwrap_or("turn failed");
                        self.push(Item::Local {
                            title: String::new(),
                            lines: vec![format!("error: {message}")],
                            accent: Accent::Error,
                        });
                        true
                    }
                    _ => true,
                }
            }
            "user/message" => {
                let source = event
                    .data
                    .get("source")
                    .and_then(|s| s.get("kind"))
                    .and_then(Value::as_str);
                let text = content_text(event.data.get("content"));
                match source {
                    Some("user") => {
                        if text.is_empty() {
                            // An image-only or attachment-only message still
                            // gets a visible row.
                            self.push(Item::User {
                                text: "[attachment]".to_string(),
                            });
                        } else {
                            self.push(Item::User { text });
                        }
                    }
                    Some("plugin") => {
                        let label = event
                            .data
                            .get("source")
                            .and_then(|s| s.get("plugin"))
                            .and_then(Value::as_str)
                            .unwrap_or("context");
                        if !text.is_empty() {
                            self.push(Item::Context {
                                label: label.to_string(),
                                text,
                            });
                        }
                    }
                    _ => {}
                }
                true
            }
            "assistant/message" => {
                let content = event.data.get("message").and_then(|m| m.get("content"));
                let (text, reasoning) = content_split(content);
                // Usage accounting: `data.usage` rides the settled message.
                if let Some(usage) = event.data.get("usage") {
                    self.tokens.0 += usage
                        .get("inputTokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    self.tokens.1 += usage
                        .get("outputTokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                }
                let interrupted = event
                    .data
                    .get("interrupted")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if !reasoning.is_empty() {
                    match self.stream_reason_item {
                        Some(idx)
                            if matches!(self.items.get(idx), Some(Item::Reasoning { .. })) =>
                        {
                            if let Some(Item::Reasoning { text: t, streaming }) =
                                self.items.get_mut(idx)
                            {
                                *t = reasoning;
                                *streaming = false;
                            }
                        }
                        _ => self.push(Item::Reasoning {
                            text: reasoning,
                            streaming: false,
                        }),
                    }
                    self.stream_reason_item = None;
                }
                if !text.is_empty() {
                    match self.stream_text_item {
                        Some(idx)
                            if matches!(self.items.get(idx), Some(Item::Assistant { .. })) =>
                        {
                            if let Some(Item::Assistant { text: t, streaming }) =
                                self.items.get_mut(idx)
                            {
                                *t = text;
                                *streaming = false;
                            }
                        }
                        _ => self.push(Item::Assistant {
                            text,
                            streaming: false,
                        }),
                    }
                    self.stream_text_item = None;
                }
                self.stream = StreamAssembly::default();
                if interrupted {
                    self.push(Item::Interrupt);
                }
                true
            }
            "assistant/attempt" => {
                // A settled attempt with no surface message: surface its
                // error tail only when it carried an error finish.
                let failed = event
                    .data
                    .get("stream")
                    .and_then(Value::as_array)
                    .map(|records| {
                        records.iter().any(|r| {
                            let chunk = r.get("chunk").unwrap_or(r);
                            chunk.get("type").and_then(Value::as_str) == Some("finish")
                                && matches!(
                                    chunk
                                        .get("reason")
                                        .and_then(|r| r.get("kind"))
                                        .and_then(Value::as_str),
                                    Some("error") | Some("aborted")
                                )
                        })
                    })
                    .unwrap_or(false);
                if failed && !replay {
                    self.push(Item::Local {
                        title: String::new(),
                        lines: vec!["(model attempt failed)".to_string()],
                        accent: Accent::Warn,
                    });
                }
                true
            }
            "tool/call" => {
                let call_id = event
                    .data
                    .get("callId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let name = event
                    .data
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("tool")
                    .to_string();
                let args = event
                    .data
                    .get("arguments")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if call_id.is_empty() {
                    return true;
                }
                self.push(Item::Tool {
                    call_id: call_id.clone(),
                    name,
                    args,
                    status: ToolStatus::Running,
                    result: String::new(),
                    error: None,
                    started_ms: event.time,
                    duration_ms: None,
                    call_view: view.cloned(),
                    result_view: None,
                });
                self.open_tools.insert(call_id, self.items.len() - 1);
                true
            }
            "tool/result" => {
                let call_id = event
                    .data
                    .get("message")
                    .and_then(|m| m.get("source"))
                    .and_then(|s| s.get("callId"))
                    .and_then(Value::as_str)
                    .or_else(|| {
                        event
                            .data
                            .get("message")
                            .and_then(|m| m.get("content"))
                            .and_then(Value::as_array)
                            .and_then(|c| c.first())
                            .and_then(|b| b.get("toolCallId"))
                            .and_then(Value::as_str)
                    })
                    .unwrap_or("")
                    .to_string();
                let error = event.data.get("error").map(|e| {
                    let name = e.get("name").and_then(Value::as_str).unwrap_or("error");
                    let code = e.get("code").and_then(Value::as_str).unwrap_or("");
                    if code.is_empty() {
                        name.to_string()
                    } else {
                        format!("{name}: {code}")
                    }
                });
                let is_error = error.is_some()
                    || event
                        .data
                        .get("message")
                        .and_then(|m| m.get("content"))
                        .and_then(Value::as_array)
                        .and_then(|c| c.first())
                        .and_then(|b| b.get("isError"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                let result = event
                    .data
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(Value::as_array)
                    .and_then(|c| c.first())
                    .map(|b| content_text(b.get("content")))
                    .unwrap_or_default();
                match self.open_tools.get(&call_id).copied() {
                    Some(idx) => {
                        if let Some(Item::Tool {
                            status,
                            result: r,
                            error: e,
                            started_ms,
                            duration_ms,
                            result_view,
                            ..
                        }) = self.items.get_mut(idx)
                        {
                            *status = if is_error {
                                ToolStatus::Error
                            } else {
                                ToolStatus::Ok
                            };
                            *r = result;
                            *e = error;
                            *duration_ms = Some(event.time.saturating_sub(*started_ms));
                            if view.is_some() {
                                *result_view = view.cloned();
                            }
                        }
                        self.open_tools.remove(&call_id);
                    }
                    None => {
                        // A result with no visible call (folded card or a
                        // replay edge) still records a settled row.
                        self.push(Item::Tool {
                            call_id,
                            name: "tool".to_string(),
                            args: String::new(),
                            status: if is_error {
                                ToolStatus::Error
                            } else {
                                ToolStatus::Ok
                            },
                            result,
                            error,
                            started_ms: event.time,
                            duration_ms: Some(0),
                            call_view: None,
                            result_view: view.cloned(),
                        });
                    }
                }
                true
            }
            // Log-only records the view does not render as rows (status,
            // headers, seeds, boundaries, projections handled elsewhere).
            "step/start"
            | "step/end"
            | "request/header"
            | "request/context"
            | "session/end-seed"
            | "system/message"
            | "agent/inbox/spliced"
            | "todo/write"
            | "approval/asked"
            | "approval/decided"
            | "approval/policy" => false,
            _ => false,
        }
    }

    /// Fold one transient stream frame (`agent/assistant-stream`).
    pub fn apply_stream(&mut self, frame: &StreamFrame) -> bool {
        match frame {
            StreamFrame::Start { .. } => {
                self.stream = StreamAssembly::default();
                self.stream_text_item = None;
                self.stream_reason_item = None;
                true
            }
            StreamFrame::Chunk { chunk } => {
                let index = chunk.get("index").and_then(Value::as_u64).unwrap_or(0);
                match chunk.get("type").and_then(Value::as_str) {
                    Some("block-start") => {
                        let kind = match chunk.get("blockType").and_then(Value::as_str) {
                            Some("reasoning") => BlockKind::Reasoning,
                            Some("text") => BlockKind::Text,
                            _ => BlockKind::Other,
                        };
                        self.stream.blocks.insert(index, (kind, String::new()));
                        if !self.stream.order.contains(&index) {
                            self.stream.order.push(index);
                        }
                    }
                    Some("text-delta") | Some("reasoning-delta") => {
                        let kind = if chunk.get("type").and_then(Value::as_str)
                            == Some("reasoning-delta")
                        {
                            BlockKind::Reasoning
                        } else {
                            BlockKind::Text
                        };
                        let text = chunk.get("text").and_then(Value::as_str).unwrap_or("");
                        let entry = self.stream.blocks.entry(index).or_insert_with(|| {
                            self.stream.order.push(index);
                            (kind, String::new())
                        });
                        entry.1.push_str(text);
                        self.materialize_stream_item(kind);
                    }
                    _ => {}
                }
                true
            }
            StreamFrame::End { .. } => {
                // The durable assistant/message lands separately and settles
                // the rows; here we only stop the "streaming" markers when
                // the attempt was abandoned (no message will arrive).
                self.settle_stream_items();
                self.stream = StreamAssembly::default();
                true
            }
        }
    }

    /// Fold a local report block (bridge `local/output`).
    pub fn push_local(&mut self, title: String, lines: Vec<String>, accent: Accent) {
        self.push(Item::Local {
            title,
            lines,
            accent,
        });
    }

    /// Ensure the streaming item of `kind` exists and carries the assembled
    /// text of all same-kind blocks in order.
    fn materialize_stream_item(&mut self, kind: BlockKind) {
        let mut joined = String::new();
        for idx in &self.stream.order {
            if let Some((k, text)) = self.stream.blocks.get(idx) {
                if *k == kind {
                    joined.push_str(text);
                }
            }
        }
        let slot = match kind {
            BlockKind::Text => self.stream_text_item,
            BlockKind::Reasoning => self.stream_reason_item,
            BlockKind::Other => return,
        };
        if let Some(i) = slot {
            let reused = match self.items.get_mut(i) {
                Some(Item::Assistant { text, .. }) if kind == BlockKind::Text => {
                    *text = joined.clone();
                    true
                }
                Some(Item::Reasoning { text, .. }) if kind == BlockKind::Reasoning => {
                    *text = joined.clone();
                    true
                }
                _ => false,
            };
            if reused {
                return;
            }
        }
        self.push(match kind {
            BlockKind::Text => Item::Assistant {
                text: joined,
                streaming: true,
            },
            BlockKind::Reasoning => Item::Reasoning {
                text: joined,
                streaming: true,
            },
            BlockKind::Other => return,
        });
        let idx = self.items.len() - 1;
        match kind {
            BlockKind::Text => self.stream_text_item = Some(idx),
            BlockKind::Reasoning => self.stream_reason_item = Some(idx),
            BlockKind::Other => {}
        }
    }

    fn settle_stream_items(&mut self) {
        for slot in [self.stream_text_item, self.stream_reason_item] {
            if let Some(i) = slot {
                match self.items.get_mut(i) {
                    Some(Item::Assistant { streaming, .. })
                    | Some(Item::Reasoning { streaming, .. }) => *streaming = false,
                    _ => {}
                }
            }
        }
        self.stream_text_item = None;
        self.stream_reason_item = None;
    }

    fn push(&mut self, item: Item) {
        self.items.push_back(item);
        self.next_id += 1;
        if self.items.len() > self.cap {
            while self.items.len() > self.cap {
                self.items.pop_front();
            }
            // Indexes shifted: rebuild the pairing/slot tables once.
            self.reindex();
        }
    }

    fn reindex(&mut self) {
        self.open_tools.clear();
        self.stream_text_item = None;
        self.stream_reason_item = None;
        for (i, item) in self.items.iter().enumerate() {
            if let Item::Tool {
                call_id, status, ..
            } = item
            {
                if *status == ToolStatus::Running {
                    self.open_tools.insert(call_id.clone(), i);
                }
            }
        }
    }
}

/// Join the `text` blocks of a content-block array.
fn content_text(content: Option<&Value>) -> String {
    content
        .and_then(Value::as_array)
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|b| match b.get("type").and_then(Value::as_str) {
                    Some("text") => b.get("text").and_then(Value::as_str).map(str::to_string),
                    Some("image") => Some("[image]".to_string()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default()
}

/// Split a message content array into (visible text, reasoning text).
fn content_split(content: Option<&Value>) -> (String, String) {
    let mut text = String::new();
    let mut reasoning = String::new();
    if let Some(blocks) = content.and_then(Value::as_array) {
        for b in blocks {
            match b.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(t) = b.get("text").and_then(Value::as_str) {
                        text.push_str(t);
                    }
                }
                Some("reasoning") => {
                    if let Some(t) = b.get("text").and_then(Value::as_str) {
                        reasoning.push_str(t);
                    }
                }
                _ => {}
            }
        }
    }
    (text, reasoning)
}

#[cfg(test)]
#[path = "project_tests.rs"]
mod tests;
