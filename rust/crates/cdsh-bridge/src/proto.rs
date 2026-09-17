//! The `cdsh-bridge/1` wire contract between the Rust frontend and the
//! cute-dsh-tui plugin's bridge server. It deliberately mirrors the official
//! DeepSeek Harness SDK transport (NDJSON JSON-RPC 2.0) and its
//! `session.event` notification shape, extended with the interactive surface
//! the SDK does not cover: cancellation, approval/question waterfalls,
//! resume-with-replay, model routing, and session listing.
//!
//! Adding a field is always additive (`#[serde(default)]`); removing or
//! re-typing one requires bumping [`PROTOCOL_VERSION`].

use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;

/// Wire protocol version, negotiated in `initialize`.
pub const PROTOCOL_VERSION: u32 = 1;

/// Wire-stable server identity (mirrors the official `serverInfo.name`
/// convention).
pub const SERVER_NAME: &str = "cute-dsh-tui-bridge";

// ── client → server methods ────────────────────────────────────────────────

pub mod method {
    pub const INITIALIZE: &str = "initialize";
    pub const SESSION_PROMPT: &str = "session/prompt";
    pub const SESSION_STEER: &str = "session/steer";
    pub const SESSION_CANCEL: &str = "session/cancel";
    pub const SESSION_INTERRUPT: &str = "session/interrupt";
    pub const SESSION_NEW: &str = "session/new";
    pub const SESSION_RESUME: &str = "session/resume";
    pub const SESSION_LIST: &str = "session/list";
    pub const SESSION_COMPACT: &str = "session/compact";
    pub const SESSION_EXPORT: &str = "session/export";
    pub const MODEL_LIST: &str = "model/list";
    pub const MODEL_SET: &str = "model/set";
    pub const EFFORT_CYCLE: &str = "effort/cycle";
    pub const PERMISSION_ANSWER: &str = "permission/answer";
    pub const PERMISSION_SET: &str = "permission/set";
    pub const QUESTION_ANSWER: &str = "question/answer";
    pub const QUESTION_CANCEL: &str = "question/cancel";
    pub const COMMAND_RUN: &str = "command/run";
    pub const FILES_LIST: &str = "files/list";
    pub const PENDING_REMOVE: &str = "pending/remove";
    pub const PRESET_LIST: &str = "preset/list";
    pub const PRESET_SET: &str = "preset/set";
    pub const THEME_LIST: &str = "theme/list";
    pub const THEME_SET: &str = "theme/set";
    pub const LANG_SET: &str = "lang/set";
    pub const MODEL_EFFORTS: &str = "model/efforts";
    /// Rewindable rows (user messages) for the rewind picker.
    pub const SESSION_ROWS: &str = "session/rows";
    /// Rewind the conversation to before a user message's turn.
    pub const SESSION_REWIND: &str = "session/rewind";
    /// Working-activity indicator presets (`/activity`).
    pub const ACTIVITY_LIST: &str = "activity/list";
    pub const ACTIVITY_SET: &str = "activity/set";
    /// Start a `/btw` side conversation (`channel.startBtw`).
    pub const SESSION_BTW: &str = "session/btw";
    /// Follow-up inside an open btw thread (`channel.submitBtw`).
    pub const SESSION_BTW_SUBMIT: &str = "session/btw-submit";
    /// Cancel a btw thread (`channel.cancelBtw`).
    pub const SESSION_BTW_CANCEL: &str = "session/btw-cancel";
    pub const SHUTDOWN: &str = "shutdown";
}

// ── server → client notification methods ───────────────────────────────────

pub mod notify {
    /// First server frame: `{protocol, serverInfo}`.
    pub const HELLO: &str = "bridge/hello";
    /// The visible session was replaced; a replay of its stored events
    /// follows as `session/event` frames with `replay: true`.
    pub const SESSION_RESET: &str = "session/reset";
    /// Official-compatible `{sessionId, event}` plus `replay: bool`.
    pub const SESSION_EVENT: &str = "session/event";
    /// Live assistant-stream frame (transient; never replayed).
    pub const STREAM_FRAME: &str = "stream/frame";
    /// Whole-agent lifecycle `{sessionId, status}` — official shape.
    pub const SESSION_STATUS: &str = "session/status";
    /// Footer/status snapshot (small; no transcript content).
    pub const SESSION_INFO: &str = "session/info";
    /// The loaded-context snapshot once it materializes (`LoadedContext`).
    pub const UI_CONTEXT: &str = "ui/context";
    /// `/lang` switched: `{lang}`.
    pub const UI_LANG: &str = "ui/lang";
    /// `/theme` switched: `{name, theme}` (resolved palette).
    pub const UI_THEME: &str = "ui/theme";
    /// A one-shot approval question needs a `permission/answer`.
    pub const PERMISSION_REQUEST: &str = "permission/request";
    /// The pending approval resolved elsewhere (abort, teardown).
    pub const PERMISSION_CLEAR: &str = "permission/clear";
    /// An ask_user_question batch needs `question/answer` replies.
    pub const QUESTION_REQUEST: &str = "question/request";
    pub const QUESTION_CLEAR: &str = "question/clear";
    /// A transient status message for the message line.
    pub const NOTIFY: &str = "notify";
    /// A local report block for the transcript (`/status`, summaries).
    pub const LOCAL_OUTPUT: &str = "local/output";
    /// The live `/btw` thread list (serialized ChatRows, emitted on change).
    pub const BTW_THREADS: &str = "btw/threads";
}

// ── typed params/results ───────────────────────────────────────────────────

/// `initialize` params.
#[derive(Debug, Clone, serde::Serialize)]
pub struct InitializeParams {
    pub protocol: u32,
    pub cwd: String,
    #[serde(rename = "clientInfo")]
    pub client_info: ClientInfo,
    /// Launch-resolved resume intent (mirrors the launcher env contract).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume: Option<ResumeIntent>,
    #[serde(rename = "resumePicker", skip_serializing_if = "std::ops::Not::not")]
    pub resume_picker: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ClientInfo {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ResumeIntent {
    Last,
    Id { session: String },
}

/// `initialize` result.
#[derive(Debug, Deserialize)]
pub struct InitializeResult {
    #[serde(rename = "serverInfo")]
    pub server_info: ServerInfo,
    #[serde(default)]
    pub session: Option<SessionInfo>,
    /// Commands advertised for the `/` completer (plugin-registered + local).
    #[serde(default)]
    pub commands: Vec<CommandSpec>,
    /// The visual bootstrap: palettes, strings, verbs, context panel data.
    #[serde(default)]
    pub ui: UiBootstrap,
}

/// The `ui` bootstrap payload shipped in `initialize`'s result.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct UiBootstrap {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub lang: String,
    #[serde(default)]
    pub langs: Vec<String>,
    /// `{key: {lang: text}}` — the whole bilingual table.
    #[serde(default)]
    pub strings: HashMap<String, HashMap<String, String>>,
    #[serde(default, rename = "themeName")]
    pub theme_name: String,
    /// Env/persisted choice; `null` means "probe the terminal background".
    #[serde(default, rename = "themeForced")]
    pub theme_forced: Option<String>,
    /// `{themeName: {colorKey: 'rgb(r,g,b)'|'ansi:name'}}`.
    #[serde(default)]
    pub themes: HashMap<String, HashMap<String, String>>,
    #[serde(default, rename = "themeNames")]
    pub theme_names: Vec<String>,
    /// Working-spinner verb list (one random pick per turn).
    #[serde(default)]
    pub verbs: Vec<String>,
    /// The loaded-context snapshot when already materialized.
    #[serde(default)]
    pub context: Option<LoadedContext>,
}

/// The `ui/context` payload (`LoadedContext`) — the startup context panel's
/// data. Raw `Value` fields keep the wire forward-compatible.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LoadedContext {
    #[serde(default)]
    pub sections: Vec<ContextEntry>,
    #[serde(default)]
    pub contexts: Vec<ContextEntry>,
    #[serde(default)]
    pub files: Vec<ContextFile>,
    #[serde(default)]
    pub skills: Vec<ContextSkill>,
    #[serde(default)]
    pub tools: Vec<ContextTool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ContextEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ContextFile {
    #[serde(default, rename = "displayPath")]
    pub display_path: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ContextSkill {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ContextTool {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Deserialize)]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
}

/// The small status snapshot carried by `session/info` and `initialize`'s
/// `session` field. No transcript content crosses here — the transcript is
/// projected from `session/event` frames.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SessionInfo {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default, rename = "gitBranch")]
    pub git_branch: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default, rename = "contextWindow")]
    pub context_window: Option<u64>,
    #[serde(default)]
    pub tokens: TokenTotals,
    #[serde(default)]
    pub working: bool,
    #[serde(default, rename = "spinnerMode")]
    pub spinner_mode: Option<String>,
    #[serde(default, rename = "activeToolCount")]
    pub active_tool_count: u32,
    #[serde(default, rename = "turnStart")]
    pub turn_start: Option<u64>,
    #[serde(default, rename = "responseChars")]
    pub response_chars: u64,
    #[serde(default)]
    pub tps: Option<f64>,
    /// Per-turn tps history (last 12), sparkline source.
    #[serde(default, rename = "tpsSamples")]
    pub tps_samples: Vec<TpsSample>,
    /// The latest request's usage (context share + cache hits).
    #[serde(default)]
    pub usage: Option<UsageInfo>,
    /// Context-bar token split by content type.
    #[serde(default, rename = "contextSegments")]
    pub context_segments: ContextSegments,
    #[serde(default, rename = "contextBarEnabled")]
    pub context_bar_enabled: bool,
    /// Live agent preset (`standard`/`code`/…).
    #[serde(default, rename = "agentPreset")]
    pub agent_preset: Option<String>,
    /// Working-activity indicator preset name (`claude`/`moon`/…).
    #[serde(default, rename = "activityFrames")]
    pub activity_frames: Option<String>,
    /// Active UI language (`zh`/`en`); hot-swaps on `ui/lang`.
    #[serde(default)]
    pub lang: Option<String>,
    #[serde(default)]
    pub activity: Option<ActivityInfo>,
    #[serde(default)]
    pub pending: Vec<PendingInfo>,
    #[serde(default)]
    pub permissions: Option<PermissionInfo>,
    #[serde(default)]
    pub todos: Vec<TodoInfo>,
    #[serde(default)]
    pub goal: Option<GoalInfo>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct TokenTotals {
    #[serde(default)]
    pub input: u64,
    #[serde(default)]
    pub output: u64,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct TpsSample {
    pub tps: f64,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct UsageInfo {
    #[serde(default)]
    pub input: u64,
    #[serde(default)]
    pub output: u64,
    #[serde(default, rename = "cacheRead")]
    pub cache_read: u64,
    #[serde(default, rename = "cacheWrite")]
    pub cache_write: u64,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct ContextSegments {
    #[serde(default)]
    pub system: u64,
    #[serde(default)]
    pub prompt: u64,
    #[serde(default)]
    pub assistant: u64,
    #[serde(default)]
    pub thinking: u64,
    #[serde(default)]
    pub tools: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ActivityInfo {
    #[serde(default)]
    pub line: String,
    #[serde(default)]
    pub phase: String,
    #[serde(default, rename = "toolCount")]
    pub tool_count: u32,
    #[serde(default, rename = "turnElapsedMs")]
    pub turn_elapsed_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PendingInfo {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub placement: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PermissionInfo {
    #[serde(default)]
    pub current: String,
    #[serde(default)]
    pub options: Vec<PermissionOptionInfo>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PermissionOptionInfo {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TodoInfo {
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub status: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GoalInfo {
    #[serde(default)]
    pub objective: String,
    #[serde(default)]
    pub phase: String,
    #[serde(default, rename = "roundsStarted")]
    pub rounds_started: u64,
    #[serde(default, rename = "maxGoalRounds")]
    pub max_goal_rounds: u64,
    #[serde(default, rename = "blockedReason")]
    pub blocked_reason: Option<GoalBlockedInfo>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GoalBlockedInfo {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub message: String,
}

/// One slash command for the completer.
#[derive(Debug, Clone, Deserialize)]
pub struct CommandSpec {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub external: bool,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub subcommands: Vec<SubcommandSpec>,
}

/// A slash-command child (`/plugin list` etc).
#[derive(Debug, Clone, Deserialize)]
pub struct SubcommandSpec {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

/// `session/event` notification params (official shape + `replay`).
#[derive(Debug, Deserialize)]
pub struct SessionEventParams {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    pub event: SessionEvent,
    #[serde(default)]
    pub replay: bool,
    /// The producing tool's render intent (`presentCall`/`presentResult`
    /// output) for `tool/call` and `tool/result` events.
    #[serde(default)]
    pub view: Option<Value>,
}

/// One durable session-log event. `data` stays a raw `Value` on the wire;
/// `session.rs` projects it.
#[derive(Debug, Clone, Deserialize)]
pub struct SessionEvent {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub time: u64,
    #[serde(default)]
    pub data: Value,
    #[serde(default)]
    pub ignorable: bool,
}

/// `stream/frame` params — the transient assistant-stream surface
/// (`agent/assistant-stream`); a normalized subset of its frame union.
#[derive(Debug, Deserialize)]
pub struct StreamFrameParams {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    pub frame: StreamFrame,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum StreamFrame {
    Start {
        #[serde(default)]
        turn: u32,
        #[serde(default)]
        step: u32,
    },
    Chunk {
        chunk: Value,
    },
    End {
        #[serde(default)]
        committed: bool,
    },
}

/// `permission/request` notification params.
#[derive(Debug, Clone, Deserialize)]
pub struct PermissionRequestParams {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "toolName")]
    pub tool_name: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub call_id: Option<String>,
    #[serde(default)]
    pub queued: u32,
}

/// `question/request` notification params — one question of a batch.
#[derive(Debug, Clone, Deserialize)]
pub struct QuestionRequestParams {
    #[serde(rename = "requestId")]
    pub request_id: String,
    /// Batch-unique key (remounts the questionnaire state per question).
    pub key: String,
    pub question: QuestionItem,
    #[serde(default)]
    pub position: u32,
    #[serde(default)]
    pub total: u32,
    #[serde(default)]
    pub answered: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct QuestionItem {
    pub id: String,
    #[serde(default)]
    pub question: String,
    #[serde(default)]
    pub header: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    #[serde(default, rename = "multiSelect")]
    pub multi_select: bool,
    /// `{kind:"plan-review", approve:<label>}` when declared.
    #[serde(default)]
    pub intent: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// `session/status` notification params (official shape).
#[derive(Debug, Deserialize)]
pub struct SessionStatusParams {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    pub status: String,
}

/// `session/reset` notification params.
#[derive(Debug, Deserialize)]
pub struct SessionResetParams {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(default)]
    pub reason: String,
}

/// `notify` params.
#[derive(Debug, Deserialize)]
pub struct NotifyParams {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default, rename = "timeoutMs")]
    pub timeout_ms: Option<u64>,
}

/// `local/output` params — a rendered local report block.
#[derive(Debug, Deserialize)]
pub struct LocalOutputParams {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub lines: Vec<String>,
}

/// `session/list` result item (mirrors `SessionRecord`).
#[derive(Debug, Clone, Deserialize)]
pub struct SessionRecordInfo {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default, rename = "createdAt")]
    pub created_at: u64,
    #[serde(default, rename = "updatedAt")]
    pub updated_at: u64,
    #[serde(default)]
    pub is_leaf: bool,
}

/// `model/list` result item.
#[derive(Debug, Clone, Deserialize)]
pub struct ModelInfo {
    pub provider: String,
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// `model/efforts` result item — one adapter-advertised reasoning depth.
#[derive(Debug, Clone, Deserialize)]
pub struct EffortInfo {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// `session/rows` result item — one rewindable user message.
#[derive(Debug, Clone, Deserialize)]
pub struct RewindRowInfo {
    pub seq: u64,
    #[serde(default)]
    pub text: String,
}

/// One serialized row inside a `btw/threads` thread (a minimal `ChatRow`).
#[derive(Debug, Clone, Deserialize)]
pub struct BtwRowInfo {
    pub kind: String,
    #[serde(default)]
    pub text: String,
    #[serde(default, rename = "toolName")]
    pub tool_name: Option<String>,
    #[serde(default, rename = "toolStatus")]
    pub tool_status: Option<String>,
}

/// `btw/threads` notification item (serialized `BtwThread`).
#[derive(Debug, Clone, Deserialize)]
pub struct BtwThreadInfo {
    pub id: String,
    #[serde(default)]
    pub question: String,
    #[serde(default)]
    pub working: bool,
    #[serde(default)]
    pub rows: Vec<BtwRowInfo>,
}
