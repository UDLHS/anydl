//! anydl: a fast downloader engine. Used by the `anydl` command
//! line tool and the desktop app.

/// The engine's version; the app, the extension and the CLI use the same one.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod auth;
pub mod engine;
pub mod grab;
pub mod hosts;
pub mod mirrors;
pub mod media;
pub mod meta;
pub mod probe;
pub mod resolve;
pub mod safety;
pub mod scan;
pub mod toolkit;
pub mod torrent;
pub mod youtube;
