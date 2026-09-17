//! The iocraft component tree. `TuiApp` owns: the bridge event pump
//! (`use_future` over a channel fed by the blocking reader thread), the
//! animation ticker, terminal input (`use_terminal_events`), and the
//! frame assembly — banner, context summary, transcript tail, modal,
//! pending, notice, spinner, the rounded prompt box, and the status rows.

use crate::core::{Core, Key, Modal, Outbound, PickerKind};
use crate::panels;
use crate::rows;
use crate::spans::{self, Line, Span, SpanLines, Style};
use crate::{banner, chrome};
use cdsh_bridge::BridgeEvent;
use futures::channel::mpsc::UnboundedReceiver;
use futures::lock::Mutex as FutMutex;
use futures::StreamExt;
use iocraft::prelude::*;
use std::sync::Arc;
use std::time::Duration;

/// Shared handle the component reads: the core state machine plus the
/// event source and the outbound sink. `Option` fields exist so the
/// `element!` macro can `Default`-build the props before assignment.
#[derive(Default, Props)]
pub struct TuiAppProps {
    pub core: Option<Arc<std::sync::Mutex<Core>>>,
    pub events: Option<Arc<FutMutex<UnboundedReceiver<BridgeEvent>>>>,
    pub outbox: Option<futures::channel::mpsc::UnboundedSender<Outbound>>,
}

/// Map a crossterm key to the normalized `Key`.
fn map_key(k: KeyEvent) -> Key {
    if k.kind == KeyEventKind::Release {
        return Key::Other;
    }
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    let shift = k.modifiers.contains(KeyModifiers::SHIFT);
    match k.code {
        KeyCode::Char('c') if ctrl => Key::CtrlC,
        KeyCode::Char('b') if ctrl => Key::CtrlB,
        KeyCode::Char('r') if ctrl => Key::CtrlR,
        KeyCode::Char('d') if ctrl => Key::CtrlD,
        KeyCode::Char('a') if ctrl => Key::CtrlA,
        KeyCode::Char('e') if ctrl => Key::CtrlE,
        KeyCode::Char('k') if ctrl => Key::CtrlK,
        KeyCode::Char('l') if ctrl => Key::CtrlL,
        KeyCode::Char('o') if ctrl => Key::CtrlO,
        KeyCode::Char('t') if ctrl => Key::CtrlT,
        KeyCode::Char('u') if ctrl => Key::CtrlU,
        KeyCode::Char('w') if ctrl => Key::CtrlW,
        KeyCode::Char('y') if ctrl => Key::CtrlY,
        // Codex/emacs extras: Ctrl+J newline, Ctrl+H backspace,
        // Ctrl+N/P history, Alt+D delete-word-forward.
        KeyCode::Char('j') if ctrl => Key::ShiftEnter,
        KeyCode::Char('h') if ctrl => Key::Backspace,
        KeyCode::Char('n') if ctrl => Key::Down,
        KeyCode::Char('p') if ctrl => Key::Up,
        KeyCode::Char('d') if alt => Key::AltD,
        KeyCode::Left if ctrl || alt => Key::WordLeft,
        KeyCode::Right if ctrl || alt => Key::WordRight,
        KeyCode::Char('b') if alt => Key::WordLeft,
        KeyCode::Char('f') if alt => Key::WordRight,
        KeyCode::Enter if ctrl => Key::CtrlEnter,
        KeyCode::Enter if alt => Key::AltEnter,
        KeyCode::Enter if shift => Key::ShiftEnter,
        KeyCode::Enter => Key::Enter,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Delete => Key::Delete,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Up if alt => Key::AltUp,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Home if ctrl => Key::CtrlHome,
        KeyCode::Home => Key::Home,
        KeyCode::End if ctrl => Key::CtrlEnd,
        KeyCode::End => Key::End,
        KeyCode::BackTab => Key::ShiftTab,
        KeyCode::Tab if shift => Key::ShiftTab,
        KeyCode::Tab => Key::Tab,
        KeyCode::Esc => Key::Esc,
        KeyCode::Char(c) if !ctrl => Key::Char(c.to_string()),
        _ => Key::Other,
    }
}

/// The live-region chrome height: prompt box (border top+bottom + content)
/// + status rows + spinner/notice slack. Recomputed each frame — this is
/// the reserve the transcript tail must leave.
#[component]
pub fn TuiApp(mut hooks: Hooks, props: &TuiAppProps) -> impl Into<AnyElement<'static>> {
    let mut system = hooks.use_context_mut::<SystemContext>();
    let redraw = hooks.use_state(|| 0u64);
    let (cols_u16, rows_u16) = hooks.use_terminal_size();
    let cols = (cols_u16 as usize).max(20);
    // No artificial floor: a fake 24-row minimum would defeat the
    // max_height clamp when the terminal is dragged shorter.
    let rows = (rows_u16 as usize).max(4);

    let core_handle = props.core.clone().expect("core prop");
    let events_handle = props.events.clone().expect("events prop");
    let outbox_handle = props.outbox.clone().expect("outbox prop");

    /// Mutate the core + flush the outbox (shared by the pump, ticker, keys).
    fn apply(
        core: &Arc<std::sync::Mutex<Core>>,
        outbox: &futures::channel::mpsc::UnboundedSender<Outbound>,
        f: impl FnOnce(&mut Core),
    ) {
        let mut c = core.lock().expect("core lock");
        f(&mut c);
        for (m, p) in c.drain_outbox() {
            let _ = outbox.unbounded_send((m, p));
        }
    }

    // Bridge event pump: reader thread → channel → state machine.
    {
        let core = core_handle.clone();
        let outbox = outbox_handle.clone();
        let events = events_handle.clone();
        let mut redraw = redraw;
        hooks.use_future(async move {
            loop {
                let ev = {
                    let mut rx = events.lock().await;
                    rx.next().await
                };
                match ev {
                    Some(BridgeEvent::Frame(frame)) => {
                        apply(&core, &outbox, |c| c.handle_frame(frame));
                    }
                    Some(BridgeEvent::Stderr(line)) => {
                        apply(&core, &outbox, |c| c.note_stderr_pub(line));
                    }
                    Some(BridgeEvent::Exited(code)) => {
                        apply(&core, &outbox, |c| c.bridge_exit = Some(code));
                        break;
                    }
                    None => break,
                }
                redraw += 1;
            }
            redraw += 1;
        });
    }

    // Animation ticker: intro shimmer + spinner/activity frames. Only mark
    // a repaint when `tick` actually has something animating — otherwise
    // the whole canvas rebuilds 16×/s idle (the earlier hot-loop).
    {
        let core = core_handle.clone();
        let outbox = outbox_handle.clone();
        let mut redraw = redraw;
        hooks.use_future(async move {
            loop {
                smol::Timer::after(Duration::from_millis(60)).await;
                let needs = {
                    let mut c = core.lock().expect("core lock");
                    let needs = c.tick();
                    for (m, p) in c.drain_outbox() {
                        let _ = outbox.unbounded_send((m, p));
                    }
                    needs
                };
                if needs {
                    redraw += 1;
                }
            }
        });
    }

    // Terminal input → the normalized key surface. Every handled key bumps
    // `redraw` — iocraft only repaints on `use_state` change, so without
    // this the composer updates but the screen stays stale.
    {
        let core = core_handle.clone();
        let outbox = outbox_handle.clone();
        let mut redraw = redraw;
        hooks.use_terminal_events(move |event| {
            match event {
                TerminalEvent::Key(key) => {
                    let mapped = map_key(key);
                    if mapped != Key::Other {
                        apply(&core, &outbox, |c| c.handle_key(mapped));
                        redraw += 1;
                    }
                }
                // Bracketed paste lands as one atomic insert — codex
                // treats the whole chunk as a single edit (no per-key
                // re-render, no accidental Enter-as-submit inside).
                TerminalEvent::Paste(text) => {
                    apply(&core, &outbox, |c| c.handle_paste(&text));
                    redraw += 1;
                }
                // Mouse wheel scrolls the transcript viewport (the alt
                // screen has no real scrollback — scrolling is virtual,
                // like codex's transcript scroll).
                TerminalEvent::FullscreenMouse(e) => match e.kind {
                    MouseEventKind::ScrollUp => {
                        apply(&core, &outbox, |c| c.scroll_by(3));
                        redraw += 1;
                    }
                    MouseEventKind::ScrollDown => {
                        apply(&core, &outbox, |c| c.scroll_by(-3));
                        redraw += 1;
                    }
                    _ => {}
                },
                _ => {}
            }
        });
    }

    // Assemble the frame.
    let mut core = core_handle.lock().expect("core lock");
    let palette = core.themes.active();
    let t_ms = core.t0.elapsed().as_millis() as f64;
    let now_ms = core
        .turn_start
        .map(|t| t.elapsed().as_millis() as u64)
        .unwrap_or(0);

    if core.quit || core.bridge_exit.is_some() {
        system.exit();
    }

    // The transcript is fully virtual (Ink ScrollBox semantics): the
    // bounded deque keeps history, the budget trim shows the tail, and
    // nothing writes to real scrollback — fullscreen mode leaves the
    // alt-screen on exit. A plain-text dump lands in scrollback on quit
    // (see main.rs) so the session leaves a record.

    // ── top region: banner + context + transcript tail + panels ──
    let mut top: Vec<Line> = Vec::new();
    let btw_thread = core
        .btw_open
        .as_ref()
        .and_then(|id| core.btw_threads.iter().find(|t| &t.id == id));
    if let Some(thread) = btw_thread {
        // An open btw pane replaces the transcript view (BtwPane.tsx).
        top.extend(panels::btw_pane(
            thread,
            cols,
            &palette,
            &core.strings,
            core.verbose,
        ));
    } else {
        // The banner stays at the top of the scroll region like Ink's
        // LogoHeader inside ScrollBox: when the transcript fills the
        // viewport the budget trim scrolls it away naturally — no
        // scrollback print, so it can't duplicate or ghost.
        top.extend(banner::header_lines(
            &core.version,
            cols,
            t_ms,
            &palette,
            &core.strings,
        ));
        // The loaded-context panel is query-only (Ctrl+T): no always-on
        // summary line; when open it renders the expanded group listing.
        if core.context_open {
            if let Some(ctx) = &core.context {
                top.extend(panels::context_summary(ctx, true, &palette, &core.strings));
            }
        }
        top.push(Vec::new());
        let mut first = true;
        for item in core.proj.items.iter() {
            // `/thinking` hides reasoning rows (Ink's thinkingVisible).
            if !core.show_thinking && matches!(item, crate::project::Item::Reasoning { .. }) {
                continue;
            }
            top.extend(rows::render_item(
                item,
                &palette,
                &core.strings,
                cols,
                core.verbose,
                false,
                now_ms,
                first,
            ));
            first = false;
        }
    }

    // Modal panel — remembers where its text-input cursor lands, in
    // absolute `top` rows, so the hardware cursor can follow it.
    let mut modal_cursor: Option<(u16, u16)> = None;
    if let Some(modal) = &core.modal {
        let modal_start = top.len();
        let (lines, cur) = modal_lines(modal, cols, &palette, &core);
        if let Some((cx, cy)) = cur {
            modal_cursor = Some((cx, (modal_start + cy as usize) as u16));
        }
        top.extend(lines);
    }

    // Suggestion overlays sit between the transcript and the input box
    // (PromptInput renders CommandSuggestions/FileSuggestions above the
    // bordered input). `@` file completion wins over `/` when both could
    // be open (a mid-message mention).
    if core.file_overlay_open() {
        top.extend(panels::file_suggestions(
            &core.file_matches(),
            core.suggest_file,
            cols,
            &palette,
            &core.strings,
        ));
    } else if core.cmd_overlay_open() {
        top.extend(panels::command_suggestions(
            &core.command_suggestions(),
            core.suggest_cmd,
            &core.composer.text(),
            cols,
            &palette,
            &core.strings,
        ));
    }

    // Live goal + todo tree (GoalTodoPanel) — above the prompt, below the
    // transcript; renders nothing while both slots are empty.
    top.extend(chrome::goal_todo_lines(
        core.info.goal.as_ref(),
        &core.info.todos,
        &palette,
    ));

    // Pending user messages while working.
    top.extend(chrome::pending_lines(
        &core.info.pending,
        &palette,
        &core.strings,
    ));

    // Transient notice.
    if let Some((text, _)) = &core.notice {
        top.push(spans::truncate(
            &[Span::styled(
                text.clone(),
                Style {
                    italic: true,
                    dim: true,
                    ..Style::plain()
                },
            )],
            cols,
        ));
    }

    // Working spinner row.
    if core.working {
        let thinking = if core.thinking.is_some() {
            Some(chrome::ThinkingStatus::Thinking)
        } else {
            core.thought_ms.map(chrome::ThinkingStatus::Done)
        };
        top.push(Vec::new());
        top.push(chrome::spinner_row(
            &core.verb,
            spinner_mode(&core),
            now_ms,
            core.info.response_chars,
            thinking,
            None,
            cols,
            t_ms,
            &palette,
            &core.strings,
        ));
        // The working-activity preset line under the spinner.
        if let Some(name) = &core.info.activity_frames {
            let mut row = chrome::activity_row(Some(name), core.activity_seed, t_ms, &palette);
            row.extend(
                core.info
                    .activity
                    .as_ref()
                    .map(|a| a.line.clone())
                    .map(|l| vec![Span::styled(l, Style::dim())])
                    .unwrap_or_default(),
            );
            top.push(row);
        }
    }

    // ── prompt (codex-style borderless composer, › prefix, hardware caret) ──
    let (mut prompt_rows, composer_cursor) = prompt_lines(&mut core, cols);
    // +2: the slab's blank padding rows above and below the content.
    let prompt_height = (prompt_rows.len() + 2) as u16;

    // ── status rows: context bar + byline + hint ──
    let mut status: Vec<Line> = Vec::new();
    if core.info.context_bar_enabled {
        if let Some(window) = core.info.context_window {
            let used = core
                .info
                .usage
                .map(|u| u.input + u.cache_read + u.cache_write)
                .unwrap_or(0);
            status.push(chrome::context_bar(
                &core.info.context_segments,
                used,
                window,
                cols - 4,
            ));
        }
    }
    let mut left = chrome::status_left(
        &core.info.model,
        core.info.agent_preset.as_deref(),
        core.info.effort.as_deref(),
        &palette,
    );
    // No idle hint row (`? 查看快捷键` removed — `/help` owns discovery);
    // while a turn runs, the interrupt affordance rides on the byline.
    if core.working {
        left.push(Span::styled(
            format!(" · {}", core.strings.t("status-hint-interrupt")),
            Style {
                fg: palette.get("inactiveShimmer"),
                ..Style::plain()
            },
        ));
    }
    status.push(left);

    // Model/effort ignition: sweep a glimmer across the composer's first
    // row and the status byline for ~1.2s after a tier change (codex
    // effort-ignition parity — first observation only set the baseline).
    if let Some(ms) = core.ignite_ms() {
        let base = palette.rgb("claude").unwrap_or(crate::assets::BRAND);
        let hi = palette.rgb("claudeShimmer").unwrap_or(crate::assets::ICE);
        if let Some(first) = prompt_rows.first_mut() {
            *first = banner::sweep(&spans::line_text(first), ms, base, hi, 40.0);
        }
        let left_idx = status.len().saturating_sub(2);
        if let Some(row) = status.get_mut(left_idx) {
            *row = banner::sweep(&spans::line_text(row), ms, base, hi, 40.0);
        }
    }

    // Soft-wrap every logical row to the terminal width, then bound the top
    // region so the whole frame fits the viewport: the transcript tail
    // survives (the banner scrolls off first — same as Ink's ScrollBox
    // pushing the header away).
    let mut top = spans::wrap_all(&top, cols);
    // The slab holds the composer + its two padding rows; the footer
    // (status rows) sits below it. Together they bound the transcript.
    let slab_height = prompt_height;
    let budget = rows.saturating_sub(slab_height as usize + status.len());
    // Transcript scroll: `scroll` counts rows hidden below the view; a
    // growing `top` while scrolled bumps the offset so the view pins the
    // same rows (streaming doesn't drift the viewport).
    if core.scroll > 0 && top.len() > core.last_top_len {
        core.scroll = core.scroll.saturating_add(top.len() - core.last_top_len);
    }
    core.last_top_len = top.len();
    core.scroll = core.scroll.min(top.len().saturating_sub(budget));
    let end = top.len().saturating_sub(core.scroll);
    let cut = end.saturating_sub(budget);
    if cut > 0 || end < top.len() {
        top = top[cut..end].to_vec();
    }
    // Hardware cursor (codex-style real caret): modal text inputs win;
    // otherwise the composer. The modal row was recorded pre-trim, so
    // subtract the budget cut; a scrolled-off modal hides the cursor.
    let cursor = match modal_cursor {
        Some((x, y)) if y as usize >= cut => Some((x, y - cut as u16)),
        Some(_) => None,
        None => Some((
            composer_cursor.0,
            // Bottom-anchored: footer sits under the slab, so the
            // composer's row is `rows - footer - slab + 1` (skipping the
            // slab's top padding row).
            rows.saturating_sub(status.len() + slab_height as usize) as u16 + 1 + composer_cursor.1,
        )),
    };
    system.set_cursor_position(cursor);

    // Codex-style bottom pane: the composer + status byline sit inside one
    // solid dark slab (container `background_color` fills the whole rect —
    // padding, blank rows and all), with a row of breathing room above
    // and below the content.
    // Hard-clamp the canvas to the terminal height so layout never exceeds
    // the viewport (which would desync the hardware-cursor row math).
    // Codex-style bottom pane: the composer alone sits in a solid dark
    // slab (with a row of padding inside); the status byline lives below
    // it on the normal background.
    let chrome_bg = Color::Black;
    element! {
        View(flex_direction: FlexDirection::Column, width: 100pct, height: rows as i32, overflow: Overflow::Hidden) {
            // The transcript region grows to fill, pinning the slab +
            // footer to the screen bottom like codex's bottom pane.
            View(flex_grow: 1.0_f32, flex_shrink: 1.0_f32, overflow: Overflow::Hidden) {
                SpanLines(lines: top)
            }
            View(flex_shrink: 0.0, background_color: chrome_bg) {
                View(flex_direction: FlexDirection::Column) {
                    SpanLines(lines: vec![Vec::new()])
                    SpanLines(lines: prompt_rows)
                    SpanLines(lines: vec![Vec::new()])
                }
            }
            View(padding_left: 2, flex_shrink: 0.0) {
                SpanLines(lines: status)
            }
        }
    }
}

fn spinner_mode(core: &Core) -> chrome::SpinnerMode {
    if core.info.active_tool_count > 0 {
        chrome::SpinnerMode::ToolUse
    } else if core.thinking.is_some() {
        chrome::SpinnerMode::Thinking
    } else {
        match core.info.spinner_mode.as_deref() {
            Some("requesting") => chrome::SpinnerMode::Requesting,
            Some("tool-use") => chrome::SpinnerMode::ToolUse,
            Some("tool-input") => chrome::SpinnerMode::ToolInput,
            Some("thinking") => chrome::SpinnerMode::Thinking,
            _ => chrome::SpinnerMode::Responding,
        }
    }
}

/// Modal → panel lines (approval/question/picker/help).
/// Returns the block's lines plus an optional hardware-cursor target as
/// `(column, row)` relative to the block's first row — `Some` only for
/// modals that own a text input.
fn modal_lines(
    modal: &Modal,
    cols: usize,
    palette: &crate::theme::Palette,
    core: &Core,
) -> (Vec<Line>, Option<(u16, u16)>) {
    let (lines, cursor) = match modal {
        Modal::Permission {
            tool_name,
            reason,
            call_id,
            queued,
            ..
        } => (
            panels::approval_panel(
                tool_name,
                reason.as_deref(),
                call_id.as_deref(),
                *queued,
                cols,
                palette,
                &core.strings,
            ),
            None,
        ),
        Modal::Question {
            question,
            position,
            total,
            state,
            ..
        } => panels::question_panel(
            question,
            *position,
            *total,
            state,
            cols,
            palette,
            &core.strings,
        ),
        Modal::Picker {
            kind,
            title,
            items,
            focus,
            ..
        } => {
            let color = match kind {
                PickerKind::Help => "claude",
                _ => "permission",
            };
            (
                panels::picker_panel(title, items, *focus, cols, palette, &core.strings, color),
                None,
            )
        }
        Modal::Rewind {
            rows,
            focus,
            confirm,
        } => (
            panels::rewind_panel(rows, *focus, *confirm, cols, palette, &core.strings),
            None,
        ),
        Modal::History {
            query,
            cursor,
            focus,
        } => {
            let matches: Vec<(String, u64)> = core
                .history_matches(query)
                .iter()
                .map(|(t, ts)| (t.clone(), *ts))
                .collect();
            panels::history_panel(
                query,
                *cursor,
                &matches,
                *focus,
                cols,
                palette,
                &core.strings,
            )
        }
    };
    (lines, cursor)
}

/// The prompt box's inner rows plus the hardware-cursor target
/// `(column, row)` relative to the first prompt row. `❯ ` + composer
/// text; the caret is the terminal's own (codex-style: it blinks, and
/// IME preedit paints at the physical cursor position).
fn prompt_lines(core: &mut Core, cols: usize) -> (Vec<Line>, (u16, u16)) {
    // `❯ ` prefix is 2 cells; keep one spare for the EOL caret.
    let inner_width = cols.saturating_sub(3).max(1);
    let prefix_w = crate::spans::text_width(&format!("{} ", rows::POINTER));
    if core.composer.is_empty() {
        let mut line: Line = vec![Span::styled(
            format!("{} ", rows::POINTER),
            Style {
                dim: core.working,
                ..Style::plain()
            },
        )];
        if core.btw_open.is_some() {
            line.push(Span::styled(
                core.strings.t("btw-placeholder"),
                Style::dim(),
            ));
        } else {
            line.push(Span::styled(
                core.strings.t("prompt-placeholder"),
                Style::dim(),
            ));
        }
        return (vec![line], (prefix_w as u16, 0));
    }
    let wrapped = core.composer.wrapped(inner_width);
    let mut out: Vec<Line> = Vec::new();
    for (i, span) in wrapped.spans.iter().enumerate() {
        let text = core.composer.line(span.line)[span.start..span.end].to_string();
        let mut row: Line = vec![Span::styled(
            if i == 0 {
                format!("{} ", rows::POINTER)
            } else {
                "  ".to_string()
            },
            // Ink's `❯` is default-colored and dims while a turn runs.
            Style {
                dim: core.working,
                ..Style::plain()
            },
        )];
        row.push(Span::plain(text));
        out.push(row);
    }
    let cursor = (
        (prefix_w + wrapped.cursor.1) as u16,
        wrapped.cursor.0 as u16,
    );
    (out, cursor)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_props() -> TuiAppProps {
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let (out_tx, _out_rx) = futures::channel::mpsc::unbounded();
        let core = Core::new();
        TuiAppProps {
            core: Some(Arc::new(std::sync::Mutex::new(core))),
            events: Some(Arc::new(FutMutex::new(rx))),
            outbox: Some(out_tx),
        }
    }

    #[test]
    fn renders_prompt_box_and_status() {
        let props = test_props();
        smol::block_on(async {
            let mut el = element!(TuiApp(
                core: props.core.clone(),
                events: props.events.clone(),
                outbox: props.outbox.clone(),
            ));
            let mut canvas_stream = el.mock_terminal_render_loop(MockTerminalConfig::default());
            let canvas = canvas_stream.next().await.unwrap();
            let text = canvas.to_string();
            eprintln!("--- CANVAS ---\n{text}\n--- END ---");
            assert!(text.contains('›') || text.contains("CuteDshTui"));
        });
    }
}
