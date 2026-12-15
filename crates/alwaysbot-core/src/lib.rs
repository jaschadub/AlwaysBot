//! Core building blocks for AlwaysBot: configuration, the interaction state
//! machine, do-not-disturb, persistent memory and reply parsing.
//!
//! Nothing in this crate touches audio, the network or a window, so it can be
//! tested headless and reused by any front end.

pub mod activity;
pub mod agent_access;
pub mod agent_session;
pub mod approval;
pub mod autostart;
pub mod backup;
pub mod brief;
pub mod brief_find;
pub mod build_info;
pub mod card;
pub mod character;
pub mod chores;
pub mod clipboard;
pub mod clock;
pub mod commands;
pub mod config;
pub mod dnd;
pub mod eggs;
pub mod endpoints;
pub mod face;
pub mod forgetting;
pub mod handed;
pub mod hearing;
pub mod ics;
pub mod instance;
pub mod journal;
pub mod keys;
pub mod known;
pub mod languages;
pub mod launcher;
pub mod lines;
pub mod links;
pub mod look;
pub mod maildir;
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
pub mod playing;
pub mod presence;
pub mod private;
pub mod prompt;
pub mod reach;
pub mod readable;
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
pub mod symbiont_setup;
pub mod text;
pub mod timing;
pub mod touch;
pub mod unfinished;
pub mod units;
pub mod update;
pub mod user_path;
pub mod web;

pub use config::Config;
pub use memory::Memory;
pub use mood::{Mood, Trick};
