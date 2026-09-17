/**
 * Bridge protocol regression: drive startBridge over in-memory pipes and
 * assert the wire contract — hello first, initialize result shape, replay on
 * session switch, event/stream/status forwarding, store-driven permission
 * and question notifications, and request dispatch to the channel.
 *
 * Run: node --import tsx/esm scripts/verify-bridge.mjs
 */
import { PassThrough } from 'node:stream'

const { startBridge } = await import('../src/bridge.js')

let failed = 0
function check(name, ok, extra = '') {
  if (ok) {
    console.log(`PASS: ${name}`)
  } else {
    failed += 1
    console.error(`FAIL: ${name}${extra ? `  (${extra})` : ''}`)
  }
}

// ── harness: wire pair + frame queue ──────────────────────────────────────
const toServer = new PassThrough() // client → server stdin
const fromServer = new PassThrough() // server stdout → client

const frames = []
let wake
fromServer.on('data', () => {}) // keep flowing; decode below
fromServer.setEncoding('utf8')
let buf = ''
fromServer.on('data', chunk => {
  buf += chunk
  let at
  while ((at = buf.indexOf('\n')) >= 0) {
    const line = buf.slice(0, at)
    buf = buf.slice(at + 1)
    if (line.trim() !== '') frames.push(JSON.parse(line))
  }
  wake?.()
})
const nextFrame = () => new Promise(resolve => { wake = resolve })
const take = () => frames.splice(0)

// ── channel mock: same shape the other verify scripts use ────────────────
const session = {
  id: 's1',
  seq: 0,
  events: [],
  snapshotEvents(start, end) { return this.events.slice(start ?? 0, end) },
}
const calls = []
const channelListeners = new Set()
const channel = {
  version: 0,
  rows: [],
  status: 'idle',
  sessionTitle: '',
  agentId: 'a1',
  get session() { return session },
  model: 'deepseek-chat',
  provider: 'deepseek',
  tokens: { input: 0, output: 0 },
  cwd: '/tmp',
  gitBranch: undefined,
  working: false,
  spinnerMode: 'requesting',
  responseChars: 0,
  activeToolCount: 0,
  turnStart: 0,
  lastUserText: '',
  notifications: [],
  contextWindow: undefined,
  reasoningEffort: undefined,
  lastUsage: undefined,
  tps: undefined,
  tpsSamples: [],
  workingActivity: undefined,
  activityFrames: 'claude',
  activityEnabled: false,
  contextBarEnabled: true,
  goal: undefined,
  todos: [],
  loadedContext: undefined,
  pending: [],
  commandList: [{ name: 'status', description: 'Show session status' }],
  permissions: undefined,
  btwThreads: [],
  contextSegments: { system: 0, prompt: 0, assistant: 0, thinking: 0, tools: 0 },
  agentPreset: undefined,
  subscribe(fn) { channelListeners.add(fn); return () => channelListeners.delete(fn) },
  emit() { for (const fn of channelListeners) fn() },
  submit(text) { calls.push(['submit', text]) },
  steer(text) { calls.push(['steer', text]) },
  removePending(id) { calls.push(['removePending', id]); return true },
  cancel() { calls.push(['cancel']) },
  interruptAndDeliver(texts) { calls.push(['interrupt', texts]); return texts.length },
  rewindTo(row) { calls.push(['rewindTo', row]); return Promise.resolve('restored') },
  resumeTo(id) { calls.push(['resumeTo', id]); return Promise.resolve(true) },
  newSession() { calls.push(['newSession']); return Promise.resolve(true) },
  switchModel(p, m, e) { calls.push(['switchModel', p, m, e]); return Promise.resolve(true) },
  cycleEffort() { calls.push(['cycleEffort']); return Promise.resolve() },
  listPresets() { return Promise.resolve([]) },
  switchPreset() { return Promise.resolve(false) },
  clear() { calls.push(['clear']) },
  loadOlder() { return 0 },
  notify(text) { this.notifications.push({ id: this.notifications.length + 1, text, timeoutMs: 4000 }); this.emit() },
  setActivityFrames() { return true },
  listModels() { return Promise.resolve([{ provider: 'deepseek', id: 'deepseek-chat', name: 'DeepSeek Chat' }]) },
  listModelEfforts() { return Promise.resolve([]) },
  listFiles() { return Promise.resolve(['a.ts']) },
  listSessions() { return Promise.resolve([{ id: 's0', title: 'old', cwd: '/tmp', createdAt: 1, updatedAt: 2, lineageRoot: 's0', isLeaf: true }]) },
  setResumeTarget() {},
  compact() { calls.push(['compact']) },
  pushLocal() {},
  mcpStatus() { return ['mcp ok'] },
  exportSession() { return '/tmp/export.md' },
  initWorkspace() { return 'exists' },
  doctorInfo() { return ['ok'] },
  listSubagents() { return Promise.resolve(['none']) },
  listLoadedPlugins() { return ['x'] },
  runExternalCommand() { return Promise.resolve(undefined) },
  switchPermission() { return Promise.resolve(true) },
  startBtw(text) { calls.push(['startBtw', text]); return Promise.resolve('t1') },
  cancelBtw(id) { calls.push(['cancelBtw', id]) },
  submitBtw(id, text) { calls.push(['submitBtw', id, text]) },
}

// ── stores (real) + cordis-ctx mock ──────────────────────────────────────
const { QuestionStore } = await import('../src/questions.js')
const { ApprovalStore } = await import('../src/approvals.js')
const questionStore = new QuestionStore()
const approvalStore = new ApprovalStore()

const handlers = new Map()
const ctx = {
  on(name, fn) { handlers.set(name, fn); return () => handlers.delete(name) },
  get() { return undefined },
  logger: { warn() {}, error() {} },
  effect() {},
  plugin() {},
}

let exited = -1
const stop = startBridge(ctx, {
  channel,
  approvalStore,
  questionStore,
  version: '9.9.9',
  exit: code => { exited = code },
  input: toServer,
  output: fromServer,
})

const sleep = ms => new Promise(r => setTimeout(r, ms))
const write = obj => { toServer.write(JSON.stringify(obj) + '\n') }

// hello arrives before initialize.
await sleep(30)
const hello = take().find(f => f.method === 'bridge/hello')
check('bridge/hello first frame', hello?.params?.protocol === 1 && hello?.params?.serverInfo?.name === 'cute-dsh-tui-bridge')

// initialize → serverInfo + session + commands; replay follows.
write({ id: 1, method: 'initialize', params: { protocol: 1, cwd: '/tmp', clientInfo: { name: 'test', version: '0' } } })
await sleep(50)
const init = take()
const initResult = init.find(f => f.id === 1)
check('initialize result', initResult?.result?.serverInfo?.name === 'cute-dsh-tui-bridge' && initResult?.result?.session?.sessionId === 's1')
check('initialize carries commands', initResult?.result?.commands?.[0]?.name === 'status')
check('session/reset before replay', init.some(f => f.method === 'session/reset' && f.params.sessionId === 's1'))

// session/event forwards live events scoped to the current session.
const event = { type: 'user/message', seq: 1, time: 1, data: { source: { kind: 'user' }, content: [{ type: 'text', text: 'hi' }] } }
session.events.push(event)
handlers.get('session/event')(session, event)
handlers.get('session/event')({ id: 'other' }, event) // foreign session dropped
await sleep(20)
const evs = take().filter(f => f.method === 'session/event')
check('session/event forwarded for live session only', evs.length === 1 && evs[0].params.event.type === 'user/message' && evs[0].params.replay === false)

// stream frame + status.
handlers.get('agent/assistant-stream')({ agent: { session }, frame: { type: 'chunk', chunk: { type: 'text-delta', index: 0, text: 'x' } } })
handlers.get('agent/status')({ agent: { session }, status: 'running' })
await sleep(20)
const misc = take()
check('stream/frame forwarded', misc.some(f => f.method === 'stream/frame' && f.params.frame.type === 'chunk'))
check('session/status forwarded', misc.some(f => f.method === 'session/status' && f.params.status === 'running'))

// permission request/answer.
const approvalPromise = approvalStore.ask({ agent: { id: 'a1' }, toolName: 'bash', reason: 'needs it', signal: undefined })
await sleep(20)
const perm = take().find(f => f.method === 'permission/request')
check('permission/request emitted', perm?.params?.toolName === 'bash')
write({ id: 2, method: 'permission/answer', params: { requestId: perm.params.requestId, decision: 'allow' } })
await sleep(20)
check('permission/answer settles store', (await approvalPromise) === 'allowed-once')

// question request/answer.
const askPromise = questionStore.ask({
  questions: [{ id: 'q1', question: 'pick one', options: [{ label: 'A' }, { label: 'B' }] }],
  signal: undefined,
})
await sleep(20)
const qr = take().find(f => f.method === 'question/request')
check('question/request emitted', qr?.params?.question?.question === 'pick one' && qr?.params?.total === 1)
write({ id: 3, method: 'question/answer', params: { key: qr.params.key, selected: ['B'] } })
await sleep(20)
const answer = await askPromise
check('question/answer settles ask', answer.answers?.[0]?.selected?.[0] === 'B')

// prompt/cancel/session dispatch.
write({ id: 4, method: 'session/prompt', params: { text: 'hello' } })
write({ id: 5, method: 'session/cancel', params: {} })
write({ id: 6, method: 'session/list', params: {} })
await sleep(30)
const rpc = take()
check('session/prompt → channel.submit', calls.some(c => c[0] === 'submit' && c[1] === 'hello'))
check('session/cancel → channel.cancel', calls.some(c => c[0] === 'cancel'))
check('session/list result', rpc.find(f => f.id === 6)?.result?.sessions?.[0]?.id === 's0')

// notify flows through channel.notify.
channel.notify('heads up')
await sleep(20)
check('channel notification forwarded', take().some(f => f.method === 'notify' && f.params.text === 'heads up'))

// session/rows lists human user messages newest-first; system reminders
// and steering rows stay out (same filter as the transcript's user rows).
session.events.push(
  { type: 'user/message', seq: 0, time: 1, data: { source: { kind: 'plugin' }, content: [{ type: 'text', text: '<system-reminder>' }] } },
  { type: 'user/message', seq: 1, time: 2, data: { source: { kind: 'user' }, content: [{ type: 'text', text: 'first' }] } },
  { type: 'user/message', seq: 2, time: 3, data: { source: { kind: 'user' }, content: [{ type: 'text', text: 'second' }] } },
)
write({ id: 8, method: 'session/rows', params: {} })
write({ id: 9, method: 'session/rewind', params: { seq: 1 } })
write({ id: 10, method: 'activity/list', params: {} })
write({ id: 11, method: 'activity/set', params: { name: 'moon' } })
write({ id: 12, method: 'session/btw', params: { text: 'side question' } })
write({ id: 13, method: 'session/btw-submit', params: { id: 't1', text: 'more' } })
write({ id: 14, method: 'session/btw-cancel', params: { id: 't1' } })
await sleep(40)
const rpc2 = take()
const rowsResult = rpc2.find(f => f.id === 8)?.result?.rows
check('session/rows human-only newest-first',
  Array.isArray(rowsResult)
    && rowsResult[0]?.text === 'second'
    && rowsResult.every(r => r.text !== '<system-reminder>')
    && rowsResult.every((r, i) => i === 0 || rowsResult[i - 1].seq >= r.seq),
  JSON.stringify(rowsResult))
check('session/rewind → channel.rewindTo', calls.some(c => c[0] === 'rewindTo'))
check('activity/list presets', rpc2.find(f => f.id === 10)?.result?.presets?.includes('claude') === true)
check('activity/set → setActivityFrames', rpc2.find(f => f.id === 11)?.result?.ok === true)
check('session/btw → channel.startBtw', calls.some(c => c[0] === 'startBtw' && c[1] === 'side question'))
check('btw-submit/btw-cancel dispatch',
  calls.some(c => c[0] === 'submitBtw' && c[1] === 't1' && c[2] === 'more')
  && calls.some(c => c[0] === 'cancelBtw' && c[1] === 't1'))

// btw/threads notifications carry serialized thread rows.
channel.btwThreads = [{ id: 't1', parentSessionId: 's1', question: 'q', working: true, createdAt: 0, rows: [{ id: 1, kind: 'user', text: 'q' }] }]
channel.emit()
await sleep(20)
check('btw/threads forwarded',
  take().some(f => f.method === 'btw/threads' && f.params.threads?.[0]?.rows?.[0]?.text === 'q'))

// shutdown answers then exits through the provided funnel.
write({ id: 15, method: 'shutdown', params: {} })
await sleep(40)
check('shutdown responds then exits', take().some(f => f.id === 15) && exited === 0, `exited=${exited}`)

stop()
if (failed > 0) {
  console.error(`\n${failed} bridge verification(s) failed`)
  process.exitCode = 1
} else {
  console.log('\nAll bridge verifications passed')
}
