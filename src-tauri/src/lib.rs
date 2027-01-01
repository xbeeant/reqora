//! Shared Rust library (`reqora_lib`) linked by the GPUI desktop crate.
//!
//! The Tauri WebView shell (window setup, WebView IPC controllers,
//! `src/main.rs` and `tauri.conf.json`) has been removed. `reqora_lib` stays as
//! an `rlib` library target because `reqora-gpui` depends on `service/**`,
//! `storage`, `embedded`, `projects`, `paths` and `logging`. The `tauri` crate
//! remains a dependency only for its transport-neutral `ipc::Channel` /
//! `InvokeResponseBody` types used by streaming bridges and GPUI.

pub mod bundled_assets;
pub mod embedded;
pub mod error_log;
pub mod logging;
pub mod paths;
pub mod projects;
pub mod service;
pub mod storage;

// Wire contract + error types live in the Tauri-free reqora-core crate and are
// referenced as reqora_core::{config, error, models} directly.
