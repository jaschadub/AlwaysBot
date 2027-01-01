//! The `alwaysbot` command line.

mod agents;
mod ask;
mod bridge;
mod brief;
#[cfg(target_os = "linux")]
mod browser;
mod canvas;
mod character;
mod chat;
mod chores;
mod doctor;
mod doctor_fix;
mod drive;
mod echotest;
mod face;
mod hearbench;
mod home;
mod lookup;
mod mcp;
mod mcp_connect;
mod mcp_serve;
mod paths;
mod pipe;
mod remind;
mod runtime;
mod scaffold;
mod search;
mod server;
mod setup;
mod skills;
mod term;
mod tools;
mod trust;
mod typed;
mod update;
mod voice;
mod wakebench;
mod watch;

use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use alwaysbot_core::config::{validate_name, BrainKind, CloudFallback, Config};
use alwaysbot_core::dnd::{active_reason, DndReason, DndSwitch};
use alwaysbot_core::notes::{self, Vault};
use alwaysbot_core::persona::Persona;
use alwaysbot_core::symbiont_setup::{self, Readiness};
use alwaysbot_core::Memory;
use alwaysbot_core::{forgetting, saved};
use anyhow::{bail, Context, Result};
use chrono::{Duration, Local, Utc};
use clap::{Parser, Subcommand};

use crate::paths::Paths;
use crate::scaffold::Preset;

#[derive(Parser)]
#[command(
    name = "alwaysbot",
    version = alwaysbot_core::build_info::LONG_VERSION,
    about = "A local, always-on desktop AI buddy"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum OnOff {
    On,
    Off,
}

#[derive(Subcommand)]
enum HearingBenchAction {
    /// Read sentences aloud to make a test set with your voice and microphone
    Record {
        /// Folder for the recordings; `hearing-bench` in AlwaysBot's folder by default
        dir: Option<PathBuf>,
        /// How many sentences to read
        #[arg(long, default_value_t = 20)]
        count: usize,
    },
    /// Measure end-of-speech detection and speech recognition on a test set
    Run {
        /// Folder of recordings; `hearing-bench` in AlwaysBot's folder by default
        dir: Option<PathBuf>,
        /// Whisper model files to compare; the configured one by default
        #[arg(long = "model")]
        models: Vec<PathBuf>,
        /// Use Whisper's own settings instead of the tuned ones, to compare
        #[arg(long)]
        untuned: bool,
        /// Processor threads for speech recognition
        #[arg(long)]
        threads: Option<i32>,
        /// Words to expect instead of the bot's name and voice.words ("" for none)
        #[arg(long)]
        prompt: Option<String>,
        /// Pause in seconds that ends speech, instead of voice.silence_seconds
        #[arg(long)]
        silence: Option<f32>,
        /// Recognize each recording whole, skipping end-of-speech detection
        #[arg(long)]
        whole: bool,
        /// Show every recording, not only the misheard ones
        #[arg(long, short)]
        verbose: bool,
        /// Change one Whisper setting, as name=on or name=off (fit_audio,
        /// fast_decode, fallback, gpu); may be given more than once
        #[arg(long)]
        set: Vec<String>,
        /// End speech by loudness alone, as before the voice detector
        #[arg(long)]
        loudness_only: bool,
        /// Finish early on whole requests (on) or always wait the full pause
        /// (off), instead of voice.quick_finish
        #[arg(long)]
        quick: Option<OnOff>,
        /// Do not recognize during short pauses: every recording is
        /// recognized after the full pause, as before
        #[arg(long)]
        no_ahead: bool,
        /// The short pause in seconds after which a whole request is recognized ahead
        #[arg(long)]
        quick_pause: Option<f32>,
    },
}

#[derive(Subcommand)]
enum Command {
    /// Name your bot and choose its brain
    Init {
        /// What to call the bot
        #[arg(long)]
        name: Option<String>,
        /// A ready-made personality: cheerful, dry, calm, nerdy, grumpy or pirate
        #[arg(long, conflicts_with = "personality")]
        persona: Option<Persona>,
        /// How the bot should behave, in your own words
        #[arg(long)]
        personality: Option<String>,
        /// symbiont, direct, claude-code, codex, cursor or opencode
        #[arg(long)]
        brain: Option<BrainKind>,
    },
    /// Chat with your bot in the terminal
    Chat {
        /// Send one message and exit; without it an interactive chat starts
        message: Vec<String>,
    },
    /// Show the bot's face in the terminal, with a chat that opens as you type
    Face {
        /// Insist on voice, and say what is missing if it cannot start
        #[arg(long, conflicts_with = "no_voice")]
        voice: bool,
        /// Keep the face silent and deaf even when voice is set up
        #[arg(long)]
        no_voice: bool,
    },
    /// Talk to your bot out loud: wake word, microphone and speakers
    Listen,
    /// Teach the bot its wake word from your own voice
    Wake {
        #[command(subcommand)]
        action: WakeAction,
    },
    /// Measure how well talking over the bot works in this room
    EchoTest,
    /// Show the microphone level, then say something and see what the bot heard
    MicTest {
        /// Seconds to wait for you to start talking
        #[arg(long, default_value_t = 8.0)]
        wait: f32,
    },
    /// Measure how fast and how well the bot understands speech
    HearingBench {
        #[command(subcommand)]
        action: HearingBenchAction,
    },
    /// Show whether the bot thinks you are on a call, and who is using the
    /// microphone or camera (what auto-mute in the desktop app looks at)
    Calls {
        /// Keep looking and say when a call starts and ends
        #[arg(long)]
        watch: bool,
    },
    /// Show whether music or a video is playing, as the desktop app sees it
    /// (players and browsers; never titles, never the sound itself)
    Media {
        /// Keep looking and say when music or a video starts and stops
        #[arg(long)]
        watch: bool,
    },
    /// List the microphones and speakers the bot can use
    Devices {
        #[cfg_attr(
            target_os = "linux",
            doc = "Also list every name ALSA offers (hw:, plughw:, dmix: and so on)"
        )]
        #[cfg_attr(
            not(target_os = "linux"),
            doc = "Also list every microphone and speaker name the system offers"
        )]
        #[arg(long)]
        all: bool,
    },
    /// Text-only chat: just type, with the microphone closed and replies
    /// not spoken. Without on or off, says whether it is on
    TextOnly {
        #[arg(value_parser = ["on", "off"])]
        state: Option<String>,
    },
    /// Start the desktop face when you log in. Without on or off, says
    /// whether it does
    Autostart {
        #[arg(value_parser = ["on", "off", "status"])]
        state: Option<String>,
    },
    /// Put AlwaysBot in the desktop's app menu, for a copy no package
    /// installed (a release tarball or your own build). Without on or off,
    /// says whether it is there
    #[cfg_attr(not(target_os = "linux"), command(hide = true))]
    Launcher {
        #[arg(value_parser = ["on", "off", "status"])]
        state: Option<String>,
    },
    /// Do not disturb: no wake word, no talking
    Dnd {
        #[command(subcommand)]
        action: DndAction,
    },
    /// See or erase what the bot remembers
    Memory {
        #[command(subcommand)]
        action: MemoryAction,
    },
    /// Connect folders of Markdown notes, such as an Obsidian vault
    Notes {
        #[command(subcommand)]
        action: NotesAction,
    },
    /// Show or change which brain answers
    Brain {
        #[command(subcommand)]
        action: BrainAction,
    },
    /// Answer with a model on your own server, such as a home GPU
    Server {
        #[command(subcommand)]
        action: ServerAction,
    },
    /// Set up the Symbiont project the bot runs in, and its permissions
    Symbiont {
        #[command(subcommand)]
        action: SymbiontAction,
    },
    /// What the bot can reach: list its tools, add a web API, remove one
    Tools {
        #[command(subcommand)]
        action: ToolsAction,
    },
    /// Look things up on the web: choose a search provider, turn the page reader on
    Search {
        #[command(subcommand)]
        action: SearchAction,
    },
    /// Watches: be told when something new turns up, such as mail from
    /// someone. The desktop app looks at them every few minutes
    Watch {
        #[command(subcommand)]
        action: watch::WatchAction,
    },
    /// Home Assistant: connect it, pick what the bot may see and use
    Home {
        #[command(subcommand)]
        action: home::HomeAction,
    },
    /// Programs on this computer or your home network that speak MCP: add
    /// them, turn tools on; and let coding agents call AlwaysBot
    Mcp {
        #[command(subcommand)]
        action: mcp::McpAction,
    },
    /// Your Proton Drive: let the bot look into it, through Proton's own
    /// program
    Drive {
        #[command(subcommand)]
        action: drive::DriveAction,
    },
    /// Skills in the SKILL.md format: give them to the bot, and say what
    /// their scripts may reach
    Skills {
        #[command(subcommand)]
        action: skills::SkillsAction,
    },
    /// Run AlwaysBot's bridge for MCP and drive tools (started by
    /// `alwaysbot symbiont up` when something is turned on)
    Bridge {
        /// Stop when this process ends
        #[arg(long, hide = true)]
        parent: Option<u32>,
    },
    /// Tool calls that wait for your yes or no: list, allow or deny them
    Approvals {
        #[command(subcommand)]
        action: Option<ApprovalsAction>,
    },
    /// The pet's look: list character packs, check one, choose one
    Character {
        #[command(subcommand)]
        action: CharacterAction,
    },
    /// What the bot did on your behalf and which permission allowed it
    Activity {
        /// Only today's entries
        #[arg(long)]
        today: bool,
        /// Every entry kept, not only the newest
        #[arg(long, conflicts_with = "today")]
        all: bool,
        /// Delete the whole log
        #[arg(long, conflicts_with_all = ["today", "all"])]
        clear: bool,
        /// With --clear, do not ask first
        #[arg(long, requires = "clear")]
        yes: bool,
    },
    /// Which coding agents the canvas's agents sheet watches
    Agents {
        #[command(subcommand)]
        action: agents::Action,
    },
    /// Put sheets on the canvas from a script, and see what is on it
    Canvas {
        #[command(subcommand)]
        action: CanvasAction,
    },
    /// Save memory, settings, reminders, standing answers and characters
    /// in one file (secrets left out unless asked)
    Backup {
        /// Where to write it; ~/AlwaysBot-backup-<date>.zip by default
        file: Option<PathBuf>,
        /// Also keep the activity log
        #[arg(long)]
        activity: bool,
        /// Also keep the Symbiont project's tokens and keys (.env)
        #[arg(long)]
        include_secrets: bool,
    },
    /// Put the morning brief together now and print it: calendar, weather,
    /// reminders and unread mail, as `[brief]` turns them on. Nothing goes
    /// to a brain
    Brief {
        /// Only say when the next brief comes by itself
        #[arg(long)]
        next: bool,
        /// List calendars and mail folders found on this computer
        #[arg(long, conflicts_with = "next")]
        find: bool,
    },
    /// Put back what a backup holds, after checking it and saving what is
    /// here now
    Restore {
        file: PathBuf,
        /// Do not ask first
        #[arg(long)]
        yes: bool,
    },
    /// Check that everything the bot needs is in place
    Doctor {
        /// Offer to repair what can be repaired safely, asking before each
        #[arg(long)]
        fix: bool,
        /// With --fix: make every repair without asking
        #[arg(long, requires = "fix")]
        yes: bool,
        /// With --fix: only list the repairs, change nothing
        #[arg(long, requires = "fix", conflicts_with = "yes")]
        dry_run: bool,
    },
    /// Look for a newer AlwaysBot, or download and check it (goes online)
    Update {
        #[command(subcommand)]
        action: UpdateAction,
    },
}

#[derive(Subcommand)]
enum CanvasAction {
    /// Put a Markdown file on the canvas as a sheet, or apply A2UI
    /// messages; `-` reads what is piped in
    Put {
        file: PathBuf,
        /// The sheet's title; the file's name by default (Markdown only)
        #[arg(long)]
        title: Option<String>,
        /// The sheet's name, such as s_build, to replace it later; made
        /// from the title by default (Markdown only)
        #[arg(long)]
        name: Option<String>,
        /// The board to put it on; the open one by default
        #[arg(long)]
        board: Option<String>,
    },
    /// Put a sheet on the canvas that keeps itself up to date while the
    /// canvas is open. No model is asked
    Live {
        #[command(subcommand)]
        what: canvas::Live,
        /// The board to put it on; the open one by default
        #[arg(long, global = true)]
        board: Option<String>,
    },
    /// Items made by describing them: list them, or pass them on as files
    Items {
        #[command(subcommand)]
        action: canvas::Items,
        /// The board to put an item on; the open one by default
        #[arg(long, global = true)]
        board: Option<String>,
    },
    /// Say whether the canvas understands a file, and change nothing
    Check { file: PathBuf },
    /// List the sheets, board by board
    List,
    /// Open the canvas in the desktop app that is running
    Open,
}

#[derive(Subcommand)]
enum UpdateAction {
    /// Ask GitHub whether a newer release is out
    Check,
    /// Download the newest release into ~/Downloads and check its checksum
    /// and signature; shows the command that installs it
    Download,
}

#[derive(Subcommand)]
enum CharacterAction {
    /// Show the characters to choose from
    List,
    /// Check a character pack folder before using or sharing it
    Check { folder: PathBuf },
    /// Write a page that shows a pack as the pet window draws it
    Preview {
        folder: PathBuf,
        /// Where to write the page
        #[arg(long, default_value = "character-preview.html")]
        out: PathBuf,
    },
    /// Choose the pet's character, by the name `character list` shows
    Use { name: String },
    /// Print the folder for your own character packs
    Folder,
    /// List the characters in the character store (goes online)
    Browse {
        /// The order: newest, name or popular (featured first, then the
        /// most votes on the store's GitHub page)
        #[arg(long, default_value = "newest", value_parser = ["newest", "name", "popular"])]
        sort: String,
    },
    /// Add a character from the character store (goes online)
    Add {
        /// The pack's name, as `character browse` shows it
        id: String,
        /// Add it without asking first
        #[arg(long)]
        yes: bool,
        /// Choose it as the pet's character once added
        #[arg(long = "use")]
        choose: bool,
    },
    /// Remove a character that was added from the store
    Remove { id: String },
    /// Build the store's index and preview pages from a folder of packs
    #[command(hide = true)]
    Index {
        /// The folder holding one folder per pack
        packs: PathBuf,
        /// Where to write index.json and previews/
        #[arg(long, default_value = ".")]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum WakeAction {
    /// Record yourself saying the wake phrase and build the wake word
    Train {
        /// How many recordings to take
        #[arg(long, default_value_t = 5)]
        recordings: usize,
    },
    /// Record a wake word test set with your voice, room and microphone
    Record {
        /// Folder for the set; `wake-bench` in AlwaysBot's folder by default
        dir: Option<PathBuf>,
        /// Minutes of room sound without the wake phrase
        #[arg(long, default_value_t = 10.0)]
        minutes: f32,
    },
    /// Compare the wake word as AlwaysBot used rustpotter before with
    /// rustpotter-ng now, on a test set: wakes, false wakes, first words, CPU
    Bench {
        /// Folder of the test set; `wake-bench` in AlwaysBot's folder by default
        dir: Option<PathBuf>,
        /// Also write the results as a Markdown table to this file
        #[arg(long)]
        report: Option<PathBuf>,
        /// List every false wake and what was heard for each request
        #[arg(long)]
        verbose: bool,
    },
}

#[derive(Subcommand)]
enum DndAction {
    /// Turn do-not-disturb on
    On {
        /// Turn it off again after this many minutes
        #[arg(long)]
        minutes: Option<u32>,
    },
    /// Turn do-not-disturb off
    Off,
    /// Show whether do-not-disturb is active and why
    Status,
}

#[derive(Subcommand)]
enum MemoryAction {
    /// List what is saved: facts with where they came from, the
    /// conversation, summaries and copies in your notes
    Show,
    /// Forget one item everywhere it is saved, by the number `memory show`
    /// prints: a fact (12), a journal entry (j7), a standing answer
    /// (a:weather) or `location`
    Forget {
        id: String,
        /// Only say what would be removed
        #[arg(long)]
        dry_run: bool,
    },
    /// Change the words of an item `memory show` lists (12, j7, location),
    /// or a standing answer to always or never (a:weather never)
    Edit {
        id: String,
        /// The new words
        #[arg(required = true)]
        text: Vec<String>,
    },
    /// Keep a fact in every message to the brain (12 or f12), even once
    /// there are too many facts to send them all
    Pin { id: String },
    /// Stop keeping a fact in every message; it is then looked up when a
    /// message matches it
    Unpin { id: String },
    /// Search earlier conversations for some words, as the bot does when
    /// you ask about one
    Search {
        #[arg(required = true)]
        words: Vec<String>,
    },
    /// Tidy memory now: find repeated facts, facts your own words do not
    /// back up and facts a newer one replaced. With memory.tidy_ask on
    /// (the default) they are only suggested; `memory accept` takes them
    /// out
    Tidy {
        /// Only say what would be taken out
        #[arg(long)]
        dry_run: bool,
    },
    /// List what tidy-ups suggest taking out and what they took out in
    /// the last 30 days, to put back
    Tidied,
    /// Take out what a tidy-up suggested, by the number `memory tidied`
    /// prints (t3 or 3), or all of them
    Accept { id: String },
    /// Put back something a tidy-up took out, or keep a fact it suggested
    /// taking out, by the number `memory tidied` prints (t3 or 3); no
    /// tidy-up suggests that fact again
    Restore { id: String },
    /// Turn the private conversation on or off, or say whether it is on.
    /// While it is on nothing new is saved
    Private {
        #[arg(value_parser = ["on", "off"])]
        state: Option<String>,
    },
    /// Erase all conversations, facts and summaries
    Wipe {
        /// Confirm that everything should be erased
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum NotesAction {
    /// Let the bot look things up in a folder of notes
    Add {
        /// The vault's folder
        path: PathBuf,
        /// Also let the bot write its facts and session summaries there
        #[arg(long)]
        write: bool,
    },
    /// Disconnect a folder of notes; the notes themselves are left alone
    Remove { path: PathBuf },
    /// Show the connected folders
    List,
    /// Show which notes the bot would find for some words
    Search { query: Vec<String> },
    /// Build the search index of the connected folders again from scratch
    Reindex,
}

#[derive(Subcommand)]
enum BrainAction {
    /// Show the main and fallback brain
    Show,
    /// Look for model servers on this computer (Ollama, LM Studio, Unsloth
    /// and others) and answer with one of their models
    Find,
    /// Choose the main brain: symbiont, direct, claude-code, codex, cursor,
    /// opencode, or a personal agent: openclaw or hermes
    Set {
        kind: BrainChoice,
        /// For openclaw: the agent to ask, such as main (sent as openclaw/main)
        #[arg(long)]
        agent: Option<String>,
        /// For openclaw or hermes: the agent's address, when not the usual one
        #[arg(long)]
        url: Option<String>,
        /// For openclaw or hermes: the environment variable (or Symbiont .env
        /// entry) holding the agent's key
        #[arg(long)]
        key_env: Option<String>,
        /// Brain to use when the main one cannot be reached
        #[arg(long, conflicts_with = "no_fallback")]
        fallback: Option<BrainKind>,
        /// Do not fall back to another brain
        #[arg(long)]
        no_fallback: bool,
    },
    /// Choose what a fallback in the cloud is sent when the main brain runs
    /// on this computer or your own server: just-the-question (the
    /// default), everything, or never
    CloudFallback { choice: CloudFallback },
    /// Choose the model a coding agent brain uses, such as haiku or sonnet
    /// for Claude Code
    Model {
        /// The model's name, as the agent knows it
        #[arg(
            required_unless_present = "agent_default",
            conflicts_with = "agent_default"
        )]
        name: Option<String>,
        /// The coding agent to set it for; the main brain when left out
        #[arg(long)]
        brain: Option<BrainKind>,
        /// Leave the choice to the agent
        #[arg(long)]
        agent_default: bool,
    },
    /// Keep one Claude Code conversation that you can open yourself with
    /// `claude --resume` in its folder, instead of a fresh run per message.
    /// Off by default. Without on or off, says how it is set
    KeepSession {
        state: Option<OnOff>,
        /// The folder Claude Code runs in; AlwaysBot's own `claude-code`
        /// folder when no folder is set
        #[arg(long)]
        folder: Option<PathBuf>,
    },
}

/// What `brain set` takes: a brain, or a personal agent the `direct`
/// brain talks to.
#[derive(Clone, Copy)]
enum BrainChoice {
    Kind(BrainKind),
    Agent(alwaysbot_core::endpoints::AgentPreset),
}

impl std::str::FromStr for BrainChoice {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if let Ok(kind) = s.parse::<BrainKind>() {
            return Ok(BrainChoice::Kind(kind));
        }
        s.parse().map(BrainChoice::Agent).map_err(|_| {
            format!(
                "unknown brain '{s}', expected one of: symbiont, direct, claude-code, \
                     codex, cursor, opencode, openclaw, hermes"
            )
        })
    }
}

#[derive(Subcommand)]
enum ServerAction {
    /// Test a server, pick a model and answer with it from now on
    Use {
        /// Such as 192.168.1.20, gpu-box:11434 or http://gpu-box:8000/v1;
        /// left out, the saved one
        address: Option<String>,
        /// The model to use; left out, the biggest one the server has
        #[arg(long)]
        model: Option<String>,
        /// Environment variable (or Symbiont .env entry) holding the
        /// server's key, for a server that wants one
        #[arg(long)]
        key_env: Option<String>,
        /// Where the server runs, for an address that does not show it:
        /// my-server or cloud
        #[arg(long)]
        reach: Option<alwaysbot_core::reach::Reach>,
    },
    /// Check that the server answers and list its models, changing nothing
    Test {
        /// Another address to try; left out, the saved one
        address: Option<String>,
    },
    /// Answer with the model on this computer again; the server stays saved
    Off,
}

#[derive(Subcommand)]
enum SymbiontAction {
    /// Create the Symbiont project with the bot's agent, tools and policy
    Init {
        /// Permissions to start with: open, ask or locked
        #[arg(long, default_value = "open")]
        permissions: Preset,
    },
    /// Switch the bot's permissions: open (tools that change something ask
    /// first), ask (every tool asks first) or locked (no tools)
    Permissions { preset: Option<Preset> },
    /// Start `symbi up` in the project, on the ports AlwaysBot is set to use
    Up,
    /// Print where the Symbiont project lives
    Path,
}

#[derive(Subcommand)]
enum ApprovalsAction {
    /// Show the tool calls that wait for an answer (the default)
    List,
    /// Let a waiting tool call run, by the id `approvals` shows
    Allow { id: String },
    /// Turn a waiting tool call down
    Deny { id: String },
}

#[derive(Subcommand)]
enum ToolsAction {
    /// Show every tool and what it may reach
    List,
    /// Turn a web API into a tool that may reach that one address only
    ///
    /// Example: alwaysbot tools add-api stock_quote
    ///   --url "https://api.example.com/v1/quote/{symbol}?currency={currency}"
    ///   --description "Latest price of a stock by its ticker symbol."
    ///   --key-env STOCK_API_KEY
    #[command(verbatim_doc_comment)]
    AddApi {
        /// Name of the tool: lowercase letters, digits and _
        name: String,
        /// The address, with {argument} where the bot fills something in.
        /// Arguments go in the path or the query, never in the host
        #[arg(long)]
        url: String,
        /// One line on what the tool is for; the model decides from it
        #[arg(long)]
        description: String,
        /// NAME of the environment variable that holds the API's key
        /// (never the key itself)
        #[arg(long, value_name = "NAME")]
        key_env: Option<String>,
        /// Header the key is sent in
        #[arg(long, default_value = "authorization")]
        header: String,
        /// What comes before the key in that header
        #[arg(long, default_value = "Bearer ")]
        prefix: String,
        /// An argument that is free text (a search phrase) rather than one
        /// word. Only for arguments in the query
        #[arg(long, value_name = "ARGUMENT")]
        text: Vec<String>,
        /// The address is a service on this computer or your home network,
        /// given by its number (http://127.0.0.1:8123). Off by default
        #[arg(long)]
        local: bool,
        /// GET (the default) only reads. POST, PUT, PATCH or DELETE change
        /// something, so the bot asks you before every call
        #[arg(long, default_value = "GET")]
        method: String,
        /// JSON to send, with {argument} inside its strings.
        /// Example: --body '{"entity_id": "light.{room}"}'
        #[arg(long)]
        body: Option<String>,
    },
    /// Remove a tool and what it was allowed to reach
    Remove { name: String },
}

#[derive(Subcommand)]
enum SearchAction {
    /// Choose who answers the bot's web searches: searxng, brave, tavily,
    /// ollama, agent (Claude Code with only its web tools) or off
    Use {
        provider: alwaysbot_core::web::Provider,
        /// Where your SearXNG answers (default http://127.0.0.1:8888)
        #[arg(long)]
        url: Option<String>,
        /// NAME of the environment variable with the provider's key
        /// (default BRAVE_API_KEY, TAVILY_API_KEY or OLLAMA_API_KEY)
        #[arg(long, value_name = "NAME")]
        key_env: Option<String>,
    },
    /// Let the bot read web pages you send it or that a search found
    Reader { state: OnOff },
    /// Let the bot open pages that need JavaScript in a sandboxed browser
    /// with an empty profile. Off by default, reads only, asks every time
    Browser {
        state: OnOff,
        /// The browser to use instead of the first Chrome, Chromium, Brave
        /// or Edge found
        #[arg(long)]
        program: Option<String>,
    },
    /// Open one address in the sandboxed browser and print what the bot
    /// would read there
    Browse { url: String },
    /// Close the sandbox around the browser (started by the helper)
    #[cfg(target_os = "linux")]
    #[command(hide = true)]
    BrowserJail {
        #[arg(long)]
        program: PathBuf,
        #[arg(long)]
        profile: PathBuf,
        #[arg(long)]
        proxy_port: u16,
    },
    /// Show how web lookups are set up and whether they work
    Status,
    /// Run the helper behind the page reader, the browser and the agent provider
    /// (`alwaysbot symbiont up` starts it by itself)
    Serve {
        /// Stop when the program that started it ends
        #[arg(long, hide = true)]
        with_parent: bool,
    },
}

fn ask(question: &str, default: &str) -> Result<String> {
    print!("{question} [{default}]: ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    let answer = answer.trim();
    Ok(if answer.is_empty() { default } else { answer }.to_string())
}

async fn init(
    paths: &Paths,
    mut config: Config,
    name: Option<String>,
    persona: Option<Persona>,
    personality: Option<String>,
    brain: Option<BrainKind>,
) -> Result<()> {
    let interactive = std::io::stdin().is_terminal();
    config.bot.name = match name {
        Some(name) => name,
        None if interactive => ask("What should your bot be called?", &config.bot.name)?,
        None => config.bot.name,
    };
    validate_name(&config.bot.name)?;
    // A file that only holds settings changed before setup (no birthday
    // yet) still gets the full setup.
    let first_setup = Config::is_first_run(&paths.config());
    let new_install = paths.is_new_install();
    let persona = match persona {
        Some(persona) => Some(persona),
        None if interactive && first_setup && personality.is_none() => {
            println!("Pick a personality:");
            for persona in Persona::ALL {
                println!("  {:<9} {}", persona.as_str(), persona.summary());
            }
            let answer = ask("Personality", Persona::Cheerful.as_str())?;
            Some(answer.parse::<Persona>().map_err(anyhow::Error::msg)?)
        }
        None => None,
    };
    if let Some(persona) = persona {
        config.bot.personality = persona.personality().to_string();
    }
    if let Some(personality) = personality {
        config.bot.personality = personality;
    }
    // The bot's birthday is the day it was first set up.
    if config.bot.born.is_none() {
        config.bot.born = Some(Local::now().date_naive());
    }
    let mut todo = Vec::new();
    if let Some(kind) = brain {
        symbiont_allowed(symbiont_setup::supported(), [Some(kind)])?;
        set_brain(&mut config, kind, None, false);
    }
    // With --brain it takes the best model rather than stop to ask.
    if looks_for_model(first_setup, brain) {
        todo = setup::choose_local_model(&mut config, interactive && brain.is_none()).await?;
    }
    config.save(&paths.config())?;
    if new_install {
        // The desktop app's first start is still to come, and by then this
        // is no longer a new install. Not worth failing the setup for.
        if let Err(e) = paths.start_as_pet() {
            eprintln!("could not set the desktop app to start as the pet: {e}");
        }
    }

    println!(
        "{} is set up. Wake phrase: \"{}\". Brain: {}.",
        config.bot.name,
        config.bot.wake_phrase(),
        config.brain.kind.as_str()
    );
    println!("Settings are in {}", paths.config().display());
    if config.brain.kind == BrainKind::Symbiont && !paths.symbiont().join("symbiont.toml").exists()
    {
        // A model still to download comes first: the runtime answers with it.
        for line in &todo {
            println!("{line}");
        }
        match Readiness::here().steps() {
            Some(steps) => println!("Next: {steps}, then `alwaysbot doctor`."),
            None => println!(
                "{}. {}",
                symbiont_setup::UNAVAILABLE,
                symbiont_setup::INSTEAD
            ),
        }
    } else {
        for line in &todo {
            println!("{line}");
        }
        let then = if todo.is_empty() {
            "Next"
        } else {
            "After that"
        };
        println!("{then}: `alwaysbot chat`.");
        if config.brain.kind == BrainKind::Direct && first_setup {
            if let Some(switch) = Readiness::here().switch() {
                println!("For tools such as the weather, under permissions you control: {switch}.");
            }
        }
    }
    Ok(())
}

/// Whether `init` looks for a local model: on a first setup of the `direct`
/// brain, whether or not `--brain direct` named it, so both ways end with
/// the same model and say which. The Symbiont brain too: `symbiont init`
/// hands that model to the runtime, so it must be one that is installed.
/// Other brains are left alone.
fn looks_for_model(first_setup: bool, brain: Option<BrainKind>) -> bool {
    first_setup && brain.is_none_or(|kind| matches!(kind, BrainKind::Direct | BrainKind::Symbiont))
}

/// Refuses the Symbiont brain, as the main brain or the fallback, where
/// Symbiont is not available: the bot could not answer with it.
fn symbiont_allowed<const N: usize>(supported: bool, kinds: [Option<BrainKind>; N]) -> Result<()> {
    if !supported && kinds.contains(&Some(BrainKind::Symbiont)) {
        bail!(
            "{}, so the bot could not answer with it. {}",
            symbiont_setup::UNAVAILABLE,
            symbiont_setup::INSTEAD
        );
    }
    Ok(())
}

fn set_brain(config: &mut Config, kind: BrainKind, fallback: Option<BrainKind>, none: bool) {
    config.brain.kind = kind;
    if none {
        config.brain.fallback = None;
    } else if let Some(fallback) = fallback {
        config.brain.fallback = Some(fallback);
    }
    // A brain cannot be its own fallback.
    if config.brain.fallback == Some(kind) {
        config.brain.fallback = None;
    }
}

/// `config` with the moves of the chosen character, so the bot knows it has
/// them and `/move` can name them.
fn with_moves(paths: &Paths, mut config: Config) -> Config {
    let character = alwaysbot_core::character::chosen(paths, &config.bot.character);
    config.bot.moves = character.repertoire().names();
    config.bot.move_lines = character.move_lines();
    config
}

/// The configuration as `/brain`, `/name` or `/character` just saved it, or
/// `old` when it cannot be read.
fn started_over(paths: &Paths, old: &Config) -> Config {
    with_moves(
        paths,
        Config::load(&paths.config()).unwrap_or_else(|_| old.clone()),
    )
}

/// Turns text-only chat on or off, or says whether it is on. A desktop face
/// that is running is told, so it closes or opens its microphone at once;
/// it saves the choice itself.
/// The desktop program to start at login: the one next to this program,
/// else the one on `PATH`.
fn desktop_program() -> Result<PathBuf> {
    use alwaysbot_core::autostart::{self, DESKTOP_PROGRAM};
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(DESKTOP_PROGRAM)))
        .filter(|path| path.is_file());
    match beside.or_else(|| autostart::on_path(DESKTOP_PROGRAM)) {
        Some(found) => Ok(autostart::program_for(&found)),
        None => bail!(
            "could not find {DESKTOP_PROGRAM}; install the desktop package, or turn this on \
             in the desktop face's settings (Start at login), which also works for the AppImage"
        ),
    }
}

/// The icon the app menu shows for AlwaysBot.
const MENU_ICON: &[u8] = include_bytes!("../../alwaysbot-desktop/icons/128x128.png");

fn launcher(state: Option<&str>) -> Result<()> {
    use alwaysbot_core::launcher;
    if !cfg!(target_os = "linux") {
        const ELSEWHERE: &str = "the app menu entry is for Linux";
        // Asking how things stand is answered; only a change is refused.
        if matches!(state, None | Some("status")) {
            println!(
                "Nothing to do here: {ELSEWHERE}; on a Mac, AlwaysBot.app is in Applications."
            );
            return Ok(());
        }
        bail!("{ELSEWHERE}; on a Mac, AlwaysBot.app is in Applications");
    }
    let data_home = launcher::data_home()
        .context("neither XDG_DATA_HOME nor HOME is set, so there is no app menu folder")?;
    let entry = launcher::entry_path(&data_home);
    let package = launcher::installed_by_package(&launcher::system_folders());
    match state {
        Some("on") => {
            if let Some(found) = &package {
                println!(
                    "AlwaysBot is already in the app menu from its package ({}); nothing to add.",
                    found.display()
                );
                return Ok(());
            }
            // By its full path: the desktop's own PATH may not have the
            // folder it is in (such as ~/.local/bin before the next login).
            let program = desktop_program()?;
            let program =
                alwaysbot_core::autostart::on_path(&program.to_string_lossy()).unwrap_or(program);
            let program = program.canonicalize().unwrap_or(program);
            launcher::enable(&data_home, &program, MENU_ICON)?;
            println!(
                "AlwaysBot is in the app menu: {} starts {}. It can take a moment, or a new \
                 login, before the menu shows it.",
                entry.display(),
                program.display()
            );
        }
        Some("off") => {
            if launcher::disable(&data_home)? {
                println!("Removed AlwaysBot from the app menu ({}).", entry.display());
            } else {
                println!("AlwaysBot had no app menu entry of its own; nothing to remove.");
            }
        }
        _ => match (launcher::ours(&entry), &package) {
            (Some(true), _) => println!(
                "AlwaysBot is in the app menu ({}). `alwaysbot launcher off` removes it.",
                entry.display()
            ),
            (Some(false), _) => println!(
                "{} exists but was not written by AlwaysBot, so it is left alone.",
                entry.display()
            ),
            (None, Some(found)) => println!(
                "AlwaysBot is in the app menu from its package ({}).",
                found.display()
            ),
            (None, None) => {
                println!("AlwaysBot is not in the app menu. `alwaysbot launcher on` adds it.")
            }
        },
    }
    Ok(())
}

fn autostart(state: Option<&str>) -> Result<()> {
    use alwaysbot_core::autostart::{self, Compositor, Status};
    if let Some(compositor) = Compositor::of_session() {
        return compositor_autostart(compositor, state);
    }
    let folder = autostart::folder()
        .context(alwaysbot_core::autostart::unsupported().unwrap_or(
            "neither XDG_CONFIG_HOME nor HOME is set, so there is no autostart folder",
        ))?;
    let entry = folder.join(autostart::FILE_NAME);
    match state {
        Some("on") => {
            let program = desktop_program()?;
            autostart::enable(&folder, &program)?;
            println!(
                "AlwaysBot starts at login: {} runs {}.",
                entry.display(),
                program.display()
            );
        }
        Some("off") => {
            if autostart::disable(&folder)? {
                println!(
                    "AlwaysBot no longer starts at login (removed {}).",
                    entry.display()
                );
            } else {
                println!("AlwaysBot did not start at login; nothing to remove.");
            }
        }
        _ => match autostart::status(&folder) {
            Status::On { exec } => println!(
                "AlwaysBot starts at login ({} runs {exec}). `alwaysbot autostart off` stops that.",
                entry.display()
            ),
            Status::Off => println!(
                "AlwaysBot does not start at login. `alwaysbot autostart on` turns that on."
            ),
            Status::Other => println!(
                "{} exists but was not written by AlwaysBot, so it is left alone.",
                entry.display()
            ),
        },
    }
    Ok(())
}

/// `alwaysbot autostart` on Hyprland and Sway, which start what their own
/// configuration file says rather than autostart entries.
fn compositor_autostart(
    compositor: alwaysbot_core::autostart::Compositor,
    state: Option<&str>,
) -> Result<()> {
    use alwaysbot_core::autostart;
    let path = compositor
        .config()
        .context("neither XDG_CONFIG_HOME nor HOME is set, so there is no configuration folder")?;
    let name = compositor.name();
    match state {
        Some(word @ ("on" | "off")) => {
            let on = word == "on";
            let program = if on {
                desktop_program()?
            } else {
                std::path::PathBuf::from(autostart::DESKTOP_PROGRAM)
            };
            let changed = autostart::set_compositor_line(&path, compositor, on, &program)?;
            match (on, changed) {
                (true, true) => println!(
                    "AlwaysBot starts with {name}: added a start line to {}.",
                    path.display()
                ),
                (true, false) => {
                    println!("AlwaysBot already starts with {name} ({}).", path.display())
                }
                (false, true) => println!(
                    "AlwaysBot no longer starts with {name} (removed its line from {}).",
                    path.display()
                ),
                (false, false) => {
                    println!("AlwaysBot did not start with {name}; nothing to remove.")
                }
            }
        }
        _ => {
            if autostart::compositor_status(&path) {
                println!(
                    "AlwaysBot starts with {name} (a line in {}). `alwaysbot autostart off` removes it.",
                    path.display()
                );
            } else {
                println!(
                    "AlwaysBot does not start with {name}. `alwaysbot autostart on` adds a line to {}.",
                    path.display()
                );
            }
        }
    }
    Ok(())
}

fn text_only(paths: &Paths, config: &Config, state: Option<&str>) -> Result<()> {
    let wanted = match state {
        Some("on") => Some(true),
        Some("off") => Some(false),
        _ => None,
    };
    let Some(on) = wanted else {
        if config.voice.text_only {
            println!(
                "Text-only chat is on: the microphone stays closed and replies are not spoken. \
                 `alwaysbot text-only off` (or /text in a chat) turns voice back on."
            );
        } else {
            println!(
                "Text-only chat is off; the bot listens and speaks when voice is set up. \
                 `alwaysbot text-only on` (or /text in a chat) turns that off."
            );
        }
        return Ok(());
    };
    let word = if on { "text-only-on" } else { "text-only-off" };
    if tell_desktop(paths, word) {
        println!("Told the running desktop face; it saves the choice for the next start too.");
        return Ok(());
    }
    Config::save_text_only(&paths.config(), on)?;
    if on {
        println!(
            "Text-only chat is on: the microphone stays closed and replies are not spoken, \
             from the next start of the face or the pet."
        );
    } else {
        println!("Text-only chat is off: voice is used again where it is set up.");
    }
    Ok(())
}

/// Takes the one-AlwaysBot lock for a front end that runs the whole bot
/// (microphone, wake word, spoken replies), so it never runs beside the
/// desktop app or another such command. `alwaysbot chat` does not need it.
fn only_one(paths: &Paths, who: &str) -> Result<alwaysbot_core::instance::Running> {
    use alwaysbot_core::instance::{claim, Running, Taken};
    match claim(paths, who) {
        Ok(running) => Ok(running),
        Err(Taken::Io(e)) => {
            eprintln!("Could not check whether AlwaysBot already runs ({e}); starting anyway.");
            Ok(Running::none())
        }
        Err(taken) => bail!(
            "{taken}. Only one AlwaysBot runs at a time: quit that one first, \
             or type to it alongside with `alwaysbot chat`."
        ),
    }
}

/// Hands a one-word request to the desktop face that is running, the way
/// `alwaysbot-desktop --talk` does. False when no face answers.
fn tell_desktop(paths: &Paths, word: &str) -> bool {
    alwaysbot_core::control_channel::send_line(&paths.home.join("desktop.sock"), word).is_ok()
}

fn dnd(paths: &Paths, config: &Config, action: DndAction) -> Result<()> {
    match action {
        DndAction::On { minutes } => {
            let until = minutes.map(|m| Utc::now() + Duration::minutes(i64::from(m)));
            DndSwitch::on(until)
                .save(&paths.dnd())
                .context("could not save the do-not-disturb switch")?;
            match until {
                Some(until) => println!(
                    "Do not disturb is on until {}.",
                    alwaysbot_core::hours::time(&until.with_timezone(&Local))
                ),
                None => println!("Do not disturb is on until you turn it off."),
            }
        }
        DndAction::Off => {
            DndSwitch::off()
                .save(&paths.dnd())
                .context("could not save the do-not-disturb switch")?;
            println!("Do not disturb is off.");
            let now = Local::now();
            if let Some(DndReason::QuietHours(hours)) = active_reason(
                &DndSwitch::off(),
                &config.dnd.quiet_hours,
                now.with_timezone(&Utc),
                now.time(),
            ) {
                println!(
                    "Quiet hours {}-{} still apply right now.",
                    hours.start, hours.end
                );
            }
        }
        DndAction::Status => {
            let now = Local::now();
            let reason = active_reason(
                &DndSwitch::load(&paths.dnd()),
                &config.dnd.quiet_hours,
                now.with_timezone(&Utc),
                now.time(),
            );
            match reason {
                None => println!("Do not disturb is off."),
                Some(DndReason::Manual { until: None }) => {
                    println!("Do not disturb is on until you turn it off.");
                }
                Some(DndReason::Manual { until: Some(until) }) => println!(
                    "Do not disturb is on until {}.",
                    alwaysbot_core::hours::time(&until.with_timezone(&Local))
                ),
                Some(DndReason::QuietHours(hours)) => println!(
                    "Do not disturb is on: quiet hours {}-{}.",
                    hours.start, hours.end
                ),
            }
        }
    }
    Ok(())
}

async fn memory(paths: &Paths, config: &Config, action: MemoryAction) -> Result<()> {
    let memory = Memory::open(&paths.memory())?;
    match action {
        MemoryAction::Show => {
            // What is saved came from the user and the brain; no escape
            // sequence in it reaches the terminal.
            let overview = saved::overview(
                &memory,
                &config.memory,
                &paths.memory().display().to_string(),
            )?;
            print!("{}", term::clean(&overview));
            print!("{}", term::clean(&trust::the_rest(&memory, paths, config)?));
        }
        MemoryAction::Edit { id, text } => {
            let said = alwaysbot_core::known::edit(&memory, paths, config, &id, &text.join(" "))?;
            println!("Changed: {}.", term::clean(&said));
        }
        MemoryAction::Forget { id, dry_run } if id.parse::<i64>().is_err() => {
            if dry_run {
                bail!("--dry-run works for facts only; `alwaysbot memory show` lists what {id} is");
            }
            let said = alwaysbot_core::known::delete(&memory, paths, config, &id)?;
            println!("Removed: {}.", term::clean(&said));
        }
        MemoryAction::Forget { id, dry_run } => {
            let id: i64 = id.parse()?;
            let vaults = &config.memory.vaults;
            let report =
                forgetting::forget(&memory, vaults, forgetting::Target::Fact(id), !dry_run)?;
            if report.facts.is_empty() {
                bail!("there is no fact number {id}; see `alwaysbot memory show`");
            }
            if dry_run {
                println!("This would remove:");
            } else {
                println!("Removed:");
            }
            for fact in &report.facts {
                println!("  the fact “{}”", term::clean(&fact.text));
            }
            if report.messages > 0 {
                println!(
                    "  {} saved message(s) that mention it (replaced with “{}”)",
                    report.messages,
                    alwaysbot_core::memory::REDACTED
                );
                if dry_run {
                    for text in &report.message_texts {
                        println!("    “{}”", term::clean(&shorten(text, 100)));
                    }
                }
            }
            if dry_run {
                for fact in &report.sources_lost {
                    println!(
                        "  Note: the fact you keep, “{}”, came from one of these messages; \
                         its source would show the removal note",
                        term::clean(&fact.text)
                    );
                }
            }
            if report.summaries > 0 {
                println!(
                    "  the part of {} conversation summary(ies) that mentions it",
                    report.summaries
                );
            }
            for (file, lines) in &report.files {
                println!("  {lines} line(s) in {}", file.display());
            }
            if report.activity > 0 {
                println!(
                    "  the words of {} activity log entry(ies) that mention it",
                    report.activity
                );
            }
            if report.sheets > 0 {
                println!("  {} sheet(s) on the canvas that mention it", report.sheets);
            }
            if !dry_run {
                alwaysbot_core::activity::record(
                    paths,
                    alwaysbot_core::activity::Entry::new(
                        alwaysbot_core::activity::Kind::Memory,
                        "deleted a remembered fact",
                    )
                    .target(format!("fact {id}"))
                    .allowed_by(alwaysbot_core::activity::AllowedBy::YouAsked),
                );
            }
            if dry_run {
                println!("Run it again without --dry-run to forget it.");
            }
        }
        MemoryAction::Pin { id } => {
            let said = alwaysbot_core::known::pin(&memory, paths, &id, true)?;
            println!("{}.", term::clean(&said));
        }
        MemoryAction::Unpin { id } => {
            let said = alwaysbot_core::known::pin(&memory, paths, &id, false)?;
            println!("{}.", term::clean(&said));
        }
        MemoryAction::Search { words } => {
            let found = alwaysbot_core::lookup::past_exchanges(&memory, &words.join(" "), 0, 10)?;
            if found.is_empty() {
                println!("Nothing in the saved conversation matches.");
            }
            for exchange in found {
                let day = exchange
                    .at
                    .with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M");
                println!("{day}  you: {}", term::clean(&exchange.user));
                if let Some(bot) = exchange.bot {
                    println!(
                        "{:16}  {}: {}",
                        "",
                        term::clean(&config.bot.name),
                        term::clean(&bot)
                    );
                }
            }
        }
        MemoryAction::Tidy { dry_run } => {
            if let Err(why) = alwaysbot_brain::tidy::allowed(config, true) {
                bail!("not tidying: {why}");
            }
            let brain = alwaysbot_brain::build(&config.brain);
            println!("Asking the brain to look over what I remember…");
            let out = alwaysbot_brain::tidy::tidy_memory(brain.as_ref(), &memory, config, dry_run)
                .await?;
            if out.plan.too_much {
                println!("{}.", out.describe());
                return Ok(());
            }
            if out.plan.removals.is_empty() {
                println!("Nothing needed tidying.");
            } else {
                println!(
                    "{}",
                    if dry_run && out.suggested {
                        "This would suggest taking out:"
                    } else if dry_run {
                        "This would take out:"
                    } else if out.suggested {
                        "Suggested taking out (nothing has gone yet):"
                    } else {
                        "Took out:"
                    }
                );
                for removal in &out.plan.removals {
                    println!(
                        "  “{}” ({})",
                        term::clean(removal.text()),
                        term::clean(removal.reason())
                    );
                }
                if !dry_run && out.suggested {
                    println!("`alwaysbot memory tidied` numbers them; `alwaysbot memory accept <n|all>` takes one out, `alwaysbot memory restore <n>` keeps it.");
                } else if !dry_run {
                    println!("`alwaysbot memory tidied` lists them; `alwaysbot memory restore <n>` puts one back.");
                }
            }
        }
        MemoryAction::Tidied => {
            let rows = memory.tidied()?;
            if rows.is_empty() {
                println!(
                    "No tidy-up suggestions, and nothing was tidied away in the last {} days.",
                    alwaysbot_core::tidy::KEEP_DAYS
                );
            }
            for row in rows {
                let kind = if row.lesson { "lesson" } else { "fact" };
                let state = if row.proposed {
                    "suggested"
                } else {
                    "taken out"
                };
                println!(
                    "t{}  {state} {kind}: “{}” ({})",
                    row.id,
                    term::clean(&row.fact.text),
                    term::clean(&row.reason)
                );
            }
        }
        MemoryAction::Accept { id } => {
            let ids: Vec<String> = if id.trim() == "all" {
                alwaysbot_core::tidy::waiting(&memory)?
                    .iter()
                    .map(|row| format!("t{}", row.id))
                    .collect()
            } else {
                vec![format!("t{}", id.trim_start_matches('t'))]
            };
            if ids.is_empty() {
                println!("No tidy-up suggestions are waiting.");
            }
            for id in ids {
                let said = alwaysbot_core::known::accept(&memory, paths, config, &id)?;
                println!("{}.", term::clean(&said));
            }
        }
        MemoryAction::Restore { id } => {
            let id = format!("t{}", id.trim_start_matches('t'));
            let said = alwaysbot_core::known::restore(&memory, paths, config, &id)?;
            println!("{}.", term::clean(&said));
        }
        MemoryAction::Private { state } => {
            match state.as_deref() {
                Some("on") => {
                    memory.set_private(true)?;
                }
                Some("off") => {
                    memory.set_private(false)?;
                }
                _ => {}
            }
            if memory.private()? {
                println!(
                    "The conversation is private: nothing new is saved until you turn it off \
                     (`alwaysbot memory private off`, or type /private in a chat)."
                );
            } else {
                println!(
                    "The conversation is saved as usual. Type /private in a chat to stop that."
                );
            }
        }
        MemoryAction::Wipe { yes } => {
            if !yes {
                bail!("this erases every conversation, fact and summary; add --yes to confirm");
            }
            memory.wipe()?;
            if let Some(folder) = memory.folder() {
                alwaysbot_core::canvas::board::wipe_in(folder)
                    .context("the answers on the canvas could not be erased")?;
            }
            println!("Memory erased.");
        }
    }
    Ok(())
}

/// Says whether the bot can read a vault right now.
fn print_access(vault: &Vault) {
    println!("    {}", doctor::describe_access(&notes::access(vault)));
}

/// Shares the vaults with Symbiont's file tools when a project exists.
fn share_with_symbiont(paths: &Paths, config: &Config) -> Result<()> {
    if tools::share_vaults(&paths.symbiont(), &config.memory.vaults)? {
        println!(
            "Updated the folders Symbiont's file tools may read (symbiont.toml). \
             Restart `symbi up` for that to take effect."
        );
    }
    Ok(())
}

fn notes_command(paths: &Paths, mut config: Config, action: NotesAction) -> Result<()> {
    // Compare folders by their real location, so `~/Notes` and `./Notes` match.
    let resolve = |path: &PathBuf| std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
    match action {
        NotesAction::Add { path, write } => {
            let path = std::fs::canonicalize(&path)
                .with_context(|| format!("{} is not a folder I can open", path.display()))?;
            if !path.is_dir() {
                bail!("{} is not a folder", path.display());
            }
            match notes::overlap(&path, &config.memory.vaults) {
                Some(notes::Overlap::Inside(outer)) => bail!(
                    "{} is inside {}, which is already connected, so its notes are \
                     already searched. To connect only this folder, first run \
                     `alwaysbot notes remove \"{}\"`",
                    path.display(),
                    outer.display(),
                    outer.display()
                ),
                Some(notes::Overlap::Contains(inner)) => bail!(
                    "{} holds {}, which is already connected; connecting both would \
                     search the same notes twice. To connect the larger folder, first run \
                     `alwaysbot notes remove \"{}\"`",
                    path.display(),
                    inner.display(),
                    inner.display()
                ),
                None => {}
            }
            config
                .memory
                .vaults
                .retain(|vault| resolve(&vault.path) != path);
            config.memory.vaults.push(Vault {
                path: path.clone(),
                write,
            });
            config.save(&paths.config())?;
            println!("Connected {}.", path.display());
            print_access(&Vault {
                path: path.clone(),
                write,
            });
            if write {
                println!(
                    "Remembered facts and session summaries will also be written to {}.",
                    path.join(notes::BOT_FOLDER).display()
                );
            } else {
                println!(
                    "The bot only reads there. Add --write to let it keep its memory there too."
                );
            }
            share_with_symbiont(paths, &config)?;
            println!("A bot that is already running uses it from your next message on.");
        }
        NotesAction::Remove { path } => {
            let wanted = resolve(&path);
            let before = config.memory.vaults.len();
            config
                .memory
                .vaults
                .retain(|vault| resolve(&vault.path) != wanted);
            if config.memory.vaults.len() == before {
                bail!(
                    "{} is not connected; see `alwaysbot notes list`",
                    path.display()
                );
            }
            config.save(&paths.config())?;
            println!(
                "Disconnected {}. Your notes were not touched.",
                path.display()
            );
            share_with_symbiont(paths, &config)?;
        }
        NotesAction::List => {
            if config.memory.vaults.is_empty() {
                println!("No note folders connected. Add one with `alwaysbot notes add <folder>`.");
            }
            for vault in &config.memory.vaults {
                let mode = if vault.write {
                    "read and write"
                } else {
                    "read only"
                };
                println!("  {}  [{mode}]", vault.path.display());
                print_access(vault);
                if vault.path.is_dir() {
                    let status =
                        notes::index::status(&paths.notes_index(), std::slice::from_ref(vault));
                    let status = status.as_ref().and_then(|all| all.first());
                    println!("    {}", doctor::describe_index(status));
                }
            }
        }
        NotesAction::Search { query } => {
            let found = notes::search(
                &config.memory.vaults,
                &query.join(" "),
                config.memory.note_excerpts,
                config.memory.note_excerpt_chars,
            );
            if found.is_empty() {
                println!("No matching notes.");
            }
            for excerpt in found {
                let title = match &excerpt.heading {
                    Some(heading) => format!("{} › {heading}", excerpt.title),
                    None => excerpt.title.clone(),
                };
                // Notes are the user's files but may hold anything.
                let found = format!(
                    "{title}  ({})\n  {}\n  {}\n",
                    excerpt.path.display(),
                    excerpt.text,
                    notes::sources::note_link(&excerpt)
                );
                println!("{}", term::clean(&found));
            }
        }
        NotesAction::Reindex => {
            if config.memory.vaults.is_empty() {
                println!("No note folders connected. Add one with `alwaysbot notes add <folder>`.");
                return Ok(());
            }
            let done = notes::index::reindex(&paths.notes_index(), &config.memory.vaults)
                .with_context(|| {
                    format!(
                        "could not rebuild the search index at {}; delete that file and try again",
                        paths.notes_index().display()
                    )
                })?;
            for vault in &config.memory.vaults {
                match done.iter().find(|(path, _)| path == &vault.path) {
                    Some((_, synced)) => println!(
                        "  {}: {} indexed",
                        vault.path.display(),
                        if synced.notes == 1 {
                            "1 note".to_string()
                        } else {
                            format!("{} notes", synced.notes)
                        }
                    ),
                    None => println!("  {}: cannot be read, skipped", vault.path.display()),
                }
            }
        }
    }
    Ok(())
}

async fn brain(paths: &Paths, mut config: Config, action: BrainAction) -> Result<()> {
    let mut changed_model = None;
    match action {
        BrainAction::Show => {}
        BrainAction::Find => {
            let asks = std::io::stdin().is_terminal();
            let todo = setup::find_local_model(&mut config, asks).await?;
            if !todo.is_empty() {
                // Nothing can answer yet, so the brain stays as it was.
                todo.iter().for_each(|line| println!("{line}"));
                return Ok(());
            }
            config.save(&paths.config())?;
        }
        BrainAction::Set {
            kind,
            agent,
            url,
            key_env,
            fallback,
            no_fallback,
        } => {
            match kind {
                BrainChoice::Kind(kind) => {
                    if agent.is_some() || url.is_some() || key_env.is_some() {
                        bail!("--agent, --url and --key-env are for openclaw and hermes");
                    }
                    symbiont_allowed(symbiont_setup::supported(), [Some(kind), fallback])?;
                    if kind == BrainKind::Direct {
                        if config.brain.server.on {
                            println!(
                                "Your server stays saved; `alwaysbot server use` turns it \
                                 back on."
                            );
                        }
                        config.brain.server.on = false;
                        config.brain.agent.on = false;
                    }
                    set_brain(&mut config, kind, fallback, no_fallback);
                }
                BrainChoice::Agent(preset) => {
                    symbiont_allowed(symbiont_setup::supported(), [fallback])?;
                    server::set_agent(
                        &mut config,
                        server::SetAgent {
                            preset,
                            agent,
                            url,
                            key_env,
                        },
                    )?;
                    set_brain(&mut config, BrainKind::Direct, fallback, no_fallback);
                }
            }
            config.validate()?;
            config.save(&paths.config())?;
        }
        BrainAction::CloudFallback { choice } => {
            config.brain.cloud_fallback = choice;
            config.save(&paths.config())?;
            println!("Cloud fallback set to {}.", choice.as_str());
        }
        BrainAction::Model {
            name,
            brain,
            agent_default,
        } => {
            let kind = brain.unwrap_or(config.brain.kind);
            if !kind.is_cli_agent() {
                bail!(
                    "{} is not a coding agent; name one with --brain claude-code, codex, cursor or opencode{}",
                    kind.as_str(),
                    if kind == BrainKind::Direct {
                        ", or set brain.direct.model in the configuration file"
                    } else {
                        ""
                    }
                );
            }
            let name = if agent_default {
                String::new()
            } else {
                name.unwrap_or_default()
            };
            config.brain.set_model(kind, &name)?;
            config.save(&paths.config())?;
            changed_model = Some(kind);
        }
        BrainAction::KeepSession { state, folder } => {
            let agent = &mut config.brain.claude_code;
            if let Some(folder) = folder {
                agent.folder = Some(folder);
            }
            if let Some(state) = state {
                agent.keep_session = state == OnOff::On;
            }
            config.save(&paths.config())?;
            println!("{}", keep_session_line(&config.brain.claude_code));
            return Ok(());
        }
    }
    let brain = &config.brain;
    println!(
        "Main brain: {} (runs {})",
        brain.display_name(brain.kind),
        brain.reach(brain.kind).place()
    );
    match brain.fallback {
        Some(fallback) => println!(
            "Fallback brain: {} (runs {})",
            brain.display_name(fallback),
            brain.reach(fallback).place()
        ),
        None => println!("Fallback brain: none"),
    }
    let direct_in_use =
        brain.kind == BrainKind::Direct || brain.fallback == Some(BrainKind::Direct);
    match brain.direct_target() {
        alwaysbot_core::endpoints::DirectTarget::Agent(preset) if direct_in_use => {
            println!("{}", server::agent_warning(preset, brain.agent.send_memory));
            if !server::agent_key_found(&config) {
                println!(
                    "No key in {} yet: {}, then set it in your environment or the Symbiont \
                     project's .env.",
                    brain.agent.api_key_env,
                    preset.how_to_enable()
                );
            }
        }
        alwaysbot_core::endpoints::DirectTarget::MyServer if direct_in_use => {
            println!(
                "Your server: {} answers with {}",
                brain.server.base_url, brain.server.model
            );
            let standby = alwaysbot_brain::myserver::standing_in(&brain.direct).await;
            println!("{}", server::away_line(standby.as_deref()));
        }
        _ => {}
    }
    println!("{}", cloud_fallback_line(brain));
    let mut shown = Vec::new();
    for kind in [
        Some(config.brain.kind),
        config.brain.fallback,
        changed_model,
    ]
    .into_iter()
    .flatten()
    .filter(|kind| kind.is_cli_agent())
    {
        if shown.contains(&kind) {
            continue;
        }
        shown.push(kind);
        println!("{} model: {}", kind.as_str(), model_label(&config, kind));
    }
    Ok(())
}

/// Whether Claude Code keeps a conversation, and how to open it.
fn keep_session_line(agent: &alwaysbot_core::config::CliAgentConfig) -> String {
    let folder = agent
        .working_folder()
        .map(|folder| match alwaysbot_core::paths::tilde(&folder) {
            home if home == "~" => "your home folder".to_string(),
            folder => folder,
        })
        .unwrap_or_else(|| "the current folder".to_string());
    if agent.keep_session {
        format!(
            "Claude Code keeps one conversation in {folder}. To see or continue it, run \
             `claude --resume` there and pick \"AlwaysBot\". While you have it open, the bot \
             answers on a copy so nothing is lost. /clear starts a new one."
        )
    } else {
        format!(
            "Claude Code starts fresh for every message, in {folder}, and keeps nothing \
             (the default). `alwaysbot brain keep-session on` keeps one conversation."
        )
    }
}

/// The cloud-fallback choice, and whether it applies to the brains chosen.
fn cloud_fallback_line(brain: &alwaysbot_core::config::BrainConfig) -> String {
    let choice = brain.cloud_fallback;
    if brain.fallback_leaves_home() {
        format!(
            "Cloud fallback: {}. When the main brain is down, {}.",
            choice.as_str(),
            choice.describe()
        )
    } else {
        format!(
            "Cloud fallback: {} (used only when the main brain runs on this computer or \
             your own server and the fallback brain is in the cloud)",
            choice.as_str()
        )
    }
}

/// The model a coding agent brain uses, for people to read.
fn model_label(config: &Config, kind: BrainKind) -> String {
    match config.brain.model(kind) {
        "" => "the agent's own default".to_string(),
        name => name.to_string(),
    }
}

fn tools_command(paths: &Paths, config: &Config, action: ToolsAction) -> Result<()> {
    let dir = paths.symbiont();
    const RESTART: &str = "Restart `symbi up` for it to take effect.";
    match action {
        ToolsAction::List => {
            let tools = tools::list(&dir)?;
            if tools.is_empty() {
                println!("No tools yet. `alwaysbot symbiont init` installs the usual ones.");
            }
            for tool in tools {
                let asks = if tool.asks { "\n  asks you first" } else { "" };
                // A manifest may hold text from another program.
                println!(
                    "{}\n  {}\n  reaches: {}{asks}",
                    term::clean(&tool.name),
                    term::clean(&tool.description),
                    term::clean(&tool.reach)
                );
            }
            println!(
                "\nTools only work with the Symbiont brain, and only while the permissions \
                 allow them (`alwaysbot symbiont permissions`)."
            );
        }
        ToolsAction::AddApi {
            name,
            url,
            description,
            key_env,
            header,
            prefix,
            text,
            local,
            method,
            body,
        } => {
            let symbiont = &config.brain.symbiont;
            let api = tools::NewApi {
                name,
                url,
                description,
                key_env,
                header,
                prefix,
                text_args: text,
                local,
                method,
                body,
                reserved: vec![symbiont.url.clone(), symbiont.api_url.clone()],
            };
            let plan = tools::add_api(&dir, &api)?;
            println!(
                "Added the tool {}. It may send {} requests to {}{} and nowhere else.",
                api.name, plan.method, plan.origin, plan.path_prefix
            );
            if plan.method != "GET" {
                println!(
                    "It changes something, so the bot asks you before every call, whatever \
                     the permissions."
                );
            }
            if !plan.args.is_empty() {
                println!("The bot fills in: {}.", plan.args.join(", "));
            }
            if let Some(variable) = &api.key_env {
                println!(
                    "Its key is read from ${variable} where `symbi up` runs. The bot and the \
                     model never see it."
                );
            }
            println!("{RESTART}");
        }
        ToolsAction::Remove { name } => {
            if tools::remove(&dir, &name)? {
                alwaysbot_core::approval::forget_tool(paths, &name)?;
                println!("Removed the tool {name}. {RESTART}");
            } else {
                bail!("there is no tool called {name}; `alwaysbot tools list` shows them");
            }
        }
    }
    Ok(())
}

async fn approvals(paths: &Paths, config: &Config, action: Option<ApprovalsAction>) -> Result<()> {
    use alwaysbot_brain::Gatekeeper as _;
    use alwaysbot_core::activity::{self, AllowedBy};
    use alwaysbot_core::config::BrainKind;
    let symbiont = config.brain.kind == BrainKind::Symbiont
        || config.brain.fallback == Some(BrainKind::Symbiont);
    if !symbiont {
        println!(
            "{}",
            approvals_elsewhere(
                &config.bot.name,
                config.brain.kind.as_str(),
                Readiness::here()
            )
        );
        return Ok(());
    }
    let gate = alwaysbot_brain::SymbiontGate::new(&config.brain.symbiont);
    match action.unwrap_or(ApprovalsAction::List) {
        ApprovalsAction::List => {
            let held = gate.held().await.map_err(anyhow::Error::msg)?;
            if held.is_empty() {
                println!("Nothing waits for an answer.");
            }
            for call in held {
                println!(
                    "{}\n  {}",
                    call.id,
                    alwaysbot_core::approval::question(&config.bot.name, &call)
                );
            }
        }
        ApprovalsAction::Allow { id } => {
            let tool = held_tool(&gate, &id).await;
            gate.decide(&id, true).await.map_err(anyhow::Error::msg)?;
            activity::permission(paths, &tool, true, AllowedBy::YouOnce);
            println!("Allowed.");
        }
        ApprovalsAction::Deny { id } => {
            let tool = held_tool(&gate, &id).await;
            gate.decide(&id, false).await.map_err(anyhow::Error::msg)?;
            activity::permission(paths, &tool, false, AllowedBy::YouSaidNo);
            println!("Turned down.");
        }
    }
    Ok(())
}

/// What `approvals` says when another brain answers.
fn approvals_elsewhere(bot: &str, brain: &str, readiness: Readiness) -> String {
    let said = format!(
        "Approvals belong to the Symbiont brain. {bot} answers with the {brain} brain, so \
         nothing waits for an answer."
    );
    match readiness.switch() {
        Some(switch) => format!("{said} To switch to it, {switch}."),
        None => format!("{said} {}.", symbiont_setup::UNAVAILABLE),
    }
}

/// The tool a held call is for, for the activity log; "a tool" when it
/// cannot be found.
async fn held_tool(gate: &alwaysbot_brain::SymbiontGate, id: &str) -> String {
    use alwaysbot_brain::Gatekeeper as _;
    gate.held()
        .await
        .ok()
        .and_then(|held| held.into_iter().find(|call| call.id == id))
        .map_or_else(|| "a tool".to_string(), |call| call.tool)
}

async fn symbiont(paths: &Paths, config: &Config, action: SymbiontAction) -> Result<()> {
    let dir: PathBuf = paths.symbiont();
    match action {
        SymbiontAction::Init { permissions } => {
            if !dir.join("symbiont.toml").exists() {
                scaffold::run_symbi_init(&dir)?;
                // Symbiont's own next steps end above; set the two apart.
                println!("\n\u{2500}\u{2500} AlwaysBot \u{2500}\u{2500}");
            }
            let written = scaffold::write_bot_files(&dir, permissions)?;
            for file in &written {
                println!("  wrote {}", file.display());
            }
            let outbound = tools::ensure_outbound(&dir)?;
            if outbound {
                println!("  added what the web tools may reach to symbiont.toml ([outbound])");
            }
            let shared = tools::share_vaults(&dir, &config.memory.vaults)?;
            if shared {
                println!(
                    "  let the file tools read your note folders (symbiont.toml, [sandbox.roots])"
                );
            }
            let mut prepared = runtime::prepare(&dir, config)?;
            let version = runtime::symbi_version();
            match runtime::supported_symbi(version) {
                Ok(()) => {
                    if let Some(line) = runtime::ensure_api_key(&dir, version)? {
                        prepared.lines.push(line);
                    }
                }
                Err(too_old) => prepared.lines.push(format!("{too_old}.")),
            }
            for line in &prepared.lines {
                println!("  {line}");
            }
            if written.is_empty() && !outbound && !shared && prepared.lines.is_empty() {
                println!(
                    "The Symbiont project in {} is already set up.",
                    dir.display()
                );
            } else {
                println!("Symbiont project ready in {}", dir.display());
            }
            match &prepared.model {
                Some(model) if !model.model.is_empty() => println!(
                    "Symbiont will answer with {} at {} (set in its .env).",
                    model.model, model.base_url
                ),
                Some(model) => println!(
                    "Symbiont will answer through {} with its default model; set the \
                     model in its .env.",
                    model.base_url
                ),
                None => println!(
                    "Symbiont has no model yet, so it cannot answer. Point it at one in {} \
                     (see https://docs.alwaysbot.org/brains/#symbiont).",
                    alwaysbot_core::symbiont_env::env_file(&dir).display()
                ),
            }
            let waiting = mcp::brief_only(paths, &dir);
            if !waiting.is_empty() {
                println!(
                    "Turned on for the morning brief while there was no Symbiont project, so \
                     not yet for the bot's chat:"
                );
                for (server, tool) in waiting {
                    println!("  `alwaysbot mcp enable {server} {tool}` adds {tool} from {server}");
                }
            }
            println!("{}", runtime::start_hint(&dir, &config.brain.symbiont));
            println!(
                "Skip Symbiont's own \"Configure provider credentials\" step: the tokens and \
                 model are in the project's .env, which both programs read."
            );
        }
        SymbiontAction::Up => {
            // Without a project `runtime::up` says what to do; no bridge then.
            if dir.join("symbiont.toml").exists() {
                for note in mcp::tighten(paths, &dir)? {
                    println!("  {note}");
                }
                for note in home::sync(paths, &dir)? {
                    println!("  {note}");
                }
                // Installed tools may be from before a rule about asking.
                alwaysbot_core::permissions::sync_manifests(
                    &dir,
                    alwaysbot_core::permissions::current(&dir)
                        == Some(alwaysbot_core::permissions::Preset::Ask),
                )?;
                if skills::sync(paths, &dir)? {
                    println!("  skills on; `alwaysbot skills list` shows them");
                }
                bridge::start_beside_runtime(paths)?;
            }
            runtime::up(&dir, config).await?
        }
        SymbiontAction::Permissions { preset: None } => match scaffold::current_preset(&dir) {
            Some(preset) => println!("Permissions: {} ({}).", preset.name(), preset.describe()),
            None if dir.join("symbiont.toml").exists() => println!(
                "Permissions: your own policy (policies/alwaysbot.cedar was edited). \
                 Choose open, ask or locked to replace it."
            ),
            None => bail!(
                "{}",
                Readiness::here().no_project("permissions belong to the Symbiont project")
            ),
        },
        SymbiontAction::Permissions {
            preset: Some(preset),
        } => {
            if !dir.join("symbiont.toml").exists() {
                bail!(
                    "{}",
                    Readiness::here().no_project("permissions belong to the Symbiont project")
                );
            }
            scaffold::set_preset(&dir, preset)?;
            println!(
                "Permissions set to {}: {}. Restart `symbi up` for it to take effect.",
                preset.name(),
                preset.describe()
            );
            if preset.asks() {
                println!(
                    "The bot asks in the desktop face (buttons, typing or voice); \
                     `alwaysbot approvals` answers from a terminal."
                );
            }
        }
        SymbiontAction::Path => println!("{}", dir.display()),
    }
    Ok(())
}

async fn run(cli: Cli) -> Result<ExitCode> {
    // A command that ends at once cannot ring a reminder: the brain must not
    // say it set one. Programs that stay open turn this on (`remind::Desk`).
    alwaysbot_core::reminders::set_can_set(false);
    // Before anything touches the user's files: the jail has no business
    // with them.
    #[cfg(target_os = "linux")]
    if let Command::Search {
        action:
            SearchAction::BrowserJail {
                program,
                profile,
                proxy_port,
            },
    } = &cli.command
    {
        browser::jail::run(program, profile, *proxy_port)?;
    }
    #[cfg(target_os = "linux")]
    if let Command::Skills {
        action:
            skills::SkillsAction::Jail {
                bounds,
                program,
                args,
            },
    } = &cli.command
    {
        skills::jail::run(bounds, program, args)?;
    }
    let paths = Paths::discover()?;
    // Runs at every step of a coding agent, so before anything is loaded.
    if let Command::Agents {
        action: agents::Action::Heard { tool },
    } = &cli.command
    {
        agents::heard(&paths, *tool);
        return Ok(ExitCode::SUCCESS);
    }
    let (config, unknown) = Config::load_reporting(&paths.config())?;
    if !matches!(cli.command, Command::Doctor { .. }) {
        for key in &unknown {
            eprintln!("warning: {}", doctor::unknown_setting(key));
        }
    }

    match cli.command {
        Command::Init {
            name,
            persona,
            personality,
            brain,
        } => init(&paths, config, name, persona, personality, brain).await?,
        Command::Chat { message } => {
            let memory = Memory::open(&paths.memory())?;
            memory.set_learning(alwaysbot_core::memory::Learned::Typed);
            let config = with_moves(&paths, config);
            if message.is_empty() {
                chat::interactive(&paths, &memory, config).await?;
            } else {
                let brain = alwaysbot_brain::build(&config.brain);
                chat::once(&paths, brain.as_ref(), &memory, &config, &message.join(" ")).await?;
            }
        }
        Command::Face { voice, no_voice } => {
            let _running = only_one(&paths, "alwaysbot face")?;
            let memory = Memory::open(&paths.memory())?;
            let config = with_moves(&paths, config);
            let mode = match (voice, no_voice) {
                (true, _) if config.voice.text_only => bail!(
                    "text-only chat is on; turn it off with `alwaysbot text-only off` to use voice"
                ),
                (true, _) => face::VoiceMode::On,
                (_, true) => face::VoiceMode::Off,
                _ if config.voice.text_only => face::VoiceMode::Off,
                _ => face::VoiceMode::Auto,
            };
            face::run(&paths, config, &memory, mode).await?;
        }
        Command::Listen => {
            if config.voice.text_only {
                bail!(
                    "text-only chat is on, so the bot does not listen or speak; \
                     `alwaysbot text-only off` turns voice back on"
                );
            }
            let _running = only_one(&paths, "alwaysbot listen")?;
            let memory = Memory::open(&paths.memory())?;
            memory.set_learning(alwaysbot_core::memory::Learned::Spoken);
            let brain = alwaysbot_brain::build(&config.brain);
            voice::listen(&paths, &config, brain.as_ref(), &memory).await?;
        }
        Command::Wake { action } => match action {
            WakeAction::Train { recordings } => {
                voice::train_wake_word(&paths, &config, recordings)?
            }
            WakeAction::Record { dir, minutes } => wakebench::record(
                &config,
                &dir.unwrap_or_else(|| paths.home.join("wake-bench")),
                minutes,
            )?,
            WakeAction::Bench {
                dir,
                report,
                verbose,
            } => wakebench::run(
                &paths,
                &config,
                &dir.unwrap_or_else(|| paths.home.join("wake-bench")),
                report.as_deref(),
                verbose,
            )?,
        },
        Command::EchoTest => echotest::run(&paths, &config)?,
        Command::MicTest { wait } => voice::mic_test(&paths, &config, wait)?,
        Command::HearingBench { action } => match action {
            HearingBenchAction::Record { dir, count } => hearbench::record(
                &paths,
                &config,
                &dir.unwrap_or_else(|| paths.home.join("hearing-bench")),
                count,
            )?,
            HearingBenchAction::Run {
                dir,
                models,
                untuned,
                threads,
                prompt,
                silence,
                whole,
                verbose,
                set,
                loudness_only,
                quick,
                no_ahead,
                quick_pause,
            } => hearbench::run(
                &paths,
                &config,
                hearbench::RunOptions {
                    dir: dir.unwrap_or_else(|| paths.home.join("hearing-bench")),
                    models,
                    untuned,
                    threads,
                    prompt,
                    silence_seconds: silence,
                    whole,
                    verbose,
                    set,
                    loudness_only,
                    quick: quick.map(|q| q == OnOff::On),
                    no_ahead,
                    quick_pause,
                },
            )?,
        },
        Command::Calls { watch } => calls(&config, watch),
        Command::Media { watch } => media(&config, watch),
        Command::Devices { all } => print!("{}", devices_report(&config, all)),
        Command::TextOnly { state } => text_only(&paths, &config, state.as_deref())?,
        Command::Autostart { state } => autostart(state.as_deref())?,
        Command::Launcher { state } => launcher(state.as_deref())?,
        Command::Dnd { action } => dnd(&paths, &config, action)?,
        Command::Memory { action } => memory(&paths, &config, action).await?,
        Command::Notes { action } => notes_command(&paths, config, action)?,
        Command::Brain { action } => brain(&paths, config, action).await?,
        Command::Server { action } => match action {
            ServerAction::Use {
                address,
                model,
                key_env,
                reach,
            } => {
                server::use_server(
                    &paths,
                    config,
                    server::UseServer {
                        address,
                        model,
                        key_env,
                        reach,
                    },
                )
                .await?
            }
            ServerAction::Test { address } => {
                server::test_server(&config, address.as_deref()).await?
            }
            ServerAction::Off => server::server_off(&paths, config)?,
        },
        Command::Symbiont { action } => symbiont(&paths, &config, action).await?,
        Command::Tools { action } => tools_command(&paths, &config, action)?,
        Command::Approvals { action } => approvals(&paths, &config, action).await?,
        Command::Activity {
            today,
            all,
            clear,
            yes,
        } => trust::activity(&paths, today, all, clear, yes)?,
        Command::Agents { action } => agents::run(&paths, action)?,
        Command::Canvas { action } => match action {
            CanvasAction::Put {
                file,
                title,
                name,
                board,
            } => canvas::put(
                &paths.home,
                &file,
                title.as_deref(),
                name.as_deref(),
                board.as_deref(),
            )?,
            CanvasAction::Live { what, board } => canvas::live(&paths, what, board.as_deref())?,
            CanvasAction::Items { action, board } => {
                canvas::items(&paths, action, board.as_deref())?
            }
            CanvasAction::Check { file } => canvas::check(&file)?,
            CanvasAction::List => canvas::list(&paths.home)?,
            CanvasAction::Open => {
                if !tell_desktop(&paths, "canvas") {
                    bail!("the desktop app is not running");
                }
            }
        },
        Command::Backup {
            file,
            activity,
            include_secrets,
        } => trust::backup(&paths, file, activity, include_secrets)?,
        Command::Restore { file, yes } => trust::restore(&paths, &file, yes)?,
        Command::Brief { find: true, .. } => brief::find(),
        Command::Brief { next, .. } => brief::run(&paths, &config, next).await?,
        Command::Search { action } => match action {
            SearchAction::Use {
                provider,
                url,
                key_env,
            } => search::use_provider(&paths, config, provider, url, key_env)?,
            SearchAction::Reader { state } => search::reader(&paths, config, state == OnOff::On)?,
            SearchAction::Browser { state, program } => {
                search::browser(&paths, config, state == OnOff::On, program)?
            }
            SearchAction::Browse { url } => search::browse(&config, &url).await?,
            #[cfg(target_os = "linux")]
            SearchAction::BrowserJail { .. } => unreachable!("answered above"),
            SearchAction::Status => search::status(&paths, &config).await,
            SearchAction::Serve { with_parent } => {
                lookup::serve(&paths, &config, with_parent).await?
            }
        },
        Command::Watch { action } => watch::run(&paths, action).await?,
        Command::Home { action } => home::run(&paths, action).await?,
        Command::Mcp { action } => {
            let symbiont = &config.brain.symbiont;
            let reserved = [
                symbiont.url.clone(),
                symbiont.api_url.clone(),
                config.search.helper_origin(),
            ];
            mcp::command(&paths, &paths.symbiont(), &reserved, action)?
        }
        Command::Drive { action } => drive::command(&paths, config, action)?,
        Command::Skills { action } => {
            let code = skills::command(&paths, config, action).await?;
            return Ok(ExitCode::from(u8::try_from(code).unwrap_or(1)));
        }
        Command::Bridge { parent } => bridge::serve(&paths, &paths.symbiont(), parent)?,
        Command::Character { action } => match action {
            CharacterAction::List => character::list(&paths, &config),
            CharacterAction::Check { folder } => {
                if !character::check(&folder) {
                    return Ok(ExitCode::FAILURE);
                }
            }
            CharacterAction::Preview { folder, out } => {
                if !character::preview(&folder, &out)? {
                    return Ok(ExitCode::FAILURE);
                }
            }
            CharacterAction::Use { name } => {
                let mut config = config;
                character::choose(&paths, &mut config, &name)?;
            }
            CharacterAction::Folder => character::folder(&paths)?,
            CharacterAction::Browse { sort } => character::browse(&paths, &sort).await?,
            CharacterAction::Add { id, yes, choose } => {
                let mut config = config;
                if !character::add(&paths, &mut config, &id, yes, choose).await? {
                    return Ok(ExitCode::FAILURE);
                }
            }
            CharacterAction::Remove { id } => {
                let mut config = config;
                character::remove(&paths, &mut config, &id)?;
            }
            CharacterAction::Index { packs, out } => {
                if !character::index(&packs, &out)? {
                    return Ok(ExitCode::FAILURE);
                }
            }
        },
        Command::Doctor {
            fix: true,
            yes,
            dry_run,
        } => doctor_fix::run(&paths, &config, &unknown, doctor_fix::Mode { yes, dry_run }).await?,
        Command::Doctor { .. } => {
            let report = doctor::run(&paths, &config, &unknown).await;
            println!("{}", report.summary());
            if report.problems > 0 {
                return Ok(ExitCode::FAILURE);
            }
        }
        Command::Update { action } => match action {
            UpdateAction::Check => update::check(&paths, &config).await?,
            UpdateAction::Download => update::download(&paths, &config).await?,
        },
    }
    Ok(ExitCode::SUCCESS)
}

/// What `alwaysbot devices` prints.
fn devices_report(config: &Config, all: bool) -> String {
    use alwaysbot_audio::devices::{self, AudioDevice};
    use std::fmt::Write as _;

    fn section(out: &mut String, title: &str, key: &str, list: &[AudioDevice], chosen: &str) {
        let _ = writeln!(out, "{title}:");
        if list.is_empty() {
            let _ = writeln!(out, "  none found");
        }
        let width = list.iter().map(|d| d.label.len()).max().unwrap_or(0);
        for device in list {
            let current = device.name == chosen || device.label.eq_ignore_ascii_case(chosen);
            let mark = if current { "*" } else { " " };
            if device.name.is_empty() {
                let _ = writeln!(out, "{mark} {}", device.label);
            } else {
                let _ = writeln!(
                    out,
                    "{mark} {:width$}   {key} = \"{}\"",
                    device.label, device.label
                );
            }
        }
    }

    let found = devices::list();
    let chosen = |setting: &Option<String>| setting.clone().unwrap_or_default();
    let mut out = String::new();
    section(
        &mut out,
        "Microphones",
        "input_device",
        &found.inputs,
        &chosen(&config.voice.input_device),
    );
    section(
        &mut out,
        "Speakers",
        "output_device",
        &found.outputs,
        &chosen(&config.voice.output_device),
    );
    if let Some(server) = found.sound_server {
        let _ = writeln!(
            out,
            "\n{server} shares the sound devices between programs on this computer, so it \
             decides\nwhich microphone and speakers are used. Choose them in your desktop's \
             sound settings\n(for example with pavucontrol, or `wpctl status` and \
             `wpctl set-default <id>`)."
        );
        if config.voice.input_device.is_some() || config.voice.output_device.is_some() {
            let _ = writeln!(
                out,
                "The configuration names a device directly. That only works while no other \
                 program\nuses it; remove input_device and output_device under [voice] to \
                 use the default."
            );
        }
        if all {
            every_device_name(&mut out);
        }
        return out;
    }
    let _ = writeln!(
        out,
        "\n* is in use. The system default follows your desktop's sound settings and is\n\
         usually the right choice. To pick another, put the line shown next to it under\n\
         [voice] in the configuration file, or choose it in the desktop face's settings."
    );
    if all {
        every_device_name(&mut out);
    }
    out
}

/// What `devices --all` adds: on Linux every name ALSA offers, including
/// the cards' own (hw:, plughw:, dmix:), which the lists above leave out.
#[cfg(target_os = "linux")]
fn every_device_name(out: &mut String) {
    use std::fmt::Write as _;
    let _ = writeln!(out, "\nEvery microphone name ALSA offers:");
    for name in alwaysbot_audio::devices::input_names() {
        let _ = writeln!(out, "  {name}");
    }
    let _ = writeln!(out, "Every speaker name ALSA offers:");
    for name in alwaysbot_audio::devices::output_names() {
        let _ = writeln!(out, "  {name}");
    }
}

/// On a Mac the lists above already hold every device Core Audio offers,
/// by the names people know; asking Core Audio a second time right away
/// could come back empty.
#[cfg(target_os = "macos")]
fn every_device_name(out: &mut String) {
    use std::fmt::Write as _;
    let _ = writeln!(
        out,
        "\nOn a Mac the lists above already show every microphone and speaker."
    );
}

/// What `devices --all` adds elsewhere: every device name the system's
/// sound layer offers.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn every_device_name(out: &mut String) {
    use std::fmt::Write as _;
    for (heading, names) in [
        (
            "Every microphone the system offers:",
            alwaysbot_audio::devices::input_names(),
        ),
        (
            "Every speaker the system offers:",
            alwaysbot_audio::devices::output_names(),
        ),
    ] {
        let _ = writeln!(out, "\n{heading}");
        if names.is_empty() {
            let _ = writeln!(out, "  (none found)");
        }
        for name in names {
            let _ = writeln!(out, "  {name}");
        }
    }
}

/// `text` on one line, cut to `most` characters with an ellipsis.
fn shorten(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most {
        return line;
    }
    let cut: String = line.chars().take(most.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

#[tokio::main]
async fn main() -> ExitCode {
    pipe::exit_quietly_on_broken_pipe();
    // Piper from pipx and symbi from cargo are found before the next login.
    #[cfg(target_os = "linux")]
    alwaysbot_core::user_path::adopt();
    match run(Cli::parse()).await {
        Ok(code) => code,
        Err(e) if pipe::is_broken_pipe(&e) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {}", error_text(&e));
            ExitCode::FAILURE
        }
    }
}

/// An error and its causes on one line, as `{:#}` gives them, but without
/// a cause the message before it already ends with: many errors say their
/// cause in their own words ("could not open x: No such file or
/// directory"), and chained it would be said twice.
fn error_text(error: &anyhow::Error) -> String {
    let mut text = String::new();
    for cause in error.chain() {
        let part = cause.to_string();
        if !part.is_empty() && text.ends_with(&part) {
            continue;
        }
        if !text.is_empty() {
            text.push_str(": ");
        }
        text.push_str(&part);
    }
    term::clean(&text).into_owned()
}

/// Says what call detection sees now, or keeps watching.
fn calls(config: &Config, watch: bool) {
    use alwaysbot_audio::calls::{self, CallChange, CallWatch, Ignore, Probe, Signal};
    use std::time::{Duration, Instant};

    let ignore = Ignore::new(&config.voice.call_ignore);
    let show = |probe: &Probe| match probe {
        Probe::Unavailable(why) => format!("cannot tell: {why}"),
        Probe::Seen(callers) if callers.is_empty() => {
            "no other program is using the microphone or camera".to_string()
        }
        Probe::Seen(callers) => callers
            .iter()
            .map(|c| {
                let what = match c.signal {
                    Signal::Microphone => "microphone",
                    Signal::Camera => "camera or screen",
                };
                format!("{} is using the {what}", c.program)
            })
            .collect::<Vec<_>>()
            .join("; "),
    };
    if !config.voice.mute_during_calls {
        println!("(voice.mute_during_calls is off, so the desktop app does not mute for calls)");
    }
    let probe = calls::probe(&ignore);
    println!("{}", show(&probe));
    if !watch {
        return;
    }
    let end_after = Duration::from_secs_f32(config.voice.call_end_seconds.max(0.0));
    let mut tracker = CallWatch::new(Duration::from_secs(4), end_after);
    let mut last = show(&probe);
    if let Some(CallChange::Started(who)) = tracker.observe_ongoing(Instant::now(), &probe) {
        println!("on a call ({who}): the bot would mute now");
    }
    println!("Watching; Ctrl+C to stop.");
    loop {
        std::thread::sleep(Duration::from_secs(3));
        let probe = calls::probe(&ignore);
        let now = show(&probe);
        if now != last {
            println!("{now}");
            last = now;
        }
        match tracker.observe(Instant::now(), &probe) {
            Some(CallChange::Started(who)) => println!("on a call ({who}): the bot would mute now"),
            Some(CallChange::Ended) => println!("call over: the bot would listen again"),
            None => {}
        }
    }
}

/// Says what plays now, as music or video, or keeps watching.
fn media(config: &Config, watch: bool) {
    use alwaysbot_audio::media::{self, Ignore, Media, MediaWatch, Probe};
    use std::time::{Duration, Instant};

    let ignore = Ignore::new(&config.voice.media_ignore);
    let show = |probe: &Probe| match probe {
        Probe::Unavailable(why) => format!("cannot tell: {why}"),
        Probe::Seen(found) if found.is_empty() => "nothing is playing".to_string(),
        Probe::Seen(found) => format!("playing: {}", media::describe(found)),
    };
    let act = |now: Media| {
        let mut parts = Vec::new();
        if now.music {
            parts.push("music: the pet dances now and then");
        }
        if now.video {
            parts.push("video: the bot keeps quiet, the pet settles down to watch");
        }
        if now.any() {
            parts.push("the wake word needs a surer match");
        }
        if parts.is_empty() {
            "nothing playing: back to usual".to_string()
        } else {
            parts.join("; ")
        }
    };
    let probe = media::probe(&ignore);
    println!("{}", show(&probe));
    if !watch {
        return;
    }
    let mut tracker = MediaWatch::new();
    let mut last = show(&probe);
    if let Some(now) = tracker.observe(Instant::now(), &probe) {
        println!("{}", act(now));
    }
    println!("Watching; Ctrl+C to stop. (Which behaviors are on is in the settings.)");
    loop {
        std::thread::sleep(Duration::from_secs(3));
        let probe = media::probe(&ignore);
        let now = show(&probe);
        if now != last {
            println!("{now}");
            last = now;
        }
        if let Some(now) = tracker.observe(Instant::now(), &probe) {
            println!("{}", act(now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbiont_is_refused_where_it_cannot_run() {
        let symbiont = Some(BrainKind::Symbiont);
        assert!(symbiont_allowed(true, [symbiont, None]).is_ok());
        let error = symbiont_allowed(false, [symbiont]).unwrap_err().to_string();
        assert!(error.contains("not available on this system"), "{error}");
        assert!(symbiont_allowed(false, [Some(BrainKind::Direct), symbiont]).is_err());
        assert!(symbiont_allowed(false, [Some(BrainKind::Direct), None]).is_ok());
    }

    #[test]
    fn approvals_point_the_way_to_symbiont_only_where_it_runs() {
        let mac = approvals_elsewhere("Pixel", "direct", Readiness::Unavailable);
        assert!(!mac.contains("brain set symbiont"), "{mac}");
        assert!(mac.contains("not available on this system"), "{mac}");
        let linux = approvals_elsewhere("Pixel", "direct", Readiness::NotInstalled);
        assert!(linux.contains("cargo install symbi"), "{linux}");
        assert!(linux.contains("brain set symbiont"), "{linux}");
        let ready = approvals_elsewhere("Pixel", "direct", Readiness::Installed);
        assert!(!ready.contains("cargo install"), "{ready}");
    }

    #[test]
    fn a_cause_already_in_the_message_is_said_once() {
        let missing = || std::io::Error::from(std::io::ErrorKind::NotFound);
        let error =
            anyhow::Error::new(missing()).context(format!("could not open x: {}", missing()));
        assert_eq!(
            error_text(&error),
            format!("could not open x: {}", missing())
        );
        let error = anyhow::Error::new(missing()).context("could not open x");
        assert_eq!(
            error_text(&error),
            format!("could not open x: {}", missing())
        );
    }

    #[test]
    fn cli_definition_is_consistent() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    #[test]
    fn init_looks_for_a_model_with_or_without_brain_direct() {
        assert!(looks_for_model(true, None));
        assert!(looks_for_model(true, Some(BrainKind::Direct)));
        assert!(!looks_for_model(true, Some(BrainKind::ClaudeCode)));
        assert!(looks_for_model(true, Some(BrainKind::Symbiont)));
        assert!(!looks_for_model(false, None));
        assert!(!looks_for_model(false, Some(BrainKind::Direct)));
    }

    #[test]
    fn a_brain_is_never_its_own_fallback() {
        let mut config = Config::default();
        set_brain(
            &mut config,
            BrainKind::Symbiont,
            Some(BrainKind::Direct),
            false,
        );
        set_brain(&mut config, BrainKind::Direct, None, false);
        assert_eq!(config.brain.kind, BrainKind::Direct);
        assert_eq!(config.brain.fallback, None);

        set_brain(
            &mut config,
            BrainKind::Codex,
            Some(BrainKind::Direct),
            false,
        );
        assert_eq!(config.brain.fallback, Some(BrainKind::Direct));
        set_brain(&mut config, BrainKind::Symbiont, None, true);
        assert_eq!(config.brain.fallback, None);
        assert!(config.validate().is_ok());
    }
}
