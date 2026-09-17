//! Spawns the bridge process (the bundled `dsh --profile <name>` runtime
//! running the cute-dsh-tui plugin in bridge mode) with piped stdio and
//! pumps decoded frames into one channel for the UI event loop.

use crate::frame::{decode, encode, Frame};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// How to launch the bridge child process.
#[derive(Debug, Clone)]
pub struct BridgeSpec {
    /// Executable (e.g. `node`, or a `dsh` binary).
    pub command: String,
    /// Arguments (e.g. `["<dsh.js>", "--profile", "cute-dsh-tui"]`).
    pub args: Vec<String>,
    /// Extra environment (the frontend sets `CUTE_DSH_TUI_FRONTEND=bridge`).
    pub env: Vec<(String, String)>,
    /// Working directory for the child; `None` inherits ours.
    pub cwd: Option<String>,
}

/// What the pump threads deliver to the UI loop.
#[derive(Debug)]
pub enum BridgeEvent {
    /// A decoded protocol frame.
    Frame(Frame),
    /// One stderr line from the child (diagnostics channel — the protocol
    /// itself never rides stderr).
    Stderr(String),
    /// The child process exited.
    Exited(Option<i32>),
}

/// A live bridge child: write requests/notifications on its stdin, read
/// frames/diagnostics/exit on `rx`.
pub struct Bridge {
    child: Arc<Mutex<Child>>,
    stdin: Arc<Mutex<ChildStdin>>,
    rx: Mutex<Option<Receiver<BridgeEvent>>>,
    next_id: AtomicU64,
}

impl Bridge {
    /// Spawn the child and start the pump threads.
    pub fn spawn(spec: &BridgeSpec) -> std::io::Result<Bridge> {
        let mut cmd = Command::new(&spec.command);
        cmd.args(&spec.args)
            .stdin(Stdio::piped())
            // Stdout carries protocol frames only.
            .stdout(Stdio::piped())
            // Stderr carries diagnostics; the TUI surfaces a bounded tail.
            .stderr(Stdio::piped());
        if let Some(cwd) = &spec.cwd {
            cmd.current_dir(cwd);
        }
        for (key, value) in &spec.env {
            cmd.env(key, value);
        }
        let mut child = cmd.spawn()?;
        let stdin = child.stdin.take().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::Other, "bridge stdin missing")
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::Other, "bridge stdout missing")
        })?;
        let stderr = child.stderr.take().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::Other, "bridge stderr missing")
        })?;

        let (tx, rx) = channel::<BridgeEvent>();

        {
            let tx = tx.clone();
            thread::spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            if let Some(frame) = decode(&line) {
                                if tx.send(BridgeEvent::Frame(frame)).is_err() {
                                    return;
                                }
                            }
                        }
                    }
                }
            });
        }

        {
            let tx = tx.clone();
            thread::spawn(move || {
                let mut reader = BufReader::new(stderr);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            if tx
                                .send(BridgeEvent::Stderr(line.trim_end().to_string()))
                                .is_err()
                            {
                                return;
                            }
                        }
                    }
                }
            });
        }

        let shared = Arc::new(Mutex::new(child));
        {
            let tx = tx.clone();
            let shared = Arc::clone(&shared);
            // Exit watcher: poll `try_wait` (never a blocking `wait`, which
            // would hold the lock and deadlock `kill`/Drop).
            thread::spawn(move || loop {
                let status = shared
                    .lock()
                    .ok()
                    .and_then(|mut c| c.try_wait().ok().flatten());
                if let Some(status) = status {
                    let _ = tx.send(BridgeEvent::Exited(status.code()));
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            });
        }

        Ok(Bridge {
            child: shared,
            stdin: Arc::new(Mutex::new(stdin)),
            rx: Mutex::new(Some(rx)),
            next_id: AtomicU64::new(0),
        })
    }

    /// Take the event receiver (once — the pump thread owns it after).
    pub fn take_rx(&self) -> Receiver<BridgeEvent> {
        self.rx
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
            .unwrap_or_else(|| channel().1)
    }

    /// Send a request; returns its id for response correlation.
    pub fn request(&self, method: &str, params: Value) -> std::io::Result<u64> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let line = encode(&Frame::Request {
            id,
            method: method.to_string(),
            params,
        });
        let mut stdin = self
            .stdin
            .lock()
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "bridge stdin poisoned"))?;
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()?;
        Ok(id)
    }

    /// Answer a peer `Request` frame with an error (e.g. `-32601` for an
    /// unknown method). The protocol is server-notification-only today, so
    /// this exists to keep a future bidirectional call from wedging.
    pub fn respond_error(&self, id: u64, code: i64, message: &str) -> std::io::Result<()> {
        let line = encode(&Frame::Response {
            id,
            result: None,
            error: Some(crate::frame::RpcError {
                code: Some(code),
                message: Some(message.to_string()),
                data: Value::Null,
            }),
        });
        let mut stdin = self
            .stdin
            .lock()
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "bridge stdin poisoned"))?;
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()
    }

    /// Send a notification (no response expected).
    pub fn notify(&self, method: &str, params: Value) -> std::io::Result<()> {
        let line = encode(&Frame::Notification {
            method: method.to_string(),
            params,
        });
        let mut stdin = self
            .stdin
            .lock()
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "bridge stdin poisoned"))?;
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()
    }

    /// Terminate the child (after `shutdown`, on drop, or when unreachable).
    pub fn kill(&self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.kill();
    }
}
