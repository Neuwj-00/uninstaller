//! `uninstaller` library crate.
//!
//! Exposes the completely UI-agnostic [`engine`] module so any frontend
//! (TUI, GTK/egui/Iced/Tauri GUI, or CLI) can reuse the exact same package
//! management, smart search, safety validation, leftover scanning, and
//! execution engine.

pub mod engine;
