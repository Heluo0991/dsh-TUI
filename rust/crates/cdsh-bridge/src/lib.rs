//! `cdsh-bridge` — the versioned NDJSON protocol between the `cdsh-tui`
//! Rust frontend and the cute-dsh-tui DSH plugin running in bridge mode.
//!
//! Wire convention: newline-delimited JSON-RPC 2.0 (the same convention as
//! the official `dsh-sdk-jsonrpc-server`), extended with the interactive
//! surface (approvals, questions, resume-with-replay, cancellation, model
//! routing) the SDK protocol does not cover. See `proto.rs` for the contract.

pub mod child;
pub mod frame;
pub mod proto;

pub use child::{Bridge, BridgeEvent, BridgeSpec};
pub use frame::{decode, encode, Frame, RpcError};
pub use proto::*;

#[cfg(test)]
mod tests;
