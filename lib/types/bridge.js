import { JsonRpcLineTransport } from '@deepseek-ai/dsh-sdk-protocol';
import { dictionary, getLang, isLang, setLang, writeLangPref, subscribeLang, LANGS } from './i18n.js';
import { getTheme, getActiveThemeName, setActiveThemeName, registerCustomThemeResolver, THEME_NAMES } from './theme.js';
import { isThemeAvailable, listCustomThemes, resolveCustomTheme } from './customTheme.js';
import { readThemePref, writeThemePref } from './themePrefs.js';
import { SPINNER_VERBS } from './cc/spinnerVerbs.js';
import { PRESET_NAMES } from './components/activityFrames.js';
export const BRIDGE_PROTOCOL_VERSION = 1;
export const BRIDGE_SERVER_NAME = 'cute-dsh-tui-bridge';
/** Route every console sink to stderr for the protocol's stdout claim. */
function silenceConsoleToStderr() {
    const stderr = (...args) => {
        process.stderr.write(`${args.map(String).join(' ')}\n`);
    };
    const saved = {
        log: console.log,
        info: console.info,
        warn: console.warn,
        error: console.error,
        debug: console.debug,
    };
    console.log = stderr;
    console.info = stderr;
    console.warn = stderr;
    console.error = stderr;
    console.debug = stderr;
    return () => Object.assign(console, saved);
}
/** The small footer/status snapshot crossing `session/info` — no transcript. */
function sessionInfo(channel) {
    const activity = channel.workingActivity;
    const usage = channel.lastUsage;
    return {
        sessionId: String(channel.session.id),
        title: channel.sessionTitle,
        model: channel.model,
        provider: channel.provider,
        cwd: channel.cwd,
        ...(channel.gitBranch !== undefined ? { gitBranch: channel.gitBranch } : {}),
        ...(channel.reasoningEffort !== undefined ? { effort: channel.reasoningEffort } : {}),
        ...(channel.contextWindow !== undefined ? { contextWindow: channel.contextWindow } : {}),
        tokens: { input: channel.tokens.input, output: channel.tokens.output },
        working: channel.working,
        spinnerMode: channel.spinnerMode,
        activeToolCount: channel.activeToolCount,
        ...(channel.turnStart > 0 ? { turnStart: channel.turnStart } : {}),
        responseChars: channel.responseChars,
        ...(channel.tps !== undefined ? { tps: channel.tps } : {}),
        tpsSamples: channel.tpsSamples.slice(-12).map(sample => ({ tps: sample.tps })),
        ...(usage !== undefined
            ? {
                usage: {
                    input: usage.input,
                    output: usage.output,
                    cacheRead: usage.cacheRead,
                    cacheWrite: usage.cacheWrite,
                },
            }
            : {}),
        contextSegments: { ...channel.contextSegments },
        contextBarEnabled: channel.contextBarEnabled,
        ...(channel.agentPreset !== undefined ? { agentPreset: channel.agentPreset } : {}),
        ...(channel.activityFrames !== undefined ? { activityFrames: channel.activityFrames } : {}),
        lang: getLang(),
        ...(activity !== undefined
            ? {
                activity: {
                    line: activity.line,
                    phase: activity.phase,
                    toolCount: activity.toolCount,
                    turnElapsedMs: activity.turnElapsedMs,
                },
            }
            : {}),
        pending: channel.pending.map(item => ({ id: item.id, text: item.text, placement: item.placement })),
        ...(channel.permissions !== undefined
            ? {
                permissions: {
                    current: channel.permissions.current,
                    options: channel.permissions.options.map(o => ({ id: o.id, name: o.name, description: o.description })),
                },
            }
            : {}),
        todos: channel.todos.map(todo => ({ content: todo.content, status: todo.status })),
        ...(channel.goal !== undefined
            ? {
                goal: {
                    objective: channel.goal.objective,
                    phase: channel.goal.phase,
                    roundsStarted: channel.goal.roundsStarted,
                    maxGoalRounds: channel.goal.maxGoalRounds,
                    ...(channel.goal.blockedReason !== undefined
                        ? { blockedReason: { code: channel.goal.blockedReason.code, message: channel.goal.blockedReason.message } }
                        : {}),
                },
            }
            : {}),
    };
}
/** A resolved palette serialized for the wire (`{key: 'rgb(r,g,b)'|'ansi:x'}`). */
function paletteJson(theme) {
    return { ...theme };
}
/**
 * The bootstrap `ui` payload: everything the Rust frontend needs to render
 * the same visuals as the Ink tree without mounting React — resolved
 * palettes (built-ins + user themes), the full bilingual string table,
 * the resolved theme/lang choice, spinner verbs, and the loaded-context
 * snapshot once it materializes.
 */
function uiBootstrap(channel, version) {
    const themes = {};
    for (const name of THEME_NAMES)
        themes[name] = paletteJson(getTheme(name));
    for (const spec of listCustomThemes()) {
        const theme = resolveCustomTheme(spec.name);
        if (theme !== undefined)
            themes[spec.name] = paletteJson(theme);
    }
    return {
        version,
        lang: getLang(),
        langs: [...LANGS],
        strings: dictionary(),
        themeName: getActiveThemeName(),
        themeForced: process.env.CUTE_DSH_TUI_THEME ?? readThemePref() ?? null,
        themes,
        themeNames: [...THEME_NAMES, ...listCustomThemes().map(spec => spec.name)],
        verbs: SPINNER_VERBS,
        ...(channel.loadedContext !== undefined ? { context: channel.loadedContext } : {}),
    };
}
/** The `ui/context` payload — a loaded-context snapshot for the panel. */
function contextJson(context) {
    return { ...context };
}
/**
 * Start the bridge loop. Returns a dispose function; the caller owns
 * process exit (through `options.exit` on `shutdown` / EOF).
 */
export function startBridge(ctx, options) {
    const { channel, approvalStore, questionStore } = options;
    const restoreConsole = silenceConsoleToStderr();
    // Bridge mode never mounts ThemeProvider — register the user-theme
    // resolver here and settle the forced choice (env > persisted) so
    // getTheme()/getActiveThemeName() answer the way the Ink tree would.
    registerCustomThemeResolver(resolveCustomTheme);
    const forcedTheme = process.env.CUTE_DSH_TUI_THEME ?? readThemePref();
    if (forcedTheme !== undefined && isThemeAvailable(forcedTheme)) {
        setActiveThemeName(forcedTheme);
    }
    const transport = new JsonRpcLineTransport(options.input ?? process.stdin, options.output ?? process.stdout);
    const state = {
        session: undefined,
        replaying: false,
        approvalKey: undefined,
        questionKey: undefined,
        notificationId: 0,
        context: undefined,
        calls: new Map(),
        btwThreads: undefined,
        btwPending: undefined,
        shutdown: false,
    };
    const disposers = [];
    const sessionId = () => String(channel.session.id);
    /**
     * Attach the producing tool's render intent (`presentCall`/`presentResult`)
     * to tool events so the frontend can draw the same structured cards the
     * Ink tree does. `tool/result` looks the call up by callId.
     */
    const eventFrame = (session, event, replay) => {
        const frame = { sessionId: String(session.id), event, replay };
        if (event.type === 'tool/call') {
            const data = event.data;
            const callId = typeof data.callId === 'string' ? data.callId : '';
            const name = typeof data.name === 'string' ? data.name : '';
            const args = typeof data.arguments === 'string' ? data.arguments : '';
            if (callId !== '')
                state.calls.set(callId, { name, args });
            const view = channel.presentCallView(name, args);
            if (view !== undefined)
                frame.view = view;
        }
        else if (event.type === 'tool/result') {
            const data = event.data;
            const message = data.message;
            const source = message?.source;
            const callId = typeof source?.callId === 'string' ? source.callId : '';
            const call = callId === '' ? undefined : state.calls.get(callId);
            if (call !== undefined) {
                const view = channel.presentResultView(call.name, call.args, event.data);
                if (view !== undefined)
                    frame.view = view;
            }
        }
        return frame;
    };
    /** Emit `session/reset` then replay the durable log with `replay: true`. */
    const replaySession = (session) => {
        transport.notify('session/reset', { sessionId: String(session.id), reason: 'switched' });
        state.replaying = true;
        state.calls.clear();
        try {
            for (const event of session.snapshotEvents()) {
                transport.notify('session/event', eventFrame(session, event, true));
            }
        }
        finally {
            state.replaying = false;
        }
    };
    /** Track the channel's live session; a swap resets and replays. */
    const syncSession = () => {
        const session = channel.session;
        if (session === state.session)
            return;
        state.session = session;
        replaySession(session);
    };
    /** Footer snapshot + session tracking + notification drain. */
    const syncInfo = () => {
        syncSession();
        transport.notify('session/info', sessionInfo(channel));
        const last = state.notificationId;
        const fresh = channel.notifications.filter(item => item.id > last);
        for (const item of fresh) {
            transport.notify('notify', { text: item.text, color: item.color, timeoutMs: item.timeoutMs });
            state.notificationId = item.id;
        }
        for (const summary of questionStore.takeSummaries()) {
            transport.notify('local/output', { title: summary.title, lines: [...summary.lines] });
        }
        // The loaded-context snapshot materializes after session binding; emit
        // it once (and again if a preset swap rebuilds it).
        if (channel.loadedContext !== undefined && channel.loadedContext !== state.context) {
            state.context = channel.loadedContext;
            transport.notify('ui/context', contextJson(channel.loadedContext));
        }
        // A deferred `/btw` starts once the main turn is idle.
        if (state.btwPending !== undefined && !channel.working) {
            const text = state.btwPending;
            state.btwPending = undefined;
            void channel.startBtw(text);
        }
        // `/btw` threads are channel state — forward a serialized snapshot
        // whenever the reference changes (rows append, working flips).
        if (channel.btwThreads !== state.btwThreads) {
            state.btwThreads = channel.btwThreads;
            transport.notify('btw/threads', {
                threads: channel.btwThreads.map(thread => ({
                    id: thread.id,
                    question: thread.question,
                    working: thread.working,
                    rows: thread.rows.map(row => ({
                        kind: row.kind,
                        text: row.text,
                        ...(row.tool !== undefined
                            ? { toolName: row.tool.name, toolStatus: row.tool.status }
                            : {}),
                    })),
                })),
            });
        }
    };
    /** Approval store → permission/request | permission/clear. */
    const syncApproval = () => {
        const snap = approvalStore.getSnapshot();
        if (snap === null) {
            if (state.approvalKey !== undefined) {
                transport.notify('permission/clear', { requestId: state.approvalKey });
                state.approvalKey = undefined;
            }
            return;
        }
        if (snap.key === state.approvalKey)
            return;
        state.approvalKey = snap.key;
        transport.notify('permission/request', {
            requestId: snap.key,
            toolName: snap.toolName,
            ...(snap.reason !== undefined ? { reason: snap.reason } : {}),
            ...(snap.callId !== undefined ? { callId: String(snap.callId) } : {}),
            queued: snap.queued,
        });
    };
    /** Question store → question/request | question/clear. */
    const syncQuestion = () => {
        const snap = questionStore.getSnapshot();
        if (snap === null) {
            if (state.questionKey !== undefined) {
                transport.notify('question/clear', { requestId: state.questionKey });
                state.questionKey = undefined;
            }
            return;
        }
        if (snap.key === state.questionKey)
            return;
        state.questionKey = snap.key;
        const q = snap.question;
        transport.notify('question/request', {
            requestId: snap.key,
            key: snap.key,
            question: {
                id: q.id,
                question: q.question,
                ...(q.header !== undefined ? { header: q.header } : {}),
                ...(q.detail !== undefined ? { detail: q.detail } : {}),
                options: (q.options ?? []).map(o => ({ label: o.label, ...(o.description !== undefined ? { description: o.description } : {}) })),
                multiSelect: q.multiSelect ?? false,
                ...(q.intent !== undefined ? { intent: q.intent } : {}),
            },
            position: snap.position,
            total: snap.total,
            answered: snap.answered,
        });
    };
    // Durable session log → protocol frames (scoped to the frontend's session;
    // subagent and btw-child traffic belongs to other sessions and is skipped).
    disposers.push(ctx.on('session/event', (session, event) => {
        if (session !== state.session || state.replaying)
            return;
        transport.notify('session/event', eventFrame(session, event, false));
    }));
    disposers.push(ctx.on('agent/assistant-stream', ({ agent, frame }) => {
        if (agent.session !== state.session || state.replaying)
            return;
        transport.notify('stream/frame', { sessionId: sessionId(), frame });
    }));
    disposers.push(ctx.on('agent/status', ({ agent, status }) => {
        if (agent.session !== state.session)
            return;
        transport.notify('session/status', { sessionId: sessionId(), status });
    }));
    disposers.push(channel.subscribe(syncInfo));
    disposers.push(approvalStore.subscribe(syncApproval));
    disposers.push(questionStore.subscribe(syncQuestion));
    disposers.push(subscribeLang(() => {
        transport.notify('ui/lang', { lang: getLang() });
    }));
    const commands = () => channel.commandList.map(cmd => ({
        name: cmd.name,
        description: cmd.description,
        external: cmd.external === true,
        ...(cmd.tag !== undefined ? { tag: cmd.tag } : {}),
        ...(cmd.subcommands !== undefined
            ? { subcommands: cmd.subcommands.map(sub => ({ name: sub.name, description: sub.description })) }
            : {}),
    }));
    const localOutput = (title, lines) => {
        transport.notify('local/output', { title, lines: [...lines] });
    };
    /** The bridge-side half of the local slash-command table. Commands that
     *  only exist inside the React frontend (theme/lang pickers, login, …)
     *  answer with a notice instead of pretending to run. */
    const runLocal = async (name, input) => {
        switch (name) {
            case 'new':
                return await channel.newSession();
            case 'clear':
                channel.clear();
                return true;
            case 'compact':
                channel.compact();
                return true;
            case 'export': {
                const path = channel.exportSession();
                localOutput('', path === null ? ['export failed'] : [`exported to ${path}`]);
                return true;
            }
            case 'resume':
                if (input !== '')
                    return await channel.resumeTo(input);
                return false;
            case 'status':
            case 'doctor':
                localOutput(name, channel.doctorInfo());
                return true;
            case 'tokens':
            case 'cost':
                localOutput(name, [
                    `model: ${channel.provider}/${channel.model}`,
                    `tokens: input ${channel.tokens.input} · output ${channel.tokens.output}`,
                ]);
                return true;
            case 'permissions':
            case 'permission':
                if (input !== '')
                    return await channel.switchPermission(input);
                localOutput(name, channel.permissions === undefined
                    ? ['permission presets unavailable']
                    : [`current: ${channel.permissions.current}`, ...channel.permissions.options.map(o => `  ${o.id} — ${o.description}`)]);
                return true;
            case 'model':
                if (input === '') {
                    localOutput(name, [`${channel.provider}/${channel.model}${channel.reasoningEffort ? ` · effort ${channel.reasoningEffort}` : ''}`]);
                    return true;
                }
                return false;
            case 'agents':
                localOutput(name, await channel.listSubagents());
                return true;
            case 'mcp':
                localOutput(name, channel.mcpStatus());
                return true;
            case 'init': {
                const result = channel.initWorkspace();
                localOutput(name, [result === null ? 'init failed' : result === 'exists' ? 'AGENTS.md already exists' : `created ${result}`]);
                return true;
            }
            case 'plugin':
                if (input === '' || input === 'list')
                    localOutput(name, channel.listLoadedPlugins());
                else
                    return false;
                return true;
            case 'help':
                localOutput(name, channel.commandList.map(cmd => `/${cmd.name} — ${cmd.description}`));
                return true;
            case 'update':
                // The launcher owns the update+respawn flow; a bridge frontend
                // can't reach it, so answer honestly.
                localOutput(name, ['Run `cdsh update` from a shell to update cute-dsh-tui.']);
                return true;
            case 'exit':
            case 'quit':
                // Answered below after the response is written.
                setImmediate(() => options.exit(0));
                return true;
            default:
                return false;
        }
    };
    const str = (value) => (typeof value === 'string' ? value : '');
    transport.onNotification((method, params) => {
        // The protocol currently sends no notifications; keep the hook so a
        // future client→server notification (typing, focus) lands somewhere.
        void method;
        void params;
    });
    transport.onRequest(async (method, params) => {
        const p = (params ?? {});
        switch (method) {
            case 'initialize': {
                // Match the official server: the SDK readiness boundary waits for the
                // whole loader tree to settle before the session is advertised.
                await ctx.get('loader')?.await();
                const proto = typeof p.protocol === 'number' ? p.protocol : 0;
                if (proto !== BRIDGE_PROTOCOL_VERSION) {
                    throw new Error(`protocol mismatch: server speaks cdsh-bridge/${BRIDGE_PROTOCOL_VERSION}, client sent ${proto}`);
                }
                // Surface the freshly bound session: reset + full replay.
                syncSession();
                syncInfo();
                return {
                    serverInfo: { name: BRIDGE_SERVER_NAME, version: options.version },
                    session: sessionInfo(channel),
                    commands: commands(),
                    ui: uiBootstrap(channel, options.version),
                };
            }
            case 'session/prompt': {
                const text = str(p.text);
                if (text === '')
                    throw new Error('session/prompt needs a non-empty text');
                channel.submit(text);
                return {};
            }
            case 'session/steer': {
                const text = str(p.text);
                if (text === '')
                    throw new Error('session/steer needs a non-empty text');
                channel.steer(text);
                return {};
            }
            case 'session/cancel':
                channel.cancel();
                return {};
            case 'session/interrupt': {
                const texts = Array.isArray(p.texts) ? p.texts.filter((t) => typeof t === 'string') : [];
                return { delivered: channel.interruptAndDeliver(texts) };
            }
            case 'session/new':
                return { ok: await channel.newSession() };
            case 'session/resume': {
                const id = str(p.sessionId ?? p.id);
                if (id === '')
                    throw new Error('session/resume needs a sessionId');
                return { ok: await channel.resumeTo(id) };
            }
            case 'session/list': {
                const sessions = await channel.listSessions();
                return {
                    sessions: sessions.map(s => ({
                        id: s.id,
                        title: s.title,
                        cwd: s.cwd,
                        createdAt: s.createdAt,
                        updatedAt: s.updatedAt,
                        isLeaf: s.isLeaf,
                        lineageRoot: s.lineageRoot,
                    })),
                };
            }
            case 'session/rows': {
                // Rewindable rows: the session's own user messages, newest first
                // (RewindPicker lists `kind === 'user'` ChatRows in reverse order).
                const events = channel.session.snapshotEvents();
                const rows = [];
                for (const event of events) {
                    if (event.type !== 'user/message')
                        continue;
                    // Same filter as the transcript's `user` ChatRows: human input
                    // only — reminders, steering, and plugin injections stay out.
                    const message = event.data;
                    if (message.source?.kind !== 'user')
                        continue;
                    const text = (message.content ?? []).find(part => part.type === 'text')?.text?.trim() ?? '';
                    if (text !== '')
                        rows.push({ seq: event.seq, text });
                }
                return { rows: rows.reverse() };
            }
            case 'session/rewind': {
                const seq = typeof p.seq === 'number' ? p.seq : -1;
                if (seq < 0)
                    throw new Error('session/rewind needs a seq');
                const text = await channel.rewindTo({ id: 0, kind: 'user', text: '', seq });
                return { text };
            }
            case 'activity/list':
                return { presets: PRESET_NAMES, current: channel.activityFrames ?? null };
            case 'activity/set': {
                const name = str(p.name);
                if (name === '')
                    throw new Error('activity/set needs a name');
                return { ok: channel.setActivityFrames(name) };
            }
            case 'session/btw': {
                const text = str(p.text);
                if (text === '')
                    throw new Error('session/btw needs text');
                // A running main turn cannot seed a balanced fork — defer to the
                // next idle emit, like the Ink UI's btwPendingId effect.
                if (channel.working) {
                    state.btwPending = text;
                    return { id: null };
                }
                return { id: await channel.startBtw(text) };
            }
            case 'session/btw-submit': {
                const id = str(p.id);
                const text = str(p.text);
                if (id === '' || text === '')
                    throw new Error('session/btw-submit needs id and text');
                channel.submitBtw(id, text);
                return {};
            }
            case 'session/btw-cancel': {
                const id = str(p.id);
                if (id === '')
                    throw new Error('session/btw-cancel needs an id');
                channel.cancelBtw(id);
                return {};
            }
            case 'session/compact':
                channel.compact();
                return {};
            case 'session/export':
                return { path: channel.exportSession() };
            case 'model/list':
                return { models: await channel.listModels() };
            case 'model/efforts': {
                const provider = str(p.provider);
                const model = str(p.model);
                if (provider === '' || model === '')
                    throw new Error('model/efforts needs provider and model');
                return { efforts: await channel.listModelEfforts(provider, model) };
            }
            case 'preset/list':
                return { presets: await channel.listPresets(), current: channel.agentPreset ?? null };
            case 'preset/set': {
                const id = str(p.id ?? p.preset);
                if (id === '')
                    throw new Error('preset/set needs an id');
                return { ok: await channel.switchPreset(id) };
            }
            case 'theme/list': {
                return {
                    current: getActiveThemeName(),
                    themes: [
                        ...THEME_NAMES.map(name => ({ name, custom: false })),
                        ...listCustomThemes().map(spec => ({ name: spec.name, custom: true })),
                    ],
                };
            }
            case 'theme/set': {
                const name = str(p.name);
                if (name === '')
                    throw new Error('theme/set needs a name');
                if (!isThemeAvailable(name))
                    return { ok: false };
                // Mirror ThemeProvider.setTheme: persist first — a choice that
                // cannot be saved never silently disappears.
                if (!writeThemePref(name))
                    return { ok: false };
                setActiveThemeName(name);
                const theme = getTheme(name);
                transport.notify('ui/theme', { name, theme: paletteJson(theme) });
                return { ok: true };
            }
            case 'lang/set': {
                const lang = str(p.lang);
                if (!isLang(lang))
                    return { ok: false };
                // Mirror the Ink /lang picker: setLang notifies subscribers (the
                // ui/lang push above), then persist the choice for next launch.
                setLang(lang);
                writeLangPref(lang);
                return { ok: true };
            }
            case 'model/set': {
                const provider = str(p.provider);
                const model = str(p.model);
                if (provider === '' || model === '')
                    throw new Error('model/set needs provider and model');
                return { ok: await channel.switchModel(provider, model, typeof p.effort === 'string' ? p.effort : undefined) };
            }
            case 'effort/cycle':
                await channel.cycleEffort();
                return {};
            case 'permission/answer': {
                const snap = approvalStore.getSnapshot();
                const requestId = str(p.requestId);
                if (snap === null || snap.key !== requestId)
                    return { settled: false };
                const decision = str(p.decision);
                if (decision === 'allow' || decision === 'once')
                    approvalStore.allowCurrent();
                else if (decision === 'reject')
                    approvalStore.rejectCurrent();
                else
                    approvalStore.cancelCurrent();
                return { settled: true };
            }
            case 'permission/set': {
                const preset = str(p.preset);
                if (preset === '')
                    throw new Error('permission/set needs a preset id');
                return { ok: await channel.switchPermission(preset) };
            }
            case 'question/answer': {
                const snap = questionStore.getSnapshot();
                const key = str(p.key ?? p.requestId);
                if (snap === null || snap.key !== key)
                    return { settled: false };
                const selection = {
                    selected: Array.isArray(p.selected) ? p.selected.filter((s) => typeof s === 'string') : [],
                    ...(typeof p.custom === 'string' ? { custom: p.custom } : {}),
                };
                questionStore.answerCurrent(selection);
                return { settled: true };
            }
            case 'question/cancel':
                questionStore.cancelCurrent();
                return {};
            case 'command/run': {
                const name = str(p.name);
                const input = str(p.input);
                if (name === '')
                    throw new Error('command/run needs a name');
                const external = await channel.runExternalCommand(name, input);
                if (external !== undefined) {
                    if (external !== '')
                        localOutput(name, external.split('\n'));
                    return { ran: true };
                }
                return { ran: await runLocal(name, input) };
            }
            case 'files/list':
                return { files: await channel.listFiles() };
            case 'pending/remove': {
                const id = str(p.id);
                return { ok: id !== '' && channel.removePending(id) };
            }
            case 'shutdown': {
                state.shutdown = true;
                setImmediate(() => {
                    void transport.flush().finally(() => options.exit(0));
                });
                return {};
            }
            default:
                throw new Error(`unknown method: ${method}`);
        }
    });
    // First wire frame: announce the protocol before initialize arrives.
    transport.notify('bridge/hello', {
        protocol: BRIDGE_PROTOCOL_VERSION,
        serverInfo: { name: BRIDGE_SERVER_NAME, version: options.version },
    });
    transport.start();
    return () => {
        for (const dispose of disposers.splice(0))
            dispose();
        transport.close();
        restoreConsole();
    };
}
