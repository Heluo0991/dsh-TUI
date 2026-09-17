# Current maintenance state

Run `pnpm agent:status` before relying on any Git, version, tag, or remote
state. Do not write commit hashes or package versions into this file.

## Active work

DSH `0.1.5-rc.2` upgrade + Rust frontend bridge (verified, uncommitted):

- Bundled DSH deps moved to `0.1.5-rc.2`; `src/` adapted to the rc.2
  session/persistence/agent/preset/approval/question surfaces (build green).
- Peer-graph fix that mattered at runtime: our cordis pins were `^4.0.1`
  while `@deepseek-ai/dsh@0.1.5-rc.2` pulls `^4.0.2`, forking dsh-tools into
  two instances — `TOOL_RUNTIME_SCHEDULER` symbols mismatched and every tool
  call died with `.prepare` on undefined. cordis/include/loader pins now
  match dsh's (`^4.0.2` / `^1.0.7` / `^1.0.3`).
- Profile manifests now carry `patchReload: "startup"` (all shipped rc.2
  templates use it): the `live` default recursively chokidar-watches the
  profile dir — node_modules included — and exhausts Linux inotify budgets,
  killing the process with ENOSPC. `ensureProfile` runs on every launch so
  existing profiles migrate; an explicit `live` choice is preserved.
- `cordis.patch.yml` rewritten for rc.2 (`personaPrefix`, preset-scoped
  layering, no legacy `disabled` rows); `cordis.yml`'s removed
  `dsh-agent-spine-demo` kernel was inlined as explicit rc.2 rows.
- `src/bridge.ts` serves the `cdsh-bridge/1` NDJSON protocol
  (`CUTE_DSH_TUI_FRONTEND=bridge`); `rust/` workspace (cdsh-composer,
  cdsh-bridge, cdsh-tui) compiles, tests pass, and the launcher execs a
  `cdsh-tui` binary when present (`CDSH_TUI_BIN` override,
  `CUTE_DSH_TUI_FRONTEND=ink` forces the legacy Ink path).
- `scripts/verify-bridge.mjs` covers the wire contract.
- Real-TTY smoke (`script -qc` pty): Rust path booted, prompt submitted,
  streamed a reply, ran `bash pwd` end-to-end, clean shutdown; the Ink
  fallback also boots, renders the question panel, and exits clean.
- Dev-loop: `CUTE_DSH_TUI_DEV_PATH=$PWD node cute-dsh-tui.js` links the
  profile to the working tree once; afterwards plain `node cute-dsh-tui.js`
  keeps using the link.

Rust frontend is now an `iocraft` component tree (Ink-style declarative
layout, not the old hand-rolled renderer):

- `initialize` returns a `ui` bootstrap: theme palettes (built-ins + user
  themes), the bilingual string dictionary, spinner verbs, the loaded-context
  snapshot, and the app version; `ui/context`, `ui/lang`, `ui/theme`
  notifications keep them live. `session/event` frames can carry a `view`
  field with the tool's `presentCall`/`presentResult` output so tool cards
  stay tool-owned.
- `cdsh-tui` modules: `core.rs` (bridge/key state machine, bridge-agnostic),
  `app.rs` (iocraft component: event pump + 60ms ticker + key routing),
  `banner.rs` (mascot + Messages bigfont + glimmer sweep), `rows.rs`
  (transcript rows), `chrome.rs` (spinner/status/context bar), `panels.rs`
  (approval/question/picker/context), `markdown.rs`, `spans.rs` (styled
  spans → iocraft elements + ANSI), `theme.rs`/`i18n.rs`/`assets.rs`.
- `view.rs`/`markup.rs` (hand renderer) removed; `project.rs` stays the
  projection layer and now carries `call_view`/`result_view` per tool item.
- `Bridge` is `&self`-shareable (`take_rx`, atomic request ids) so the
  writer thread owns it while the pump feeds a futures channel.
- iocraft notes learned the hard way: `element!` builds props via
  `Default` + per-field `.into()` (props must derive `Default + Props` and
  own their data — no borrowed children); components take exactly
  `(hooks, props)`; `system.exit()` ends the loop; `ignore_ctrl_c()` is
  required since the app handles Ctrl+C itself; `use_output().print()` is
  the Ink-`Static` analogue for scrollback.
- Scrollback sealing: transcript items that reached a terminal state and
  sit ≥40 rows above the live tail print permanently above the live region
  (`sealed_upto` tracks an absolute index over `proj.evicted` so deque
  eviction can't desync). Running tools and streaming blocks stay live.
- Feature-parity pass landed: double-Esc rewind picker (`session/rows` +
  `session/rewind`, rows = human `user/message` events filtered like the
  transcript), Ctrl+R history search over the shared
  `~/.cute-dsh-tui/history.jsonl` (newest-first substring match, repeat
  Ctrl+R = next match, relative ages), `/btw` side conversations
  (`session/btw` defers while working like Ink's `btwPendingId`,
  `btw/threads` notifications carry serialized rows, the open pane takes
  the composer: Enter submits follow-ups, Esc/Ctrl+B back, Ctrl+C cancels),
  `/activity` and `/permission` pickers (`activity/list`+`activity/set`,
  `permission/set` from `SessionInfo.permissions.options`), Alt+Up pulls
  the last queued message back (`pending/remove` + composer fill), and the
  GoalTodoPanel tree (`goal`/`todos` on `SessionInfo`, rounds badge +
  blocked reason).
- `docs/bridge-protocol.md` documents the `cdsh-bridge/1` wire.
- A release build lands in `bin/cdsh-tui` (gitignored — not shipped in the
  npm `files`; published installs fall back to Ink unless a binary is
  packaged separately). Launcher preference order: `CDSH_TUI_BIN` → `bin/`
  → `rust/target/release` → `rust/target/debug`.

- Prompt overlays: `/` command suggestions (filterCommands incl. parent
  subcommands, Enter runs the selection, Tab fills `/name `, Esc clears)
  and `@` file suggestions (mentionAtCaret token, `files/list` one-shot,
  basename+path-prefix match, dirs first, `@"quoted"` insertion, Esc
  dismisses only that token) — both rendered above the prompt in the
  CommandSuggestions/FileSuggestions layout.
- Input semantics completed: `?` on empty input opens help, Shift+Tab
  cycles the permission preset (with the three guard notices), Ctrl+Enter
  interrupt-sends (`session/interrupt` with pending texts + input),
  Alt+Up pulls the last queued message back, Esc while working with a
  non-empty queue interrupt-delivers it, `❯` dims while working, and the
  pending block groups `⚡ steer`/`⏳ followup` with the `Alt+↑` hint.
- The prompt box draws Ink's actual chrome: top/bottom `─` rules
  (`promptBorder` color), `❯ ` prefix, invert block caret — not a full
  four-sided border.

- Two real bugs found via live WezTerm capture (`wezterm cli get-text
  --escapes`): (a) iocraft's canvas writer only switches SGR on cells that
  have a character — a styled cell (invert caret, bg) followed by the
  row's empty tail leaves `7m`/bg active and paints the rest of the row;
  every invert caret site now appends a plain `" "` span to force the
  reset emission. This was the full-width white bar in the prompt.
  (b) The 60ms ticker bumped `redraw` unconditionally — 16fps full-canvas
  rebuilds idle (~10–56% CPU); `tick()` now returns whether anything
  animates (working spinner / banner intro / notice expiry) and the pump
  only repaints then (~2%).
- Dead-code sweep: removed `dirty` flag + 16 write-only assignments, the
  never-producible `Key::Paste` variant (iocraft has no paste event),
  `Item::User.seq` (rewind uses `RewindRowInfo.seq`), dead helpers
  (`now_ms_wall`, `has_text`, `blank`, `indent`, `fg/bg/accent` builders,
  `PALE`, `Accent::Ok`), stale `#[allow(dead_code)]` on used items, and
  `Palette.name` (Themes owns the active name). Wired Ctrl+L → repaint
  (help listed it unmapped). BUG found while sweeping: unknown `/foo`
  was sent to `command/run` and dropped — now falls through to the model
  like Ink's `tryRunCommand → false → submitText`.
- Declutter pass (visual parity with Ink): the banner now seals into
  scrollback when the first row arrives instead of pinning the live
  region (Ink mounts LogoHeader inside the ScrollBox); the loaded-context
  summary only renders while the transcript is empty (Ink gates on
  `rows.length === 0`); `❯` is flush-left, default-colored, and dims
  while working; the status hint is 2-indent (the extra inner pad
  doubled it); `status_row` truncates the right group first with a 1-cell
  gap (Ink flexShrink=2) instead of colliding when left+right overflow;
  picker titles match Ink literally (`Resume`, `Model · step 1 of 2`,
  `Indicator preset`, `effort-picker-title`, `help-commands-title`);
  hardcoded English notes moved to i18n keys (`exit-ctrl-c-again`,
  `resume-none-in-cwd`, `permissions-unavailable`, new
  `model-picker-none` key added to i18n.ts).
- REGRESSION FIX: the `use_terminal_events` key handler mutated core via
  `apply()` but never bumped the `redraw` state — iocraft only repaints
  on `use_state` change, so typed text reached the composer but the
  screen stayed stale (invisible input; submit still worked). The
  handler now bumps `redraw` like the bridge pump does.
- The banner-seal-via-`stdout.print` approach was REVERTED: repeated
  `session/reset` re-armed `banner_pending` and printed the wordmark
  ~5×, and `use_output().print` while the live region shrank left ghost
  rows (duplicated hint line, bleed-through text). The banner now stays
  in the live scroll region permanently (exactly Ink's LogoHeader-inside
  -ScrollBox) and the budget trim scrolls it off the top when the
  transcript fills the viewport. `banner_pending` removed entirely;
  `intro_running` reverted to time-based.
- Statusline decluttered to codex density: dropped the `CuteDshTui`
  brand (banner already shows it), the `缓存 N%` cache-rate field, the
  `in→out` token counters, and the session title from the right group —
  all remain queryable via `/status`, `/cost`, `/tokens`. Then per user
  request dropped `tps` (gauge/sparkline/peak helpers), the permission
  preset, and the whole right group (`branch · dir`) too — the status
  row is now just `model · preset · effort`; the `?`-hint row stays as
  the affordance. Dead helpers removed: `status_right`, `status_row`,
  `tps_gauge`, `tps_sparkline`, `speed_style`, `permission_label`,
  `basename`, `BLOCKS`/`HBLOCKS`/`GAUGE_*`/`TRACK` consts.
- Header declutter: the `▶ 已加载上下文` summary line no longer renders
  at all — Ctrl+T now opens the expanded context panel directly on
  demand (query-only surface); the `提示:` tips moved below the
  `探索未至之境` greeting per user spec.
- Switched to fullscreen (alt screen): the inline renderer's row-diff
  anchoring can't survive WezTerm's resize reflow — every drag dumped
  torn copies of the frame into scrollback (canvas rows physically
  pushed by the terminal; nothing an inline app writes can prevent it).
  Alt screen has no scrollback, so resize is iocraft's clean
  clear+MoveTo(0,0)+full-rewrite — codex does fullscreen for the same
  reason. Consequences: the scrollback-seal mechanism (`use_output()
  .print`, `sealed_upto`, `proj.evicted`, `item_terminal`) was removed —
  the transcript is fully virtual like Ink's ScrollBox; on exit
  `Core::transcript_dump` prints the transcript once to real scrollback
  so the session leaves a record; non-TTY stays on inline render_loop.
- iocraft is VENDORED at `rust/vendor/iocraft` (workspace
  `[patch.crates-io]`) for the codex-parity composer: real hardware
  cursor (`SystemContext::set_cursor_position` → backend `set_cursor` =
  `MoveTo`+`Show`/`Hide` applied after each frame write), the new
  `TerminalEvent::Paste` + bracketed-paste enable/disable, and
  `DISAMBIGUATE_ESCAPE_CODES` for distinct Shift+Enter. All fake
  invert-block carets removed; `prompt-placeholder` i18n key shows on
  empty input (safe now: IME preedit follows the real cursor). Keys:
  Ctrl+J newline, Ctrl+H backspace, Ctrl+N/P history, Alt+D
  kill-word-forward (new `Composer::kill_word_forward`),
  bracketed paste → `Core::handle_paste` (modal text inputs route
  first), Up/Down walk history once the caret can't move further.
  `vendor/` must ship with the repo or `cargo build` breaks on a fresh
  clone. Wheel scrolls the transcript virtually — `FullscreenMouse`
  ScrollUp/Down events adjust `Core::scroll` (rows hidden below the
  view; growth while scrolled bumps the offset so the view pins the same
  rows; submit/`session/reset` snap to the tail).
- `/model` is now the Ink two-stage flow: model list → `model/efforts
  {provider,model}` → effort picker (`Model · step 2 of 2`) →
  `model/set {provider,model,effort}`; Esc in step 2 returns to step 1;
  empty efforts switch with the route default. The standalone
  `/effort|think|thinking` → effort-picker binding was removed (it sent
  `model/efforts` with empty params — always errored); `/thinking` now
  toggles reasoning visibility (`Core::show_thinking`, Ink's
  `thinkingVisible` parity), filtered at render in `app.rs`. New wire
  type `EffortInfo {id,name,description}` in `cdsh-bridge::proto`.
- Banner header shed the `model · effort` and `~/cwd` lines (the footer
  byline under the composer already shows them); the tagline + tip row
  are flush-left English (`Explore the uncharted!`, `Tip: /model to
  switch model …`).
- Codex-parity composer finish: borderless (Ink's `─` rules removed),
  the composer alone sits in a full-width `Color::Black` slab with a
  padding row inside each edge — bottom-anchored via `flex_grow` on the
  transcript region — while the status byline/`?` hint render BELOW the
  slab on normal background (codex keeps the footer outside the block),
  `›` pointer (`rows::POINTER`, also the transcript user-echo glyph),
  and effort ignition — `Core::last_tier`/`ignite_at` watch
  `(model, effort)`, and a change replays `banner::sweep` across the
  composer's first row + status byline for `IGNITE_MS` (1.2s); the
  first observation only sets the baseline. Cursor-row math caveat:
  empty `Line`s (`Vec::new()`) layout as height-0 rows, so `SpanLines`
  substitutes a blank span to keep `lines.len()` == rendered rows —
  the hardware-cursor y depends on that invariant.

Remaining before this lands: multi-platform binary packaging for
published installs (npm `files`/`optionalDependencies` strategy), and
review of the full dirty diff.

## Manual follow-up

- In a real TTY, verify `/btw <question>` while the main agent is occupied by
  a command that runs for roughly 30 seconds. The headless regression covers
  dispatch and view deferral, but not this live terminal acceptance case.

## Documentation migration

`docs/pending-issues.md` remains a preserved historical handoff. New current
work belongs here; keep the pending-issues file focused on backlog/history and
do not update its old Git snapshot as if it were live state.
