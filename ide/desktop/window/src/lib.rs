//! Window and local WebView adapters. All calls belong to the owning STA.
mod shell;
mod web;
pub use shell::{Plan, Shell};
pub use web::{file_paths, fit, window_event, Site};
