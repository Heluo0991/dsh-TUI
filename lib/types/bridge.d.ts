/**
 * Bridge-mode server: the `cdsh-bridge/1` NDJSON JSON-RPC surface the Rust
 * `cdsh-tui` frontend drives. Wire convention mirrors the official
 * `dsh-sdk-jsonrpc-server` transport (newline-delimited JSON-RPC 2.0,
 * `session.event`-style notifications) extended with the interactive
 * surface the SDK does not cover: approvals, questions, resume-with-replay,
 * model routing, and session switching.
 *
 * In bridge mode stdout is exclusively the protocol channel: every console
 * method is redirected to stderr so stray harness logging cannot corrupt
 * the frame stream (the child's stderr rides its own diagnostic channel).
 *
 * The transcript never crosses here as rows: the frontend projects
 * `session/event` (replay + live) and `stream/frame` notifications itself.
 * Channel state that has no durable event — footer snapshot, permissions,
 * pending queue, notifications, local reports — rides `session/info`,
 * `notify`, and `local/output`.
 */
import type { Readable, Writable } from 'node:stream';
import type { Context } from '@deepseek-ai/cordis';
import type { Channel } from './channel.js';
import type { ApprovalStore } from './approvals.js';
import type { QuestionStore } from './questions.js';
export declare const BRIDGE_PROTOCOL_VERSION = 1;
export declare const BRIDGE_SERVER_NAME = "cute-dsh-tui-bridge";
export interface BridgeOptions {
    readonly channel: Channel;
    readonly approvalStore: ApprovalStore;
    readonly questionStore: QuestionStore;
    /** Package version reported in `serverInfo`. */
    readonly version: string;
    /**
     * Full process exit after the `shutdown` response flushes. The plugin
     * wires this to its dispose-and-exit funnel; the bridge never calls
     * `process.exit` itself.
     */
    readonly exit: (code: number) => void;
    /** Transport overrides (tests inject in-memory streams). */
    readonly input?: Readable;
    readonly output?: Writable;
}
/**
 * Start the bridge loop. Returns a dispose function; the caller owns
 * process exit (through `options.exit` on `shutdown` / EOF).
 */
export declare function startBridge(ctx: Context, options: BridgeOptions): () => void;
//# sourceMappingURL=bridge.d.ts.map