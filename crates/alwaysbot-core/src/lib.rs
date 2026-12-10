//! Core building blocks for AlwaysBot: configuration, the interaction state
//! machine, do-not-disturb, persistent memory and reply parsing.
//!
//! Nothing in this crate touches audio, the network or a window, so it can be
//! tested headless and reused by any front end.

pub mod activity;
pub mod agent_access;
pub mod approval;
pub mod backup;
pub mod card;
pub mod character;
pub mod clipboard;
pub mod clock;
pub mod commands;
pub mod config;
pub mod dnd;
pub mod eggs;
pub mod face;
pub mod forgetting;
pub mod handed;
pub mod hearing;
pub mod journal;
pub mod known;
pub mod languages;
pub mod look;
pub mod memory;
pub mod mic;
pub mod mood;
pub mod moves;
pub mod notes;
pub mod notices;
pub mod paths;
pub mod permissions;
pub mod persona;
pub mod placement;
pub mod presence;
pub mod prompt;
pub mod reach;
pub mod reminders;
pub mod reply;
pub mod roam;
pub mod saved;
pub mod screenshot;
pub mod state;
pub mod states;
pub mod store;
pub mod strain;
pub mod symbiont_env;
pub mod timing;
pub mod unfinished;
pub mod update;

pub use config::Config;
pub use memory::Memory;
pub use mood::{Mood, Trick};
