//! eget-rs: a Rust port of `eget`, the GitHub release binary installer.

pub mod config;
pub mod detect;
pub mod download_all;
pub mod error;
pub mod extract;
pub mod find;
pub mod github;
pub mod http;
pub mod install;
pub mod target;
pub mod tui;
pub mod update;
pub mod verify;

pub use error::{Error, Result};
