//! `cdsh-tui` — the Rust terminal frontend for cute-dsh-tui. It owns the TTY
//! (iocraft render loop, Unicode-aware composer) and drives the bundled DSH
//! runtime through the versioned `cdsh-bridge/1` NDJSON protocol. The Node
//! side (`CUTE_DSH_TUI_FRONTEND=bridge`) owns agents, tools, sessions,
//! permissions, and questions; this process only projects and inputs.
//!
//! Launch contract: `CDSH_BRIDGE_COMMAND` + `CDSH_BRIDGE_ARGS` (JSON array)
//! name the bridge process; `CDSH_BRIDGE_CWD` optionally sets its working
//! directory. `CUTE_DSH_TUI_RESUME_SESSION` and `CUTE_DSH_TUI_OPEN_RESUME_PICKER`
//! ride the child env and seed the `initialize` resume intent.

mod app;
mod assets;
mod banner;
mod chrome;
mod core;
mod i18n;
mod markdown;
mod panels;
mod project;
mod rows;
mod spans;
mod theme;

use app::{TuiApp, TuiAppProps};
use cdsh_bridge::{
    method, Bridge, BridgeSpec, ClientInfo, InitializeParams, ResumeIntent, PROTOCOL_VERSION,
};
use core::Core;
use iocraft::prelude::*;
use serde_json::Value;
use std::io::IsTerminal;
use std::process::exit;
use std::sync::{Arc, Mutex};
use std::thread;

/// The bridge command the Node launcher hands down through the environment.
fn bridge_spec() -> BridgeSpec {
    let command = std::env::var("CDSH_BRIDGE_COMMAND").unwrap_or_else(|_| "node".to_string());
    let args: Vec<String> = std::env::var("CDSH_BRIDGE_ARGS")
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    BridgeSpec {
        command,
        args,
        env: vec![("CUTE_DSH_TUI_FRONTEND".to_string(), "bridge".to_string())],
        cwd: std::env::var("CDSH_BRIDGE_CWD").ok(),
    }
}

fn resume_intent() -> Option<ResumeIntent> {
    match std::env::var("CUTE_DSH_TUI_RESUME_SESSION").ok() {
        Some(id) if !id.is_empty() => Some(ResumeIntent::Id { session: id }),
        _ => None,
    }
}

fn main() {
    let code = run();
    exit(code);
}

fn run() -> i32 {
    let bridge = match Bridge::spawn(&bridge_spec()) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cdsh-tui: failed to spawn bridge: {e}");
            return 1;
        }
    };

    // The core state machine — rendered by the iocraft component, mutated
    // by bridge events and keys.
    let core = Arc::new(Mutex::new(Core::new()));

    // Bridge → UI: forward the blocking receiver into a futures channel.
    let (event_tx, event_rx) = futures::channel::mpsc::unbounded();
    {
        let rx = bridge.take_rx();
        thread::spawn(move || {
            while let Ok(ev) = rx.recv() {
                if event_tx.unbounded_send(ev).is_err() {
                    return;
                }
            }
        });
    }

    // UI → bridge: the writer thread owns the child.
    let (out_tx, mut out_rx) = futures::channel::mpsc::unbounded::<core::Outbound>();
    let bridge_for_writer = Arc::new(bridge);
    {
        let bridge = Arc::clone(&bridge_for_writer);
        thread::spawn(move || {
            use futures::StreamExt;
            futures::executor::block_on(async move {
                while let Some((method_name, params)) = out_rx.next().await {
                    let _ = bridge.request(&method_name, params);
                }
            });
        });
    }

    // Handshake: initialize carries the protocol version and resume intent.
    let init = InitializeParams {
        protocol: PROTOCOL_VERSION,
        cwd: std::env::current_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
        client_info: ClientInfo {
            name: "cdsh-tui".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        },
        resume: resume_intent(),
        resume_picker: std::env::var("CUTE_DSH_TUI_OPEN_RESUME_PICKER").as_deref() == Ok("1"),
    };
    if let Err(e) = bridge_for_writer.request(
        method::INITIALIZE,
        serde_json::to_value(&init).unwrap_or(Value::Null),
    ) {
        eprintln!("cdsh-tui: initialize write failed: {e}");
        return 1;
    }

    let props = TuiAppProps {
        core: Some(Arc::clone(&core)),
        events: Some(Arc::new(futures::lock::Mutex::new(event_rx))),
        outbox: Some(out_tx),
    };

    {
        let TuiAppProps {
            core: pcore,
            events: pevents,
            outbox: pout,
        } = props;
        // Fullscreen (alt screen) on a TTY: the inline renderer's row-diff
        // anchoring can't survive WezTerm's resize reflow — every drag
        // dumped torn copies of the frame into scrollback. Alt screen has
        // no scrollback, so resize is a clean clear+full-rewrite (codex
        // does fullscreen for the same reason). Non-TTY stays inline.
        let tty = std::io::stdout().is_terminal();
        smol::block_on(async {
            let mut el = element! {
                TuiApp(core: pcore, events: pevents, outbox: pout)
            };
            let _ = if tty {
                el.render_loop().fullscreen().ignore_ctrl_c().await
            } else {
                el.render_loop().ignore_ctrl_c().await
            };
        });
    }

    // Teardown: the render loop has restored the terminal; drain state for
    // the exit report. Fullscreen's alt-screen leaves nothing behind —
    // dump the transcript to real scrollback so the session keeps a
    // record (what Ink's last frame would have left).
    let exit_state = {
        let c = core.lock().expect("core lock");
        let cols = crossterm::terminal::size()
            .map(|(w, _)| w as usize)
            .unwrap_or(100);
        (
            c.bridge_exit,
            c.stderr_tail.clone(),
            c.quit,
            c.transcript_dump(cols),
        )
    };
    bridge_for_writer.kill();
    if !exit_state.3.is_empty() {
        println!("{}", exit_state.3);
    }

    match exit_state.0 {
        Some(Some(code)) if code != 0 => {
            eprintln!("cdsh-tui: bridge exited ({code})");
            for line in &exit_state.1 {
                eprintln!("cdsh-tui bridge stderr: {line}");
            }
            code
        }
        Some(None) => {
            eprintln!("cdsh-tui: bridge exited (signal)");
            for line in &exit_state.1 {
                eprintln!("cdsh-tui bridge stderr: {line}");
            }
            1
        }
        _ => 0,
    }
}
