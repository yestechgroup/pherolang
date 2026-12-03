//! The Phero Lang Studio worker (ADR 0015, milestone ST3): the real
//! `phero-lsp` language server compiled to `wasm32-unknown-unknown`, driven
//! one JSON-RPC message at a time.
//!
//! The page constructs a `Studio` with the files it provides (a JSON object
//! of absolute path → text, held in a `MemoryFs`) and calls
//! `Studio::handle` with each client message. `handle` returns a JSON array
//! of the messages the server produced for it, in order: the notifications
//! the request triggered (`textDocument/publishDiagnostics`), then the
//! response when the message was a request. The server sends no requests of
//! its own, so the client never has to answer one.
//!
//! The worker is single-threaded and has no async runtime. `handle` polls
//! the server's future and drains its client socket in one loop until the
//! future completes: the socket is a capacity-one channel, so a publish only
//! progresses once the loop has taken the previous one. Nothing the server
//! awaits depends on a timer or another thread, so the loop never waits on
//! anything outside itself; a bounded spin count turns a would-be hang into
//! an error.
//!
//! On a native target the crate is empty: its dependencies are wasm32-only
//! (see `Cargo.toml`), so the workspace build never links the
//! `runtime-agnostic` server next to the stdio one.

#[cfg(target_arch = "wasm32")]
mod worker;

#[cfg(target_arch = "wasm32")]
pub use worker::Studio;
