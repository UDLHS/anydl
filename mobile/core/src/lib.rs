//! The phone's download list. The app talks to it with small JSON messages
//! ([`Core::call`]), and the anydl engine does the downloading.

#[cfg(target_os = "android")]
mod android;
mod jobs;

pub use jobs::Core;
