# `cdsh-bridge/1` — the Rust frontend protocol

`cute-dsh-tui` can drive the bundled DSH runtime through a narrow
line-delimited JSON-RPC channel instead of rendering the Ink tree. The
TypeScript side (`src/bridge.ts`) owns agents, tools, sessions, permissions,
approvals, and questions; the Rust frontend (`rust/crates/cdsh-tui`) owns
terminal input and presentation.

## Transport

- One JSON object per line on the child's **stdin/stdout**. Stdout carries
  only protocol frames; diagnostics go to stderr (the plugin redirects
  `console.*` there while the bridge is up).
- Framing is `JsonRpcLineTransport` from `dsh-sdk-protocol` (same shape as
  the official `sdk-jsonrpc-server` row): `{"jsonrpc":"2.0",...}` request /
  response / notification objects.
- The launcher hands the bridge spec to `cdsh-tui` through env:
  `CDSH_BRIDGE_COMMAND` + `CDSH_BRIDGE_ARGS` (JSON argv). The Rust side
  spawns it as a child; when no binary is present the launcher runs the
  bundled runtime directly with `CUTE_DSH_TUI_FRONTEND=ink`.
- `CUTE_DSH_TUI_FRONTEND=bridge` selects bridge mode on the plugin side;
  `CDSH_TUI_BIN` overrides the binary path.

## Handshake

1. `cdsh-tui` spawns the bridge command.
2. Server→client notification `bridge/hello` `{protocolVersion, serverName,
   serverVersion}` — always the first frame.
3. Client→server `initialize` `{clientInfo, resume?}` → result
   `{protocolVersion, serverInfo, session, commands, ui}`. `resume` is a
   `ResumeIntent`: `{id}` or `{fork: id}`.
   - `session`: the current `SessionInfo` snapshot (model/provider/cwd/
     git/effort/tokens/working/pending/permissions/todos/goal/activity/
     activityFrames/contextSegments/contextBarEnabled/lang/agentPreset).
   - `commands`: the local slash-command table (`name`, `description`,
     `external`, `tag`, `subcommands`).
   - `ui`: the frontend bootstrap — `{lang, theme: {name, palette},
     themes: [{name, palette, custom?}], strings, verbs}` — theme palettes
     are `{key: "rgb(r,g,b)" | "ansi:name"}` maps, `strings` the bilingual
     dictionary, `verbs` the spinner verbs.
4. Replayed state: `session/reset` `{sessionId}` then `session/event`
   frames with `replay: true`, interleaved `stream/frame`, and finally
   `session/info`. Replay ends when `session/info` arrives.

## Server→client notifications

| Method | Params | Meaning |
|---|---|---|
| `session/reset` | `{sessionId}` | Transcript clears; replay follows. |
| `session/event` | `{sessionId, event, replay, view?}` | Durable session event. `view` carries the tool's `presentCall`/`presentResult` render intent on `tool/call` / `tool/result`. |
| `stream/frame` | `{sessionId, kind, data}` | Transient `agent/assistant-stream` chunks. |
| `session/status` | `{sessionId, working, spinnerMode?}` | Turn working flag + spinner mode. |
| `session/info` | `SessionInfo` | Session snapshot after every emit. |
| `ui/context` | `LoadedContext` JSON | Loaded-context panel data. |
| `ui/lang` | `{lang}` | Language hot-swap. |
| `ui/theme` | `{name, theme}` | Theme hot-swap. |
| `permission/request` | `{requestId, toolName, reason?, callId?, queued}` | Approval prompt. |
| `permission/clear` | `{requestId}` | Approval resolved elsewhere. |
| `question/request` | `QuestionRequest` | `ask_user_question` prompt. |
| `question/clear` | `{requestId}` | Question resolved/cancelled. |
| `notify` | `{text, color?, timeoutMs?}` | Ephemeral toast. |
| `local/output` | `{title, lines}` | Local-command output block. |
| `btw/threads` | `{threads: [{id, question, working, rows: [{kind, text, toolName?, toolStatus?}]}]}` | `/btw` side-conversation snapshots. |

## Client→server requests

All answer `{ok/…}` or a JSON-RPC error.

| Method | Params | Result |
|---|---|---|
| `initialize` | `{clientInfo, resume?}` | handshake result above |
| `session/prompt` | `{text}` | submit a turn |
| `session/steer` | `{text}` | steer a running turn |
| `session/cancel` | `{}` | interrupt the turn |
| `session/interrupt` | `{messageId}` | interrupt a queued message |
| `session/new` / `session/resume` `{sessionId}` | — | transcript reset follows (`session/reset` → replay) |
| `session/list` | `{}` | `{sessions: [SessionRecord]}` |
| `session/rows` | `{}` | `{rows: [{seq, text}]}` — user messages newest-first (rewind picker) |
| `session/rewind` | `{seq}` | `{text}` — the message text to re-edit |
| `session/compact` / `session/export` | `{}` | `{}` / `{path}` |
| `session/btw` | `{text}` | `{id}` — while working, defers to turn end (`{id: null}`) |
| `session/btw-submit` | `{id, text}` | follow-up inside a btw thread |
| `session/btw-cancel` | `{id}` | cancel the thread |
| `model/list` / `model/set` `{provider, model, effort?}` / `model/efforts` `{provider, model}` / `effort/cycle` | — | model management |
| `preset/list` / `preset/set` `{preset}` | — | agent preset |
| `theme/list` / `theme/set` `{name}` | — | theme (pushes `ui/theme`) |
| `lang/set` | `{lang}` | language (pushes `ui/lang`) |
| `activity/list` / `activity/set` `{name}` | — | working-activity preset |
| `permission/answer` `{requestId, decision}` / `permission/set` `{preset}` | — | approvals / permission presets |
| `question/answer` `{key, selected, custom?}` / `question/cancel` `{key}` | — | `ask_user_question` |
| `command/run` | `{name, input}` | local/external slash commands (`{ran}`) |
| `files/list` | `{}` | `@`-mention file candidates |
| `pending/remove` | `{id}` | drop a queued message |
| `shutdown` | `{}` | flushes, then the process exits |

## Notes for implementers

- `session/event` frames for *other* sessions (subagents, btw children) are
  not forwarded; only the bound session's events flow. `btw/threads`
  carries the side conversations.
- Events arrive ordered by `seq`; `replay` distinguishes history from live.
- `SessionInfo.seq`/`lastSeq` fields let a client detect missed frames.
- Tool cards: `session/event.view` on `tool/call` is the tool's
  `presentCall` output; on `tool/result` it is `presentResult` computed
  with the original call's name/arguments.
