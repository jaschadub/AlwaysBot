//! The native calls AlwaysBot needs that have no safe Rust binding,
//! kept in this one crate so that everything else can forbid `unsafe`.
//!
//! - Linux: putting a GTK window on a Wayland desktop's overlay layer
//!   ([`make_layer`], [`move_to`]).
//! - macOS: where the other windows on the screen are ([`macos::windows`])
//!   and the pointer ([`macos::pointer`]), and which programs record from a
//!   microphone ([`macos::recording`]).
//! - Windows: how long since the last key press or pointer move
//!   ([`windows::seconds_since_input`]).

#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
pub use wayland::*;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(windows)]
pub mod windows;
