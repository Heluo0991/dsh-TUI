//! The application state machine: projection + session info + modal
//! routing + composer, decoupled from the render surface. Bridge frames
//! land through `handle_frame`; user input through `handle_key`; every
//! outbound RPC is queued in `outbox` for the transport to drain. This
//! module owns no terminal or child handles — it's testable headless.

use crate::i18n::Strings;
use crate::panels::{PickerItem, QuestionState};
use crate::project::{Accent, Projection};
use crate::theme::Themes;
use cdsh_bridge::proto::{BtwThreadInfo, EffortInfo, RewindRowInfo};
use cdsh_bridge::{
    method, notify, CommandSpec, Frame, LoadedContext, LocalOutputParams, ModelInfo, NotifyParams,
    PermissionRequestParams, QuestionRequestParams, SessionEventParams, SessionInfo,
    SessionRecordInfo, SessionResetParams, SessionStatusParams, StreamFrameParams, UiBootstrap,
};
use cdsh_composer::Composer;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// One outbound RPC: `(method, params)`.
pub type Outbound = (String, Value);

#[derive(Debug)]
pub enum Modal {
    Permission {
        request_id: String,
        tool_name: String,
        reason: Option<String>,
        call_id: Option<String>,
        queued: u32,
    },
    Question {
        request_id: String,
        question: cdsh_bridge::proto::QuestionItem,
        position: u32,
        total: u32,
        state: QuestionState,
    },
    Picker {
        kind: PickerKind,
        title: String,
        items: Vec<PickerItem>,
        focus: usize,
        /// `model/set` needs provider+model; resume needs the session id.
        extras: Vec<String>,
    },
    /// Double-Esc rewind picker: newest-first user rows + Enter-confirm.
    Rewind {
        rows: Vec<cdsh_bridge::proto::RewindRowInfo>,
        focus: usize,
        confirm: Option<usize>,
    },
    /// Ctrl+R history search (HistorySearchDialog.tsx): substring filter on
    /// the persisted history, newest first; Enter fills the composer.
    History {
        query: String,
        cursor: usize,
        focus: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerKind {
    Resume,
    Model,
    Effort,
    Preset,
    Theme,
    Lang,
    Activity,
    Permission,
    Help,
}

/// The state the render loop paints.
pub struct Core {
    pub proj: Projection,
    pub info: SessionInfo,
    pub commands: Vec<CommandSpec>,
    pub composer: Composer,
    pub modal: Option<Modal>,
    pub notice: Option<(String, Instant)>,
    pub stderr_tail: VecDeque<String>,
    pub working: bool,
    pub last_sigint: Option<Instant>,
    pub initialized: bool,
    /// Outbound RPC queue (drained by the transport after each handler).
    pub outbox: Vec<Outbound>,
    /// Request an orderly shutdown of the whole app (render loop exits).
    pub quit: bool,

    // ── visual bootstrap (initialize.ui) ──
    pub version: String,
    pub themes: Themes,
    pub strings: Strings,
    pub verbs: Vec<String>,
    pub context: Option<LoadedContext>,
    /// Ctrl+T: the loaded-context panel expansion.
    pub context_open: bool,
    /// Ctrl+O: verbose transcript (full thinking + untruncated tool bodies).
    pub verbose: bool,
    /// The intro clock (banner shimmer/mascot pulse).
    pub t0: Instant,
    /// This turn's spinner verb (picked per turn/start).
    pub verb: String,
    /// Turn wall-clock start (drives the spinner elapsed + tokens).
    pub turn_start: Option<Instant>,
    /// Reasoning streaming within the turn (→ `thinking` in the spinner).
    pub thinking: Option<Instant>,
    /// Completed reasoning duration (→ `thought for Ns`).
    pub thought_ms: Option<u64>,
    /// The activity-preset seed (resolves `random` once per turn).
    pub activity_seed: usize,
    /// The bridge child's exit code once observed (render loop exits).
    pub bridge_exit: Option<Option<i32>>,
    /// `/btw` threads (server-forwarded `btw/threads` snapshots).
    pub btw_threads: Vec<cdsh_bridge::proto::BtwThreadInfo>,
    /// The btw thread whose pane is open (`/btw` toggles latest).
    pub btw_open: Option<String>,
    /// A `session/rewind` request is in flight — its `{text}` result
    /// back-fills the composer.
    pub pending_rewind_fill: bool,
    /// Last Esc press (double-Esc on empty input opens the rewind picker).
    pub last_esc: Option<Instant>,
    /// Persisted input history (`~/.cute-dsh-tui/history.jsonl`), oldest
    /// first — shared with the Ink frontend, which owns the same file.
    pub history_entries: Vec<(String, u64)>,
    /// Selected row in the `/` command suggestion overlay.
    pub suggest_cmd: usize,
    /// Selected row in the `@` file suggestion overlay.
    pub suggest_file: usize,
    /// Cached `files/list` result (loaded once the first `@` token opens).
    pub file_list: Vec<String>,
    /// Whether a `files/list` request is in flight or already answered.
    pub file_requested: bool,
    /// Mention-token start byte that Esc dismissed (reopens on text edit).
    pub file_dismissed: Option<usize>,
    /// A `/btw` thread to open once the main turn settles (Some("") = open
    /// whichever thread next materializes).
    pub btw_pending: Option<String>,
    /// Last observed (model, effort) tier — a genuine change triggers the
    /// composer/status ignition sweep (codex effort-ignition parity); the
    /// first observation only establishes the baseline.
    pub last_tier: Option<(String, String)>,
    /// When the ignition sweep started (fires on tier change).
    pub ignite_at: Option<Instant>,
    /// `/model` step-1 selection awaiting its `model/efforts` result —
    /// `(provider, model id, display label)` carried into step 2's
    /// `model/set`.
    pub pending_model: Option<(String, String, String)>,
    /// Whether reasoning/thinking rows render in the transcript
    /// (`/thinking` toggles — Ink's `thinkingVisible`).
    pub show_thinking: bool,
    /// Transcript scroll offset in visual rows — how far above the live
    /// tail the view is pinned (0 = following). The mouse wheel adjusts
    /// it; submitting snaps back to the tail.
    pub scroll: usize,
    /// `top` length at the previous frame — growth while scrolled pins
    /// `scroll` so the view stays on the same rows during streaming.
    pub last_top_len: usize,
}

/// Duration of the model/effort-change composer sweep.
pub const IGNITE_MS: u64 = 1_200;

impl Core {
    pub fn new() -> Self {
        let entries = load_history();
        let mut composer = Composer::new();
        for (text, _) in &entries {
            composer.history_push(text);
        }
        Self {
            proj: Projection::new(),
            info: SessionInfo::default(),
            commands: Vec::new(),
            composer,
            modal: None,
            notice: None,
            stderr_tail: VecDeque::new(),
            working: false,
            last_sigint: None,
            initialized: false,
            outbox: Vec::new(),
            quit: false,
            version: String::new(),
            themes: Themes::default(),
            strings: Strings::default(),
            verbs: Vec::new(),
            context: None,
            context_open: false,
            verbose: false,
            t0: Instant::now(),
            verb: "working".to_string(),
            turn_start: None,
            thinking: None,
            thought_ms: None,
            activity_seed: 0,
            bridge_exit: None,
            btw_threads: Vec::new(),
            btw_open: None,
            pending_rewind_fill: false,
            last_esc: None,
            history_entries: entries,
            suggest_cmd: 0,
            suggest_file: 0,
            file_list: Vec::new(),
            file_requested: false,
            file_dismissed: None,
            btw_pending: None,
            last_tier: None,
            ignite_at: None,
            pending_model: None,
            show_thinking: true,
            scroll: 0,
            last_top_len: 0,
        }
    }

    /// Wheel-scroll the transcript by `delta` visual rows (positive = up
    /// into history). The max is clamped at render where the viewport
    /// budget is known.
    pub fn scroll_by(&mut self, delta: isize) {
        self.scroll = (self.scroll as isize + delta).max(0) as usize;
    }

    /// Public stderr-line sink for the event pump.
    pub fn note_stderr_pub(&mut self, line: String) {
        self.note_stderr(line);
    }

    pub fn note(&mut self, text: impl Into<String>, ttl: Duration) {
        self.notice = Some((text.into(), Instant::now() + ttl));
    }

    fn note_stderr(&mut self, line: String) {
        if self.stderr_tail.len() >= 20 {
            self.stderr_tail.pop_front();
        }
        self.stderr_tail.push_back(line);
    }

    pub fn send(&mut self, m: &str, params: Value) {
        self.outbox.push((m.to_string(), params));
    }

    /// Periodic upkeep (notice expiry, spinner clock side effects).
    /// 60ms ticker hook: returns true when a repaint is warranted — the
    /// spinner/activity while working, the banner shimmer during the
    /// intro, or a just-expired notice.
    pub fn tick(&mut self) -> bool {
        let mut needs = self.working || self.intro_running();
        // Tier baseline: first observation only records; a later change
        // starts the ignition sweep over composer + statusline.
        let tier = (
            self.info.model.clone(),
            self.info.effort.clone().unwrap_or_default(),
        );
        match &self.last_tier {
            None => self.last_tier = Some(tier),
            Some(prev) if *prev != tier => {
                self.last_tier = Some(tier);
                self.ignite_at = Some(Instant::now());
            }
            _ => {}
        }
        if self.ignite_ms().is_some() {
            needs = true;
        }
        if let Some((_, until)) = &self.notice {
            if Instant::now() > *until {
                self.notice = None;
                needs = true;
            }
        }
        needs
    }

    /// Milliseconds into the ignition sweep, while it is still running.
    pub fn ignite_ms(&self) -> Option<f64> {
        self.ignite_at.and_then(|t| {
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            (ms < IGNITE_MS as f64).then_some(ms)
        })
    }

    fn intro_running(&self) -> bool {
        self.t0.elapsed() < Duration::from_millis(crate::banner::INTRO_MS)
    }

    /// Pick the turn's spinner verb (one random pick per turn).
    fn begin_turn(&mut self) {
        self.turn_start = Some(Instant::now());
        self.thinking = None;
        self.thought_ms = None;
        self.activity_seed = self
            .activity_seed
            .wrapping_add(1)
            .wrapping_add(self.proj.last_seq as usize);
        self.verb = self
            .verbs
            .get(self.activity_seed % self.verbs.len().max(1))
            .cloned()
            .unwrap_or_else(|| "working".to_string());
    }

    // ── bridge frames ────────────────────────────────────────────────────

    pub fn handle_frame(&mut self, f: Frame) {
        match f {
            Frame::Response { result, error, .. } => {
                if let Some(err) = error {
                    self.note(format!("rpc error: {err}"), Duration::from_secs(5));
                } else {
                    self.handle_response(result.unwrap_or(Value::Null));
                }
            }
            Frame::Notification { method, params } => {
                self.handle_notify(&method, params);
            }
            Frame::Request { .. } => {}
        }
    }

    fn handle_response(&mut self, result: Value) {
        if !self.initialized {
            self.initialized = true;
            if let Ok(info) = serde_json::from_value::<SessionInfo>(
                result.get("session").cloned().unwrap_or(Value::Null),
            ) {
                self.working = info.working;
                if info.working {
                    self.begin_turn();
                }
                self.info = info;
            }
            if let Some(cmds) = result.get("commands") {
                if let Ok(c) = serde_json::from_value::<Vec<CommandSpec>>(cmds.clone()) {
                    self.commands = c;
                }
            }
            if let Ok(ui) = serde_json::from_value::<UiBootstrap>(
                result.get("ui").cloned().unwrap_or(Value::Null),
            ) {
                self.apply_bootstrap(ui);
            }
            if std::env::var("CUTE_DSH_TUI_OPEN_RESUME_PICKER").as_deref() == Ok("1") {
                self.send(method::SESSION_LIST, json!({}));
            }
            return;
        }
        // The rewind fill lands in the composer (CC semantics: the message
        // comes back for re-editing before resending).
        if self.pending_rewind_fill {
            self.pending_rewind_fill = false;
            if let Some(text) = result.get("text").and_then(Value::as_str) {
                if !text.is_empty() {
                    self.composer.set_text(text);
                    self.composer.move_end();
                    self.note(
                        self.strings.t("rewound-edit-resend"),
                        Duration::from_secs(4),
                    );
                }
            }
        }
        // `files/list` caches the cwd file list for `@` completion.
        if let Ok(files) = serde_json::from_value::<Vec<String>>(
            result.get("files").cloned().unwrap_or(Value::Null),
        ) {
            self.file_list = files;
        }
        // `session/btw` answers `{id}`: open the pane when idle, else the
        // `btw/threads` notify resolves the pending id on turn end.
        if let Some(id) = result.get("id").and_then(Value::as_str) {
            if self.btw_pending == Some(String::new()) {
                self.btw_pending = Some(id.to_string());
            }
        }
        // The rewind picker fills on its `session/rows` response.
        if let Some(Modal::Rewind { rows, .. }) = &mut self.modal {
            if rows.is_empty() {
                if let Ok(list) = serde_json::from_value::<Vec<RewindRowInfo>>(
                    result.get("rows").cloned().unwrap_or(Value::Null),
                ) {
                    if list.is_empty() {
                        self.modal = None;
                        self.note(self.strings.t("rewind-none"), Duration::from_secs(3));
                    } else {
                        *rows = list;
                    }
                    return;
                }
            }
        }
        // Picker results correlate by the open modal kind.
        if let Some(Modal::Picker { kind, .. }) = &self.modal {
            match kind {
                PickerKind::Resume => {
                    if let Ok(items) = serde_json::from_value::<Vec<SessionRecordInfo>>(
                        result.get("sessions").cloned().unwrap_or(Value::Null),
                    ) {
                        self.open_resume_picker(items);
                    }
                }
                PickerKind::Model => {
                    if let Ok(items) = serde_json::from_value::<Vec<ModelInfo>>(
                        result.get("models").cloned().unwrap_or(Value::Null),
                    ) {
                        self.open_model_picker(items);
                    }
                }
                PickerKind::Effort => {
                    // `/model` step 2: the picked route's reasoning depths.
                    // An empty list means the adapter exposes none — switch
                    // with its default instead of opening an empty picker.
                    if let Ok(efforts) = serde_json::from_value::<Vec<EffortInfo>>(
                        result.get("efforts").cloned().unwrap_or(Value::Null),
                    ) {
                        if let Some((provider, model, label)) = self.pending_model.take() {
                            if efforts.is_empty() {
                                self.modal = None;
                                self.send(
                                    method::MODEL_SET,
                                    json!({ "provider": provider, "model": model }),
                                );
                            } else {
                                // Preselect the live effort when the picker
                                // reopened the current route (Ink parity).
                                let focus = if model == self.info.model {
                                    efforts
                                        .iter()
                                        .position(|e| {
                                            Some(e.id.as_str()) == self.info.effort.as_deref()
                                        })
                                        .unwrap_or(0)
                                } else {
                                    0
                                };
                                self.modal = Some(Modal::Picker {
                                    kind: PickerKind::Effort,
                                    title: format!("Model · step 2 of 2 · {label}"),
                                    items: efforts
                                        .into_iter()
                                        .map(|e| {
                                            let label = if e.name.is_empty() {
                                                e.id.clone()
                                            } else {
                                                e.name
                                            };
                                            PickerItem {
                                                id: e.id,
                                                label,
                                                description: e.description,
                                                note: None,
                                            }
                                        })
                                        .collect(),
                                    focus,
                                    extras: Vec::new(),
                                });
                            }
                        }
                    }
                }
                PickerKind::Preset => {
                    if let Ok(presets) = serde_json::from_value::<Vec<String>>(
                        result.get("presets").cloned().unwrap_or(Value::Null),
                    ) {
                        self.open_simple_picker(
                            PickerKind::Preset,
                            "agent preset",
                            presets.into_iter().map(PickerItem::simple).collect(),
                            Vec::new(),
                        );
                    }
                }
                PickerKind::Activity => {
                    if let Ok(presets) = serde_json::from_value::<Vec<String>>(
                        result.get("presets").cloned().unwrap_or(Value::Null),
                    ) {
                        self.open_simple_picker(
                            PickerKind::Activity,
                            "activity",
                            presets.into_iter().map(PickerItem::simple).collect(),
                            Vec::new(),
                        );
                    }
                }
                _ => {}
            }
        }
    }

    fn apply_bootstrap(&mut self, ui: UiBootstrap) {
        self.version = ui.version;
        if !ui.lang.is_empty() {
            self.strings.lang = ui.lang;
        }
        self.strings = Strings::new(self.strings.lang.clone(), ui.strings);
        for (name, palette) in &ui.themes {
            self.themes
                .palettes
                .insert(name.clone(), crate::theme::Palette::from_wire(palette));
        }
        if !ui.theme_name.is_empty() {
            self.themes.name = ui.theme_name;
        }
        if !ui.verbs.is_empty() {
            self.verbs = ui.verbs;
        }
        if ui.context.is_some() {
            self.context = ui.context;
        }
    }

    fn open_resume_picker(&mut self, sessions: Vec<SessionRecordInfo>) {
        if sessions.is_empty() {
            self.modal = None;
            self.note(self.strings.t("resume-none-in-cwd"), Duration::from_secs(3));
            return;
        }
        self.modal = Some(Modal::Picker {
            kind: PickerKind::Resume,
            title: "Resume".to_string(),
            items: sessions
                .iter()
                .map(|s| PickerItem {
                    id: s.id.clone(),
                    label: if s.title.is_empty() {
                        s.id.clone()
                    } else {
                        s.title.clone()
                    },
                    description: Some(shorten_home(&s.cwd)),
                    note: None,
                })
                .collect(),
            focus: 0,
            extras: sessions.iter().map(|s| s.id.clone()).collect(),
        });
    }

    fn open_model_picker(&mut self, models: Vec<ModelInfo>) {
        if models.is_empty() {
            self.modal = None;
            self.note(self.strings.t("model-picker-none"), Duration::from_secs(3));
            return;
        }
        self.modal = Some(Modal::Picker {
            kind: PickerKind::Model,
            title: "Model · step 1 of 2".to_string(),
            items: models
                .iter()
                .map(|m| PickerItem {
                    id: m.id.clone(),
                    label: m.id.clone(),
                    description: None,
                    note: Some(m.provider.clone()),
                })
                .collect(),
            focus: 0,
            extras: models.iter().map(|m| m.provider.clone()).collect(),
        });
    }

    fn open_simple_picker(
        &mut self,
        kind: PickerKind,
        title: &str,
        items: Vec<PickerItem>,
        extras: Vec<String>,
    ) {
        if items.is_empty() {
            self.modal = None;
            return;
        }
        self.modal = Some(Modal::Picker {
            kind,
            title: title.to_string(),
            items,
            focus: 0,
            extras,
        });
    }

    /// Transcript rendered for the scrollback dump on exit: fullscreen
    /// mode leaves the alt-screen clean, so on quit we print the history
    /// once (the record Ink's last frame would leave in scrollback).
    pub fn transcript_dump(&self, cols: usize) -> String {
        let palette = self.themes.active();
        let mut lines: Vec<crate::spans::Line> = Vec::new();
        let mut first = true;
        for item in &self.proj.items {
            lines.extend(crate::rows::render_item(
                item,
                &palette,
                &self.strings,
                cols,
                self.verbose,
                false,
                0,
                first,
            ));
            first = false;
        }
        crate::spans::lines_to_ansi(&lines)
    }

    // ── notifications ────────────────────────────────────────────────────

    fn handle_notify(&mut self, method_name: &str, params: Value) {
        match method_name {
            notify::HELLO => {}
            notify::SESSION_RESET => {
                if let Ok(p) = serde_json::from_value::<SessionResetParams>(params) {
                    self.proj.reset(&p.session_id);
                    self.scroll = 0;
                    self.last_top_len = 0;
                    self.btw_threads.clear();
                    self.btw_open = None;
                }
            }
            notify::SESSION_EVENT => {
                if let Ok(p) = serde_json::from_value::<SessionEventParams>(params) {
                    if p.session_id == self.proj.session_id || self.proj.session_id.is_empty() {
                        let was_reasoning = self.thinking.is_some();
                        let kind = p.event.kind.clone();
                        self.proj.apply(&p.event, p.view.as_ref(), p.replay);
                        match kind.as_str() {
                            "turn/start" => self.begin_turn(),
                            "assistant/message" => {
                                if let Some(t) = self.thinking.take() {
                                    self.thought_ms = Some(t.elapsed().as_millis() as u64);
                                }
                            }
                            _ => {}
                        }
                        let _ = was_reasoning;
                    }
                }
            }
            notify::STREAM_FRAME => {
                if let Ok(p) = serde_json::from_value::<StreamFrameParams>(params) {
                    if p.session_id == self.proj.session_id || self.proj.session_id.is_empty() {
                        // Track reasoning-start for the `thinking` status.
                        if let cdsh_bridge::proto::StreamFrame::Chunk { chunk } = &p.frame {
                            if chunk.get("type").and_then(Value::as_str) == Some("reasoning-delta")
                                && self.thinking.is_none()
                            {
                                self.thinking = Some(Instant::now());
                            }
                        }
                        self.proj.apply_stream(&p.frame);
                    }
                }
            }
            notify::SESSION_STATUS => {
                if let Ok(p) = serde_json::from_value::<SessionStatusParams>(params) {
                    let running = p.status == "running";
                    if running && !self.working {
                        self.begin_turn();
                    }
                    self.working = running;
                }
            }
            notify::SESSION_INFO => {
                if let Ok(info) = serde_json::from_value::<SessionInfo>(params) {
                    if info.working && !self.working {
                        self.begin_turn();
                    }
                    if let Some(lang) = &info.lang {
                        self.strings.lang = lang.clone();
                    }
                    self.working = info.working;
                    self.info = info;
                }
            }
            notify::UI_CONTEXT => {
                if let Ok(ctx) = serde_json::from_value::<LoadedContext>(params) {
                    self.context = Some(ctx);
                }
            }
            notify::UI_LANG => {
                if let Some(lang) = params.get("lang").and_then(Value::as_str) {
                    self.strings.lang = lang.to_string();
                }
            }
            notify::UI_THEME => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if let Some(pal) = params.get("theme").and_then(Value::as_object) {
                    let wire: std::collections::HashMap<String, String> = pal
                        .iter()
                        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                        .collect();
                    self.themes.set_active(name, wire);
                }
            }
            notify::PERMISSION_REQUEST => {
                if let Ok(p) = serde_json::from_value::<PermissionRequestParams>(params) {
                    self.modal = Some(Modal::Permission {
                        request_id: p.request_id,
                        tool_name: p.tool_name,
                        reason: p.reason,
                        call_id: p.call_id,
                        queued: p.queued,
                    });
                }
            }
            notify::PERMISSION_CLEAR => {
                if matches!(self.modal, Some(Modal::Permission { .. })) {
                    self.modal = None;
                }
            }
            notify::QUESTION_REQUEST => {
                if let Ok(p) = serde_json::from_value::<QuestionRequestParams>(params) {
                    let mut state = QuestionState::default();
                    state.checked = vec![false; p.question.options.len()];
                    self.modal = Some(Modal::Question {
                        request_id: p.request_id,
                        question: p.question,
                        position: p.position,
                        total: p.total,
                        state,
                    });
                }
            }
            notify::QUESTION_CLEAR => {
                if matches!(self.modal, Some(Modal::Question { .. })) {
                    self.modal = None;
                }
            }
            notify::BTW_THREADS => {
                if let Ok(threads) = serde_json::from_value::<Vec<BtwThreadInfo>>(
                    params.get("threads").cloned().unwrap_or(Value::Null),
                ) {
                    self.btw_threads = threads;
                }
                // A deferred `/btw` opens once the thread materializes and
                // the main turn is idle (Ink's btwPendingId effect).
                if let Some(want) = self.btw_pending.clone() {
                    if !self.working {
                        let found = if want.is_empty() {
                            self.btw_threads.last().map(|t| t.id.clone())
                        } else {
                            self.btw_threads
                                .iter()
                                .find(|t| t.id == want)
                                .map(|t| t.id.clone())
                        };
                        if let Some(id) = found {
                            self.btw_open = Some(id);
                            self.btw_pending = None;
                        }
                    }
                }
            }
            notify::NOTIFY => {
                if let Ok(p) = serde_json::from_value::<NotifyParams>(params) {
                    let ttl = Duration::from_millis(p.timeout_ms.unwrap_or(4000));
                    self.note(p.text, ttl);
                }
            }
            notify::LOCAL_OUTPUT => {
                if let Ok(p) = serde_json::from_value::<LocalOutputParams>(params) {
                    self.proj.push_local(p.title, p.lines, Accent::Plain);
                }
            }
            _ => {}
        }
    }

    // ── input ────────────────────────────────────────────────────────────

    /// One normalized key event (the app translates crossterm keys into
    /// this small enum so the state machine stays platform-clean).
    pub fn handle_key(&mut self, key: Key) {
        if self.modal.is_some() {
            self.handle_modal_key(key);
            return;
        }
        // An open `/btw` pane owns the composer: Enter submits to the
        // thread, Esc closes back to the main session.
        if let Some(id) = self.btw_open.clone() {
            match key {
                Key::Esc | Key::CtrlB => {
                    self.btw_open = None;
                }
                Key::CtrlC => {
                    // Ctrl+C stops the side conversation; the pane stays
                    // open showing the btw-cancelled notice (BtwPane.tsx).
                    self.send(method::SESSION_BTW_CANCEL, json!({ "id": id }));
                }
                Key::Enter => {
                    let text = self.composer.text().trim().to_string();
                    if !text.is_empty() {
                        self.composer.clear();
                        self.send(
                            method::SESSION_BTW_SUBMIT,
                            json!({ "id": id, "text": text }),
                        );
                    }
                }
                other => {
                    // Reuse the composer for the btw draft.
                    let saved = self.btw_open.take();
                    self.handle_key(other);
                    self.btw_open = saved;
                }
            }
            return;
        }
        // Suggestion overlays own navigation/accept/dismiss while open
        // (PromptInput.tsx): file overlay first (it may sit inside text).
        if self.file_overlay_open() {
            let matches = self.file_matches();
            match key {
                Key::Up => {
                    self.suggest_file = if self.suggest_file == 0 {
                        matches.len().saturating_sub(1)
                    } else {
                        self.suggest_file - 1
                    };
                    return;
                }
                Key::Down => {
                    self.suggest_file = (self.suggest_file + 1) % matches.len().max(1);
                    return;
                }
                Key::Tab | Key::Enter => {
                    if let Some(file) = matches.get(self.suggest_file).cloned() {
                        self.accept_file(&file);
                    }
                    return;
                }
                Key::Esc => {
                    if let Some((start, _, _)) = self.mention_at_caret() {
                        self.file_dismissed = Some(start);
                    }
                    return;
                }
                _ => {}
            }
        }
        if self.cmd_overlay_open() {
            let suggestions = self.command_suggestions();
            match key {
                Key::Up => {
                    self.suggest_cmd = if self.suggest_cmd == 0 {
                        suggestions.len().saturating_sub(1)
                    } else {
                        self.suggest_cmd - 1
                    };
                    return;
                }
                Key::Down => {
                    self.suggest_cmd = (self.suggest_cmd + 1) % suggestions.len().max(1);
                    return;
                }
                Key::Tab => {
                    if let Some((name, _, _)) = suggestions.get(self.suggest_cmd) {
                        let cmd = format!("/{name} ");
                        self.composer.set_text(&cmd);
                        self.composer.move_end();
                        self.suggest_cmd = 0;
                    }
                    return;
                }
                Key::Enter => {
                    // Enter RUNS the selected command (tryRunCommand).
                    if let Some((name, _, _)) = suggestions.get(self.suggest_cmd).cloned() {
                        self.composer.set_text(&format!("/{name}"));
                        self.suggest_cmd = 0;
                        self.submit();
                    }
                    return;
                }
                Key::Esc => {
                    // A single Esc closes the command menu by clearing the
                    // input (CC/pi behavior).
                    self.composer.clear();
                    self.suggest_cmd = 0;
                    return;
                }
                _ => {}
            }
        }
        match key {
            Key::CtrlC => {
                if self.working {
                    self.send(method::SESSION_CANCEL, json!({}));
                } else if !self.composer.is_empty() {
                    // Codex semantics: Ctrl+C discards the draft first —
                    // only an empty composer arms the double-press quit.
                    self.composer.clear();
                    self.last_sigint = None;
                } else if self
                    .last_sigint
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
                {
                    self.send(method::SHUTDOWN, json!({}));
                    self.quit = true;
                } else {
                    self.last_sigint = Some(Instant::now());
                    self.note(self.strings.t("exit-ctrl-c-again"), Duration::from_secs(2));
                }
            }
            Key::CtrlD if self.composer.is_empty() => {
                self.send(method::SHUTDOWN, json!({}));
                self.quit = true;
            }
            Key::AltUp => {
                // Pull the last queued message back for editing (Ink's
                // pullBackLast): `pending/remove` then fill the composer.
                if let Some(item) = self.info.pending.last() {
                    let (id, text) = (item.id.clone(), item.text.clone());
                    self.send(method::PENDING_REMOVE, json!({ "id": id }));
                    self.composer.set_text(&text);
                    self.composer.move_end();
                    self.note(self.strings.t("input-retracted"), Duration::from_secs(2));
                }
            }
            Key::CtrlR => {
                self.modal = Some(Modal::History {
                    query: String::new(),
                    cursor: 0,
                    focus: 0,
                });
            }
            // Ctrl+L: force a repaint (the event pump already repaints on
            // every handled key — the arm just documents the mapping).
            Key::CtrlL => {}
            Key::CtrlO => self.verbose = !self.verbose,
            Key::CtrlB => {
                // Toggle the latest btw pane (Ctrl+B back to main).
                if self.btw_open.is_some() {
                    self.btw_open = None;
                } else if let Some(latest) = self.btw_threads.last() {
                    self.btw_open = Some(latest.id.clone());
                }
            }
            Key::CtrlT => self.context_open = !self.context_open,
            Key::CtrlU => self.composer.kill_to_line_start(),
            Key::CtrlK => self.composer.kill_to_line_end(),
            Key::CtrlW => self.composer.kill_word_back(),
            Key::CtrlY => self.composer.yank(),
            Key::CtrlA => self.composer.move_home(),
            Key::CtrlE => self.composer.move_end(),
            Key::Esc => {
                if self.working && !self.info.pending.is_empty() {
                    // Interrupt + redeliver the queued messages (Codex's
                    // "interrupt and send immediately").
                    let texts: Vec<String> =
                        self.info.pending.iter().map(|p| p.text.clone()).collect();
                    self.send(method::SESSION_INTERRUPT, json!({ "texts": texts }));
                } else if self.working {
                    self.send(method::SESSION_CANCEL, json!({}));
                } else if self.composer.is_empty()
                    && self
                        .last_esc
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(600))
                {
                    // Double-Esc on empty input: rewind picker (CC).
                    self.last_esc = None;
                    self.open_rewind();
                } else if self.composer.is_empty() {
                    self.last_esc = Some(Instant::now());
                } else {
                    self.last_esc = None;
                    self.composer.clear();
                }
            }
            Key::AltEnter | Key::ShiftEnter => self.composer.newline(),
            Key::CtrlEnter => {
                // Interrupt-send: abort the turn; pending queue first, then
                // this input — all delivered once the abort settles.
                let text = self.composer.text().trim().to_string();
                if text.is_empty() {
                    self.note(self.strings.t("input-empty"), Duration::from_secs(2));
                } else {
                    let mut texts: Vec<String> =
                        self.info.pending.iter().map(|p| p.text.clone()).collect();
                    texts.push(text.clone());
                    self.send(method::SESSION_INTERRUPT, json!({ "texts": texts }));
                    self.composer.history_push(&text);
                    self.push_history(&text);
                    self.composer.clear();
                    self.note(
                        self.strings.t("input-interrupt-immediate"),
                        Duration::from_secs(2),
                    );
                }
            }
            Key::ShiftTab => {
                // Cycle the permission preset (Chat.tsx cyclePermission):
                // refuse while a turn runs or no presets are published.
                match self.info.permissions.as_ref() {
                    None => self.note(
                        self.strings.t("permission-unavailable-profile"),
                        Duration::from_secs(3),
                    ),
                    Some(_) if self.working => self.note(
                        self.strings.t("permission-switch-running"),
                        Duration::from_secs(3),
                    ),
                    Some(permissions) if permissions.options.is_empty() => self.note(
                        self.strings.t("permission-no-presets"),
                        Duration::from_secs(3),
                    ),
                    Some(permissions) => {
                        let idx = permissions
                            .options
                            .iter()
                            .position(|o| o.id == permissions.current)
                            .unwrap_or(0);
                        let next = &permissions.options[(idx + 1) % permissions.options.len()];
                        self.send(method::PERMISSION_SET, json!({ "preset": next.id }));
                    }
                }
            }
            Key::Enter => self.submit(),
            Key::Backspace => self.composer.backspace(),
            Key::Delete => self.composer.delete(),
            Key::WordLeft => {
                self.composer.move_word_left();
            }
            Key::WordRight => {
                self.composer.move_word_right();
            }
            Key::AltD => self.composer.kill_word_forward(),
            Key::Left => {
                self.composer.move_left();
            }
            Key::Right => {
                self.composer.move_right();
            }
            // Codex/textarea semantics: Up/Down move between VISUAL
            // (soft-wrapped) rows inside the buffer; past the first/last
            // visual row (or while already browsing) they walk history.
            Key::Up => {
                if self.composer.browsing_history() || !self.composer.move_up_vis() {
                    self.composer.history_prev();
                }
            }
            Key::Down => {
                if self.composer.browsing_history() {
                    self.composer.history_next();
                } else {
                    self.composer.move_down_vis();
                }
            }
            // Transcript scroll jumps: Ctrl+Home pins the top of the
            // buffer (render clamps to max), Ctrl+End snaps to the tail.
            Key::CtrlHome => self.scroll = usize::MAX,
            Key::CtrlEnd => self.scroll = 0,
            Key::Home => self.composer.move_home(),
            Key::End => self.composer.move_end(),
            Key::Tab => self.complete_command(),
            Key::Char(text) => {
                // `?` on an empty input toggles the help menu (CC).
                if text == "?" && self.composer.is_empty() {
                    self.modal = Some(Modal::Picker {
                        kind: PickerKind::Help,
                        title: self.strings.t("help-commands-title"),
                        items: help_items(&self.strings),
                        focus: 0,
                        extras: Vec::new(),
                    });
                } else {
                    self.composer.insert_str(&text);
                }
            }
            _ => {}
        }
        // Typing anywhere near `@` triggers the one-shot `files/list` pull;
        // any edit also releases an Esc-dismissed token's dismissal.
        if self.mention_at_caret().is_some() {
            self.ensure_file_list();
        }
        if self.mention_at_caret().is_none() {
            self.file_dismissed = None;
        }
    }

    /// Bracketed-paste text: one atomic insert at the caret — a modal's
    /// text input first (question custom answer, history search), else the
    /// composer. The composer itself normalizes newlines and strips
    /// control chars.
    pub fn handle_paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        match &mut self.modal {
            Some(Modal::Question { state, .. }) => {
                state.custom.insert_str(state.custom_cursor, &text);
                state.custom_cursor += text.len();
            }
            Some(Modal::History {
                query,
                cursor,
                focus,
            }) => {
                query.insert_str(*cursor, &text);
                *cursor += text.len();
                *focus = 0;
            }
            _ => self.composer.insert_str(&text),
        }
    }

    /// Open the rewind picker: fetch user rows, fill on response.
    fn open_rewind(&mut self) {
        self.modal = Some(Modal::Rewind {
            rows: Vec::new(),
            focus: 0,
            confirm: None,
        });
        self.send(method::SESSION_ROWS, json!({}));
    }

    /// Append a submitted prompt to the shared history (file + in-memory
    /// list + composer browser). Mirrors `appendHistory` in history.ts:
    /// consecutive duplicates refresh the timestamp instead of appending.
    fn push_history(&mut self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        match self.history_entries.last_mut() {
            Some((t, ts)) if t == trimmed => *ts = now,
            _ => self.history_entries.push((trimmed.to_string(), now)),
        }
        if self.history_entries.len() > 200 {
            let overflow = self.history_entries.len() - 200;
            self.history_entries.drain(..overflow);
        }
        save_history(&self.history_entries);
    }

    /// Ctrl+R history matches (HistorySearchDialog): substring, newest
    /// first; empty query lists everything newest-first.
    pub fn history_matches(&self, query: &str) -> Vec<&(String, u64)> {
        history_matches(&self.history_entries, query)
    }

    /// `/btw` handling: `<text>` starts a thread, bare toggles the latest.
    /// `/btw` handling (Chat.tsx): `<text>` starts a thread and opens its
    /// pane once settled; bare `/btw` opens the latest thread's pane.
    fn run_btw(&mut self, input: String) {
        if !input.is_empty() {
            self.btw_pending = Some(String::new());
            self.send(method::SESSION_BTW, json!({ "text": input }));
            if self.working {
                self.note(
                    self.strings.t("btw-background-started"),
                    Duration::from_secs(4),
                );
            }
            return;
        }
        if let Some(latest) = self.btw_threads.last() {
            let id = latest.id.clone();
            self.open_btw_when_settled(id);
        } else {
            self.note(self.strings.t("btw-none-yet"), Duration::from_secs(3));
        }
    }

    /// `openBtwWhenSettled`: open now when idle, else defer to turn end.
    fn open_btw_when_settled(&mut self, id: String) {
        if self.working {
            self.btw_pending = Some(id);
            self.note(
                self.strings.t("btw-background-started"),
                Duration::from_secs(4),
            );
        } else {
            self.btw_open = Some(id);
        }
    }

    // ── `/` command + `@` file suggestion overlays (PromptInput.tsx) ──────

    /// `filterCommands`: the input's `/`-stripped text prefix-matches names;
    /// a complete parent command completes its action token instead.
    pub fn command_suggestions(&self) -> Vec<(String, String, Option<String>)> {
        let text = self.composer.text();
        if !text.starts_with('/') || text.contains('\n') {
            return Vec::new();
        }
        let source = &text[1..];
        let trimmed = source.trim();
        let mut it = trimmed.split_whitespace();
        let first = it.next().unwrap_or("");
        let rest: Vec<&str> = it.collect();
        if let Some(parent) = self
            .commands
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(first))
        {
            if !parent.subcommands.is_empty()
                && (source.ends_with(' ') || rest.is_empty() || rest.len() == 1)
            {
                let child_prefix = rest.first().map(|s| s.to_lowercase()).unwrap_or_default();
                return parent
                    .subcommands
                    .iter()
                    .filter(|sub| sub.name.to_lowercase().starts_with(&child_prefix))
                    .map(|sub| {
                        (
                            format!("{} {}", parent.name, sub.name),
                            sub.description.clone(),
                            Some(parent.name.clone()),
                        )
                    })
                    .collect();
            }
        }
        let prefix = trimmed.to_lowercase();
        self.commands
            .iter()
            .filter(|c| c.name.to_lowercase().starts_with(&prefix))
            .map(|c| (c.name.clone(), c.description.clone(), c.tag.clone()))
            .collect()
    }

    /// `mentionAtCaret`: the `@` token under the caret — start/end byte
    /// offsets plus the typed query.
    pub fn mention_at_caret(&self) -> Option<(usize, usize, String)> {
        let text = self.composer.text();
        let cursor = self.composer.cursor_offset();
        let is_boundary = |b: u8| b == b' ' || b == b'\t' || b == b'\n' || b == b'\r';
        let bytes = text.as_bytes();
        let mut start = cursor;
        while start > 0 && !is_boundary(bytes[start - 1]) {
            start -= 1;
        }
        if bytes.get(start) != Some(&b'@') {
            return None;
        }
        if bytes.get(start + 1) == Some(&b'"') {
            let close = text[start + 2..].find('"').map(|i| start + 2 + i);
            if let Some(c) = close {
                if cursor > c {
                    return None;
                }
            }
            return Some((
                start,
                close.map(|c| c + 1).unwrap_or(text.len()),
                text[start + 2..cursor.min(text.len())].to_string(),
            ));
        }
        let mut end = cursor;
        while end < bytes.len() && !is_boundary(bytes[end]) {
            end += 1;
        }
        Some((
            start,
            end,
            text[start + 1..cursor.min(text.len())].to_string(),
        ))
    }

    /// Filtered file matches: relative-path prefix OR basename match,
    /// directories first then basename alpha.
    pub fn file_matches(&self) -> Vec<String> {
        let Some((_, _, query)) = self.mention_at_caret() else {
            return Vec::new();
        };
        let at_rest = query.to_lowercase();
        let mut matches: Vec<&String> = self
            .file_list
            .iter()
            .filter(|f| {
                let lower = f.to_lowercase();
                if lower.starts_with(&at_rest) {
                    return true;
                }
                if at_rest.contains('/') {
                    return false;
                }
                lower.rsplit('/').next().unwrap_or("").starts_with(&at_rest)
            })
            .collect();
        matches.sort_by(|a, b| {
            let dir = b.ends_with('/').cmp(&a.ends_with('/'));
            if dir != std::cmp::Ordering::Equal {
                return dir;
            }
            a.rsplit('/')
                .next()
                .unwrap_or(a)
                .to_lowercase()
                .cmp(&b.rsplit('/').next().unwrap_or(b).to_lowercase())
        });
        matches.into_iter().cloned().collect()
    }

    /// The `@` overlay is live when a mention token is active, has matches,
    /// and was not Esc-dismissed.
    pub fn file_overlay_open(&self) -> bool {
        match self.mention_at_caret() {
            Some((start, _, _)) => {
                self.file_dismissed != Some(start) && !self.file_matches().is_empty()
            }
            None => false,
        }
    }

    /// The `/` overlay is live when suggestions exist and no mention token
    /// is active.
    pub fn cmd_overlay_open(&self) -> bool {
        !self.command_suggestions().is_empty() && self.mention_at_caret().is_none()
    }

    /// Fetch `files/list` once the first `@` token appears.
    fn ensure_file_list(&mut self) {
        if !self.file_requested {
            self.file_requested = true;
            self.send(method::FILES_LIST, json!({}));
        }
    }

    /// Accept a file suggestion: replace ONLY the mention token, quoting
    /// whitespace paths; a directory keeps `@dir/` open for continuation.
    fn accept_file(&mut self, file: &str) {
        let Some((start, end, _)) = self.mention_at_caret() else {
            return;
        };
        let body = if file.contains(char::is_whitespace) {
            format!("@\"{file}\"")
        } else {
            format!("@{file}")
        };
        let insert = if file.ends_with('/') {
            body
        } else {
            format!("{body} ")
        };
        let text = self.composer.text();
        let next = format!("{}{}{}", &text[..start], insert, &text[end..]);
        let at = start + insert.len();
        self.composer.set_text(&next);
        self.composer.set_cursor_offset(at);
        self.suggest_file = 0;
        self.file_dismissed = None;
    }

    fn complete_command(&mut self) {
        let text = self.composer.text();
        if !text.starts_with('/') || text.contains(' ') {
            return;
        }
        let prefix = &text[1..];
        if let Some(next) = self
            .commands
            .iter()
            .map(|c| c.name.as_str())
            .find(|n| n.starts_with(prefix))
        {
            let cmd = format!("/{next}");
            self.composer.set_text(&cmd);
            self.composer.move_end();
        }
    }

    pub fn submit(&mut self) {
        let text = self.composer.text().trim().to_string();
        if text.is_empty() {
            return;
        }
        // Submitting snaps the transcript back to the live tail.
        self.scroll = 0;
        self.composer.history_push(&text);
        self.push_history(&text);
        self.composer.clear();
        if let Some(rest) = text.strip_prefix('/') {
            let mut parts = rest.splitn(2, ' ');
            let name = parts.next().unwrap_or("");
            let input = parts.next().unwrap_or("").to_string();
            match name {
                "resume" if input.is_empty() => {
                    self.modal = Some(Modal::Picker {
                        kind: PickerKind::Resume,
                        title: "Resume".to_string(),
                        items: Vec::new(),
                        focus: 0,
                        extras: Vec::new(),
                    });
                    self.send(method::SESSION_LIST, json!({}));
                }
                "model" if input.is_empty() => {
                    self.modal = Some(Modal::Picker {
                        kind: PickerKind::Model,
                        title: "Model · step 1 of 2".to_string(),
                        items: Vec::new(),
                        focus: 0,
                        extras: Vec::new(),
                    });
                    self.send(method::MODEL_LIST, json!({}));
                }
                // Ink parity: `/thinking` toggles reasoning visibility;
                // reasoning DEPTH is chosen inside `/model` step 2, never
                // as a standalone picker.
                "thinking" if input.is_empty() => {
                    self.show_thinking = !self.show_thinking;
                }
                "preset" if input.is_empty() => {
                    self.send(method::PRESET_LIST, json!({}));
                    self.modal = Some(Modal::Picker {
                        kind: PickerKind::Preset,
                        title: "agent preset".to_string(),
                        items: Vec::new(),
                        focus: 0,
                        extras: Vec::new(),
                    });
                }
                "theme" if input.is_empty() => {
                    let names = self.themes.palettes.keys().cloned().collect::<Vec<_>>();
                    self.open_simple_picker(
                        PickerKind::Theme,
                        "theme",
                        names.into_iter().map(PickerItem::simple).collect(),
                        Vec::new(),
                    );
                }
                "lang" | "language" if input.is_empty() => {
                    let langs = if self.strings.lang == "zh" {
                        vec!["zh", "en"]
                    } else {
                        vec!["en", "zh"]
                    };
                    self.open_simple_picker(
                        PickerKind::Lang,
                        "language",
                        langs.into_iter().map(PickerItem::simple).collect(),
                        Vec::new(),
                    );
                }
                "rewind" if input.is_empty() => {
                    self.open_rewind();
                }
                "activity" if input.is_empty() => {
                    self.send(method::ACTIVITY_LIST, json!({}));
                    self.modal = Some(Modal::Picker {
                        kind: PickerKind::Activity,
                        title: "Indicator preset".to_string(),
                        items: Vec::new(),
                        focus: 0,
                        extras: Vec::new(),
                    });
                }
                "permission" | "permissions" if input.is_empty() => {
                    let options = self
                        .info
                        .permissions
                        .as_ref()
                        .map(|p| p.options.clone())
                        .unwrap_or_default();
                    if options.is_empty() {
                        self.note(
                            self.strings.t("permissions-unavailable"),
                            Duration::from_secs(3),
                        );
                    } else {
                        self.modal = Some(Modal::Picker {
                            kind: PickerKind::Permission,
                            title: self.strings.t("permission-picker-title"),
                            items: options
                                .iter()
                                .map(|o| PickerItem {
                                    id: o.id.clone(),
                                    label: if o.name.is_empty() {
                                        o.id.clone()
                                    } else {
                                        o.name.clone()
                                    },
                                    description: if o.description.is_empty() {
                                        None
                                    } else {
                                        Some(o.description.clone())
                                    },
                                    note: None,
                                })
                                .collect(),
                            focus: 0,
                            extras: options.iter().map(|o| o.id.clone()).collect(),
                        });
                    }
                }
                "btw" => {
                    self.run_btw(input);
                }
                "help" | "?" if input.is_empty() => {
                    self.modal = Some(Modal::Picker {
                        kind: PickerKind::Help,
                        title: self.strings.t("help-commands-title"),
                        items: help_items(&self.strings),
                        focus: 0,
                        extras: Vec::new(),
                    });
                }
                "exit" | "quit" => {
                    self.send(method::SHUTDOWN, json!({}));
                    self.quit = true;
                }
                _ => {
                    // Only registered names dispatch through `command/run`
                    // (bridge resolves local + plugin-external commands);
                    // an unknown `/foo` goes to the model as plain text —
                    // Ink's `tryRunCommand` → false → submitText path.
                    if self.commands.iter().any(|c| c.name == name) {
                        self.send(method::COMMAND_RUN, json!({ "name": name, "input": input }));
                    } else if self.working {
                        self.send(method::SESSION_STEER, json!({ "text": text }));
                    } else {
                        self.send(method::SESSION_PROMPT, json!({ "text": text }));
                    }
                }
            }
            return;
        }
        if self.working {
            self.send(method::SESSION_STEER, json!({ "text": text }));
        } else {
            self.send(method::SESSION_PROMPT, json!({ "text": text }));
        }
    }

    fn handle_modal_key(&mut self, key: Key) {
        // Mutations collect outbound RPCs in `send_later`; the modal borrow
        // ends before they hit the outbox.
        let mut close = false;
        let mut send_later: Vec<(&'static str, Value)> = Vec::new();
        let mut err_key: Option<&'static str> = None;
        let mut rewind_fill = false;
        let mut history_fill: Option<String> = None;
        if let Some(modal) = self.modal.as_mut() {
            match modal {
                Modal::Permission { request_id, .. } => {
                    let decision = match key {
                        Key::Enter => Some("allow"),
                        Key::Char(ref t) if t.eq_ignore_ascii_case("y") => Some("allow"),
                        Key::Char(ref t) if t.eq_ignore_ascii_case("d") => Some("deny"),
                        Key::Char(ref t) if t.eq_ignore_ascii_case("n") => Some("reject"),
                        Key::Esc => Some("cancel"),
                        _ => None,
                    };
                    if let Some(decision) = decision {
                        send_later.push((
                            method::PERMISSION_ANSWER,
                            json!({ "requestId": request_id, "decision": decision }),
                        ));
                        close = true;
                    }
                }
                Modal::Question {
                    request_id,
                    question,
                    state,
                    ..
                } => {
                    let option_rows = question.options.len();
                    let input_row = option_rows;
                    let rows_total = option_rows + 1;
                    let input_focused = state.focus == input_row;
                    match key {
                        Key::Esc | Key::CtrlC => {
                            send_later.push((method::QUESTION_CANCEL, json!({})));
                            close = true;
                        }
                        Key::Up => {
                            state.focus = (state.focus + rows_total - 1) % rows_total;
                            state.error = None;
                        }
                        Key::Down => {
                            state.focus = (state.focus + 1) % rows_total;
                            state.error = None;
                        }
                        Key::Tab if !input_focused => {
                            state.focus = input_row;
                        }
                        Key::Char(ref t) if t == " " && question.multi_select && !input_focused => {
                            if let Some(c) = state.checked.get_mut(state.focus) {
                                *c = !*c;
                            }
                        }
                        Key::Enter => {
                            let custom = state.custom.trim().to_string();
                            if input_focused {
                                if custom.is_empty() {
                                    err_key = Some("question-type-answer-first");
                                } else {
                                    let selected = if question.multi_select {
                                        checked_labels(question, state)
                                    } else {
                                        state.attached.clone().into_iter().collect()
                                    };
                                    send_later.push((
                                        method::QUESTION_ANSWER,
                                        json!({
                                            "requestId": request_id,
                                            "selected": selected,
                                            "custom": custom,
                                        }),
                                    ));
                                }
                            } else {
                                let mut selected = if question.multi_select {
                                    checked_labels(question, state)
                                } else {
                                    question
                                        .options
                                        .get(state.focus)
                                        .map(|o| vec![o.label.clone()])
                                        .unwrap_or_default()
                                };
                                if selected.is_empty() && custom.is_empty() {
                                    err_key = Some("question-select-or-answer");
                                } else {
                                    if !custom.is_empty() {
                                        selected.push(custom);
                                    }
                                    send_later.push((
                                        method::QUESTION_ANSWER,
                                        json!({
                                            "requestId": request_id,
                                            "selected": selected,
                                        }),
                                    ));
                                }
                            }
                        }
                        Key::Backspace => {
                            if state.custom_cursor > 0 {
                                let i = prev_boundary(&state.custom, state.custom_cursor);
                                state.custom.replace_range(i..state.custom_cursor, "");
                                state.custom_cursor = i;
                                if state.custom.is_empty() {
                                    state.attached = None;
                                }
                            }
                        }
                        Key::Left if input_focused => {
                            state.custom_cursor = prev_boundary(&state.custom, state.custom_cursor);
                        }
                        Key::Right if input_focused => {
                            state.custom_cursor = next_boundary(&state.custom, state.custom_cursor);
                        }
                        Key::Char(ref text) => {
                            state.custom.insert_str(state.custom_cursor, text);
                            state.custom_cursor += text.len();
                            if !question.multi_select && !input_focused {
                                state.attached =
                                    question.options.get(state.focus).map(|o| o.label.clone());
                            }
                            state.error = None;
                        }
                        _ => {}
                    }
                    if let Some(k) = err_key {
                        state.error = Some(k.to_string());
                    }
                }
                Modal::Picker {
                    kind,
                    items,
                    focus,
                    extras,
                    ..
                } => match key {
                    Key::Up => *focus = focus.saturating_sub(1),
                    Key::Down => *focus = (*focus + 1).min(items.len().saturating_sub(1)),
                    Key::Enter => {
                        let pk = *kind;
                        if let Some(item) = items.get(*focus) {
                            let (item_id, item_label) = (item.id.clone(), item.label.clone());
                            let extra = extras.get(*focus).cloned().unwrap_or_default();
                            match pk {
                                PickerKind::Resume => send_later.push((
                                    method::SESSION_RESUME,
                                    json!({ "sessionId": item_id }),
                                )),
                                PickerKind::Model => {
                                    // Step 2: fetch the route's reasoning
                                    // depths — the modal morphs into the
                                    // effort picker and stays open.
                                    self.pending_model =
                                        Some((extra.clone(), item_id.clone(), item_label.clone()));
                                    send_later.push((
                                        method::MODEL_EFFORTS,
                                        json!({ "provider": extra, "model": item_id }),
                                    ));
                                    *modal = Modal::Picker {
                                        kind: PickerKind::Effort,
                                        title: format!("Model · step 2 of 2 · {item_label}"),
                                        items: Vec::new(),
                                        focus: 0,
                                        extras: Vec::new(),
                                    };
                                }
                                PickerKind::Effort => {
                                    if let Some((provider, model, _)) = self.pending_model.take() {
                                        send_later.push((
                                            method::MODEL_SET,
                                            json!({ "provider": provider, "model": model, "effort": item_id }),
                                        ));
                                    } else {
                                        send_later.push((
                                            method::EFFORT_CYCLE,
                                            json!({ "effort": item_id }),
                                        ));
                                    }
                                    close = true;
                                }
                                PickerKind::Preset => send_later
                                    .push((method::PRESET_SET, json!({ "preset": item_id }))),
                                PickerKind::Theme => send_later
                                    .push((method::THEME_SET, json!({ "theme": item_id }))),
                                PickerKind::Lang => {
                                    send_later.push((method::LANG_SET, json!({ "lang": item_id })))
                                }
                                PickerKind::Activity => send_later
                                    .push((method::ACTIVITY_SET, json!({ "name": item_id }))),
                                PickerKind::Permission => send_later
                                    .push((method::PERMISSION_SET, json!({ "preset": extra }))),
                                PickerKind::Help => {}
                            }
                            if pk != PickerKind::Model {
                                close = true;
                            }
                        }
                    }
                    Key::Esc => {
                        if *kind == PickerKind::Effort && self.pending_model.is_some() {
                            // Step-2 Esc returns to the model list.
                            self.pending_model = None;
                            send_later.push((method::MODEL_LIST, json!({})));
                            *modal = Modal::Picker {
                                kind: PickerKind::Model,
                                title: "Model · step 1 of 2".to_string(),
                                items: Vec::new(),
                                focus: 0,
                                extras: Vec::new(),
                            };
                        } else {
                            close = true;
                        }
                    }
                    _ => {}
                },
                Modal::Rewind {
                    rows,
                    focus,
                    confirm,
                } => match key {
                    Key::Esc | Key::CtrlC => {
                        if confirm.is_some() {
                            *confirm = None;
                        } else {
                            close = true;
                        }
                    }
                    Key::Up => *focus = focus.saturating_sub(1),
                    Key::Down => *focus = (*focus + 1).min(rows.len().saturating_sub(1)),
                    Key::Enter => match *confirm {
                        Some(idx) => {
                            // Confirmed: rewind to that row; the response's
                            // `text` refills the composer for re-editing.
                            if let Some(row) = rows.get(idx) {
                                send_later
                                    .push((method::SESSION_REWIND, json!({ "seq": row.seq })));
                                rewind_fill = true;
                            }
                            close = true;
                        }
                        None => {
                            if !rows.is_empty() {
                                *confirm = Some(*focus);
                            }
                        }
                    },
                    _ => {}
                },
                Modal::History {
                    query,
                    cursor,
                    focus,
                } => {
                    // Matches recompute per keystroke (substring, newest
                    // first); field-level borrow so the modal stays live.
                    let matches: Vec<(String, u64)> = history_matches(&self.history_entries, query)
                        .iter()
                        .map(|(t, ts)| (t.clone(), *ts))
                        .collect();
                    match key {
                        Key::Esc | Key::CtrlC => close = true,
                        Key::Enter => {
                            if let Some((text, _)) = matches.get(*focus) {
                                history_fill = Some(text.clone());
                            }
                            close = true;
                        }
                        // ↓ and repeat Ctrl+R walk to the next match (CC's
                        // historySearch:next).
                        Key::Down | Key::CtrlR => {
                            *focus = if matches.is_empty() {
                                0
                            } else {
                                (*focus + 1).min(matches.len() - 1)
                            };
                        }
                        Key::Up => {
                            *focus = if matches.is_empty() || *focus == 0 {
                                matches.len().saturating_sub(1)
                            } else {
                                *focus - 1
                            };
                        }
                        Key::Backspace => {
                            if *cursor > 0 {
                                let at = prev_boundary(query, *cursor);
                                query.drain(at..*cursor);
                                *cursor = at;
                                *focus = 0;
                            }
                        }
                        Key::Left => *cursor = prev_boundary(query, *cursor),
                        Key::Right => *cursor = next_boundary(query, *cursor),
                        Key::Home => *cursor = 0,
                        Key::End => *cursor = query.len(),
                        Key::Char(ref t) => {
                            query.insert_str(*cursor, t);
                            *cursor += t.len();
                            *focus = 0;
                        }
                        _ => {}
                    }
                }
            }
        }
        if close {
            self.modal = None;
        }
        if rewind_fill {
            self.pending_rewind_fill = true;
        }
        if let Some(text) = history_fill {
            self.composer.set_text(&text);
            self.composer.move_end();
        }
        if let Some(k) = err_key {
            let text = self.strings.t(k);
            if let Some(Modal::Question { state, .. }) = self.modal.as_mut() {
                state.error = Some(text);
            }
        }
        for (m, p) in send_later {
            self.send(m, p);
        }
    }

    /// Drain queued outbound RPCs.
    pub fn drain_outbox(&mut self) -> Vec<Outbound> {
        std::mem::take(&mut self.outbox)
    }
}

/// The shared input-history file (`~/.cute-dsh-tui/history.jsonl`) — the
/// Ink frontend reads/writes the same path (history.ts).
fn history_path() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .map(|h| h.join(".cute-dsh-tui").join("history.jsonl"))
}

fn load_history() -> Vec<(String, u64)> {
    let Some(path) = history_path() else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            let text = v.get("text").and_then(Value::as_str).unwrap_or("");
            if !text.is_empty() {
                out.push((
                    text.to_string(),
                    v.get("ts").and_then(Value::as_u64).unwrap_or(0),
                ));
            }
        }
    }
    out
}

fn history_matches<'a>(entries: &'a [(String, u64)], query: &str) -> Vec<&'a (String, u64)> {
    let q = query.trim().to_lowercase();
    entries
        .iter()
        .rev()
        .filter(move |(text, _)| q.is_empty() || text.to_lowercase().contains(&q))
        .collect()
}

fn save_history(entries: &[(String, u64)]) {
    let Some(path) = history_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let body: String = entries
        .iter()
        .map(|(text, ts)| json!({ "text": text, "ts": ts }).to_string() + "\n")
        .collect();
    let _ = std::fs::write(&path, body);
}

/// Previous/next UTF-8 char boundary for the question input cursor.
fn prev_boundary(s: &str, i: usize) -> usize {
    let mut j = i.saturating_sub(1).min(s.len());
    while j > 0 && !s.is_char_boundary(j) {
        j -= 1;
    }
    j
}

fn next_boundary(s: &str, i: usize) -> usize {
    let mut j = (i + 1).min(s.len());
    while j < s.len() && !s.is_char_boundary(j) {
        j += 1;
    }
    j
}

fn checked_labels(
    question: &cdsh_bridge::proto::QuestionItem,
    state: &QuestionState,
) -> Vec<String> {
    question
        .options
        .iter()
        .enumerate()
        .filter(|(i, _)| state.checked.get(*i).copied().unwrap_or(false))
        .map(|(_, o)| o.label.clone())
        .collect()
}

fn help_items(strings: &Strings) -> Vec<PickerItem> {
    [
        ("help-shortcut-slash", "/"),
        ("help-shortcut-question", "?"),
        ("help-shortcut-verbose", "ctrl+o"),
        ("help-shortcut-context", "ctrl+t"),
        ("help-shortcut-history", "ctrl+r"),
        ("help-shortcut-interrupt", "ctrl+c"),
        ("help-shortcut-exit", "ctrl+d"),
        ("help-shortcut-redraw", "ctrl+l"),
        ("help-shortcut-show-older", "ctrl+g"),
    ]
    .iter()
    .map(|(key, shortcut)| PickerItem {
        id: shortcut.to_string(),
        label: format!("{shortcut}  {}", strings.t(key)),
        description: None,
        note: None,
    })
    .collect()
}

/// Normalized key input (the app maps crossterm `KeyEvent`s to this).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    Char(String),
    Enter,
    AltEnter,
    ShiftEnter,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    /// Alt+Up: pull the last queued message back into the input.
    AltUp,
    /// Shift+Tab cycles the session permission preset.
    ShiftTab,
    /// Ctrl+Enter interrupts the turn and delivers input+queue at once.
    CtrlEnter,
    WordLeft,
    WordRight,
    Home,
    End,
    /// Ctrl+Home/End: transcript scroll to top / snap back to the tail.
    CtrlHome,
    CtrlEnd,
    Tab,
    Esc,
    CtrlC,
    CtrlB,
    CtrlR,
    CtrlD,
    CtrlA,
    CtrlE,
    CtrlK,
    /// Ctrl+L: repaint (the help menu lists it).
    CtrlL,
    CtrlO,
    CtrlT,
    CtrlU,
    CtrlW,
    CtrlY,
    /// Alt+D: delete the word forward of the caret (emacs/codex).
    AltD,
    Other,
}

/// The path display helper (~ shortening) reused across surfaces.
pub fn shorten_home(path: &str) -> String {
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home = home.to_string_lossy().to_string();
        if path == home {
            return "~".to_string();
        }
        if let Some(rest) = path.strip_prefix(&format!("{home}/")) {
            return format!("~/{rest}");
        }
    }
    path.to_string()
}

impl PickerItem {
    pub fn simple(id: impl Into<String>) -> Self {
        let id = id.into();
        PickerItem {
            id: id.clone(),
            label: id,
            description: None,
            note: None,
        }
    }
}
