//! Everything the window shows, worked out away from the window: commands
//! come in, face and chat updates go out. It knows nothing about the
//! toolkit, so tests drive it with channels.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use std::collections::HashSet;

use alwaysbot_audio::calls::{self, CallChange, CallWatch, Ignore};
use alwaysbot_audio::media::{self, Media, MediaWatch};
use alwaysbot_audio::player;
use alwaysbot_audio::{VoiceInput, VoiceLink};
use alwaysbot_brain::approvals::Verdict;
use alwaysbot_brain::converse::{summarise_session, take_turn_full, Extras, TurnError};
use alwaysbot_brain::early::{Early, Heard, WithHeadStart};
use alwaysbot_brain::{Brain, BrainError, Gatekeeper, Origin};
use alwaysbot_core::activity::{self, AllowedBy, Entry};
use alwaysbot_core::approval::{self, Held, Said, Standing};
use alwaysbot_core::commands;
use alwaysbot_core::dnd;
use alwaysbot_core::handed::{self, Action, Choice, Handed};
use alwaysbot_core::jobs::{self, Job};
use alwaysbot_core::paths::Paths;
use alwaysbot_core::permissions::{self, Preset};
use alwaysbot_core::presence::{Activity, Presence, TICKS_PER_SECOND};
use alwaysbot_core::reply::ReplyEvent;
use alwaysbot_core::state::State;
use alwaysbot_core::{Config, Memory};
use serde::Serialize;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};
use uuid::Uuid;

use crate::mictest;
use crate::peek::{self, on_notice, peek_answer, peek_start, Peeks, Understood, Wanted};
use alwaysbot_core::notices::{Board, Notice};
use alwaysbot_core::reminders::{self, Reminder, Reminders};
use alwaysbot_core::reminding;
use alwaysbot_core::unfinished;

/// How long the bot listens on for the rest of a thought that sounded
/// unfinished, and how often in a row.
const LISTEN_ON_SECONDS: f32 = 3.0;
const MAX_LISTEN_ON: u8 = 2;

const TICK: Duration = Duration::from_millis(1000 / TICKS_PER_SECOND);
/// How often do-not-disturb is read again, so a change made elsewhere shows.
const DND_REFRESH_TICKS: u64 = 3 * TICKS_PER_SECOND;
/// How often, while a reply is on its way, the engine looks for tool calls
/// that wait for the user's answer. Every look is a request symbi 3.0.0
/// logs, so not more often than this.
const HELD_POLL_TICKS: u64 = 2 * TICKS_PER_SECOND;

/// How often the call watcher looks, and how long something has to look
/// like a call before the bot mutes (a browser checking the microphone for
/// a moment is not a call).
const CALL_LOOK_EVERY: Duration = Duration::from_secs(3);
const CALL_START_AFTER: Duration = Duration::from_secs(4);

/// How often the media watcher looks for music and video playing.
const MEDIA_LOOK_EVERY: Duration = Duration::from_secs(2);

/// How long without a click or a key before a finished reply is carried
/// as an envelope instead of only landing in the chat.
const AWAY_TICKS: u64 = 60 * TICKS_PER_SECOND;
/// How long the user must be away before memory is tidied.
const TIDY_AWAY_TICKS: u64 = 15 * 60 * TICKS_PER_SECOND;

/// A memory tidy-up on its way.
type Tidying<'a> =
    Pin<Box<dyn Future<Output = Result<alwaysbot_brain::tidy::Outcome, TurnError>> + 'a>>;

/// Something the user did in the window or the tray.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Send(String),
    /// `/private` picked in the tray: answered as if typed, but not shown
    /// in the chat as the user's words.
    Private,
    /// Stop waiting for the reply, or stop talking and listening.
    Cancel,
    /// Listen now, without the wake word. Interrupts the bot if it talks.
    Talk,
    /// Turn the microphone and the bot's voice off, or on again.
    ToggleMute,
    ToggleDnd,
    /// Do-not-disturb on or off, as a touch command in pet mode put the
    /// pet away or it was pulled out again.
    Dnd(bool),
    /// The pet was poked: open the newest envelope.
    Poke,
    /// Text-only chat on (`Some(true)`), off (`Some(false)`) or switched
    /// (`None`): no microphone and no spoken replies. Kept in the settings.
    TextOnly(Option<bool>),
    /// The user clicked or pressed a key.
    Touch,
    /// Whether there is text in the message box.
    Composing(bool),
    /// The user's answer to a tool call that waits for approval. With
    /// `always`, the answer stands for the tool from now on.
    Answer {
        id: String,
        allow: bool,
        always: bool,
    },
    /// A coding agent calls (`agent_calls.rs`).
    AgentCall(crate::agent_calls::Incoming),
    /// The user's answer to a coding agent's question: a choice or their
    /// own words, or `None` to put it away.
    AnswerAgent {
        id: String,
        text: Option<String>,
    },
    /// Something was dropped on the bot: it catches it and asks what to do.
    Catch(Handed),
    /// A question about something handed over with it, such as a sheet on
    /// the canvas.
    AskAbout(Handed, String),
    /// What to do with the thing held, by the choice's id.
    Choose(String),
    /// Put the thing held down without doing anything with it.
    LetGo,
    /// Open the envelope with this id.
    Open(String),
    /// Ask about a part of the screen the user picks (tray, pet menu,
    /// `--ask-screen`). It asks first.
    AskScreen,
    /// A desktop notification arrived. The engine's own watcher reports
    /// through its own channel; tests send this.
    #[cfg_attr(not(test), allow(dead_code))]
    Notified(Notice),
    /// Send the face again; the window just opened.
    Refresh,
    /// Start the microphone test (`true`) or stop it (`false`).
    MicTest(bool),
    /// Record the user saying the wake phrase once, for teaching the wake
    /// word from the settings window; `first` starts a new set. Stopped
    /// like the microphone test, with `MicTest(false)`.
    WakeRecord {
        first: bool,
    },
    /// Build the wake word from the recordings so far, save it and start
    /// over with it.
    WakeFinish,
    /// Record the user saying the wake phrase once and score it against
    /// the saved wake word ([`mictest::Outcome::WakeScore`]), so a weak
    /// wake word can be told apart from a microphone that hears nothing.
    /// Stopped like the microphone test.
    WakeTry,
    /// Play a voice sample from the settings window; answered with
    /// [`Update::VoicePreview`].
    PreviewVoice(alwaysbot_audio::Pcm),
    /// A call started (`Some`, naming who is on it) or ended (`None`).
    /// The engine's own call watcher reports through its own channel and
    /// is handled the same way; tests send this.
    #[cfg_attr(not(test), allow(dead_code))]
    Call(Option<String>),
    /// Music or a video started or stopped. The engine's own media watcher
    /// reports through its own channel; tests send this.
    #[cfg_attr(not(test), allow(dead_code))]
    Media(Media),
    /// The configuration changed; start over with the new one.
    Reload,
    /// A newer AlwaysBot is out: carry an envelope with its version and
    /// release page (see `updates.rs`).
    UpdateOut {
        version: String,
        page: String,
    },
    /// Put the morning brief together (`brief.rs`): `asked` by the user
    /// (tray, words) and handed over at once, or due by the clock.
    Brief {
        asked: bool,
    },
    /// The user is at the computer (the pointer moved while a brief
    /// waits); only counts as a touch.
    Around,
    /// The watches found something new, or one started failing
    /// (`watches.rs`).
    Watched(crate::watches::Looked),
    /// Something about the house the pet reacts to (`home.rs`).
    Home(crate::home::Noticed),
    /// A device's button on the canvas that needs a yes first.
    AskHome(alwaysbot_core::home::Device, alwaysbot_core::home::Act),
    /// A button of an item on the canvas was pressed: ask, then do it.
    Press(alwaysbot_core::canvas::item::Action),
    Quit,
}

/// How the face should look. The window animates it; this only says what.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FaceView {
    pub name: String,
    pub mood: &'static str,
    pub talking: bool,
    /// A trick in progress.
    pub trick: Option<&'static str>,
    /// One word for the caption, such as "thinking"; empty when the bot
    /// only shows a mood, which the face already does.
    pub doing: &'static str,
    /// Why do-not-disturb is on, when it is.
    pub dnd: Option<String>,
    /// A reply is on its way; no new message can be sent.
    pub busy: bool,
    /// There is something to stop: a reply, speech or listening.
    pub stoppable: bool,
    /// The voice side, when the bot can hear and speak.
    pub voice: Option<VoiceFace>,
    /// The user chose text-only chat: no microphone, no spoken replies.
    pub text_only: bool,
    /// The conversation is private: nothing new is saved.
    pub private: bool,
    /// The user is on a call and the bot muted itself; names the program,
    /// such as "zoom".
    pub call: Option<String>,
    /// Music plays and the pet should dance now and then (`bot.pet_music`).
    pub dance_to_music: bool,
    /// A video plays and the pet should settle down to watch
    /// (`bot.pet_video`).
    pub watching_video: bool,
    /// Anything plays at all, whatever the settings say about it: the pet
    /// keeps its big stunts for a quiet desktop.
    pub media_playing: bool,
    /// How the face joins in with what plays, if it does right now.
    pub joining: Option<alwaysbot_core::presence::Joining>,
    /// The bot waits for the user's yes or no, such as to use a tool or
    /// read the clipboard: the pet stays where it is until it is answered.
    pub asking: bool,
    /// The room the user picked is too cold: the pet shivers.
    pub cold: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VoiceFace {
    /// The user turned the microphone and the bot's voice off. A call
    /// mutes too, but shows in [`FaceView::call`] instead.
    pub muted: bool,
    /// What to say to wake the bot; `None` without a trained wake word,
    /// when it listens on the talk button or key only.
    pub wake_phrase: Option<String>,
    /// Whether replies are said out loud; without a voice they are only
    /// shown.
    pub voiced: bool,
}

/// One line for the chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatEvent {
    You {
        text: String,
    },
    /// The next sentence of the bot's reply.
    Bot {
        text: String,
    },
    /// No reply came, and why. For the canvas, which a sheet was meant for;
    /// the chats get it as a note.
    Failed {
        text: String,
    },
    /// A sentence that is only said: the card that follows shows the same.
    Said,
    /// The reply's line written last goes again: the card that follows says
    /// it. What the card does not say is written anew right after this.
    OnCard,
    /// A line of the reply that is shown on a line of its own and never
    /// spoken, such as a source or a link.
    Shown {
        text: String,
    },
    /// Something that happened, such as a remembered fact.
    Note {
        text: String,
    },
    /// A tool call waits for the user's yes or no. `tool` is its name as
    /// words and `to` where it reaches, such as "api.open-meteo.com".
    Ask {
        id: String,
        text: String,
        tool: String,
        to: String,
        /// The card's question in place of "May I use <tool>?", such as
        /// "May I read your clipboard?".
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// The card's line in place of "Reaches <to>".
        #[serde(skip_serializing_if = "Option::is_none")]
        line: Option<String>,
        /// The answers offered, of "once", "always", "no", "never"; all of
        /// them when `None`.
        #[serde(skip_serializing_if = "Option::is_none")]
        offer: Option<Vec<&'static str>>,
        /// What the call sends, one line for each value, for the card.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        details: Vec<String>,
    },
    /// A coding agent asks the user something: `from` names it and the
    /// folder it works in. Answered with [`Command::AnswerAgent`]; the
    /// question goes away with [`ChatEvent::Asked`].
    Question {
        id: String,
        from: String,
        text: String,
        /// Answers to pick from; the user may always type their own.
        choices: Vec<String>,
    },
    /// The question with this id is settled; its buttons go away.
    Asked {
        id: String,
    },
    /// Who gave the reply and where it runs, such as "this computer ·
    /// direct". `away` when that was not this computer.
    Answered {
        by: String,
        away: bool,
    },
    /// A short answer to hold up: a picture, a value and a line.
    Card(alwaysbot_core::card::Card),
    /// The rest of the reply goes on the Info Sheet, under this title.
    Sheet {
        title: String,
    },
    /// The next piece of the Info Sheet, in Markdown.
    SheetText {
        text: String,
    },
    /// The page this reply's Info Sheet came from, offered as "Open in
    /// {label}". Only a sheet still filling takes it.
    SheetSource {
        label: String,
        url: String,
    },
    /// The bot caught something dropped on it and holds it up, offering
    /// these choices. A question typed or said next is about it.
    Caught {
        label: String,
        preview: String,
        choices: Vec<Choice>,
    },
    /// The bot put down what it held.
    LetGo,
    /// The bot carries an envelope until it is opened: a reminder that
    /// came due (`what` "reminder") or a reply that finished while the
    /// user was away ("reply"). `quiet` when it must not make a sound
    /// (do-not-disturb, a call, muted or text only).
    Envelope {
        id: String,
        what: String,
        label: String,
        small: String,
        quiet: bool,
        /// Brought again to a user who is back: knock even though it is
        /// already carried.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        bring: bool,
    },
    /// The envelope was opened, or is gone; for a reply the chat opens.
    Opened {
        id: String,
        what: String,
    },
    /// A desktop notification came: the pet looks up for a moment.
    /// Nothing about it is in the event.
    Noticed,
    /// The song that plays, for the line under the pet's chat. `title`
    /// is empty when no music plays; the line then goes away.
    NowPlaying {
        title: String,
        artist: String,
        playing: bool,
    },
    /// The timers running now, for a countdown; empty when none run.
    Timers {
        timers: Vec<Timer>,
    },
    /// The reply is complete.
    Done,
    /// The user cleared the conversation; the chat panel empties.
    Clear,
}

/// A running timer: when it rings (seconds since 1970) and what for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Timer {
    pub id: u64,
    pub due: i64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    Face(FaceView),
    Chat(ChatEvent),
    /// The bot does one of its character's own moves, such as "kick".
    /// Only the pet shows it.
    Move(String),
    /// The microphone test's meter.
    MicLevel(mictest::Level),
    /// How the microphone test ended.
    MicHeard(mictest::Outcome),
    /// Open the window with the activity log or what the bot knows about
    /// the user, as asked in the chat.
    Show(crate::trust::View),
    /// A voice sample played (`None`), or why it could not.
    VoicePreview(Option<String>),
    /// Switch between the face and the pet, as `/pet` asked.
    PetMode,
    /// Open the settings window, as `/settings` asked.
    Settings,
    /// Do this on the canvas (`canvas.rs`), as asked in the chat or aloud.
    Canvas(alwaysbot_core::canvas::ask::Ask),
    /// `/name` gave the bot this name and saved it.
    Renamed(String),
    /// Quit AlwaysBot, as `/quit` asked.
    Quit,
    /// `/character` chose this character and saved it: show it.
    Character(String),
    /// The engine has saved what it had to and is gone.
    Stopped,
}

type Turn<'a> = Pin<Box<dyn Future<Output = Result<Option<Origin>, TurnError>> + 'a>>;

/// Waits for the running reply, or forever when there is none.
async fn finished(turn: &mut Option<Turn<'_>>) -> Result<Option<Origin>, TurnError> {
    match turn {
        Some(turn) => turn.as_mut().await,
        None => std::future::pending().await,
    }
}

type Polling<'a> = Pin<Box<dyn Future<Output = Result<Vec<Held>, String>> + 'a>>;
type Deciding<'a> = Pin<Box<dyn Future<Output = (String, bool, Result<(), String>)> + 'a>>;

/// Waits for a running request to finish, or forever when there is none.
async fn settled<T>(running: &mut Option<Pin<Box<dyn Future<Output = T> + '_>>>) -> T {
    match running {
        Some(running) => running.as_mut().await,
        None => std::future::pending().await,
    }
}

/// A tool call the user turned down: which tool, with which arguments.
#[derive(Debug, PartialEq, Eq)]
struct Refused(String, Vec<(String, String)>);

impl Refused {
    fn of(held: &Held) -> Self {
        Self(held.tool.clone(), held.arguments.clone())
    }
}

/// A question to the user about a held tool call.
struct Asking {
    held: Held,
    /// The tick after which no answer counts as no.
    until: u64,
}

type Hearing = tokio::task::JoinHandle<Result<String, alwaysbot_audio::AudioError>>;

/// How old the bot's last reply may be to count as what a follow-up
/// answers.
const LAST_REPLY_MINUTES: i64 = 10;

/// How long only the wake word starts listening after a line was dropped
/// as talk not meant for the bot: the rest of that conversation or call.
const OVERHEARD_PAUSE: Duration = Duration::from_secs(5 * 60);

/// Most answers in a row to lines heard without the wake word.
const MAX_UNASKED_RUN: u8 = 2;

/// How long the follow-up window stays shut after the user said the bot
/// answered talk that was not for it.
const FOLLOW_UP_PAUSE: Duration = Duration::from_secs(15 * 60);

/// How long a loaded model is taken to stay loaded: Ollama unloads one
/// after five idle minutes unless told otherwise.
const CHECKER_WARM_AGAIN: Duration = Duration::from_secs(4 * 60);

/// Whether `ALWAYSBOT_VOICE_DEBUG` asks for what the voice loop hears.
fn voice_debug() -> bool {
    std::env::var_os("ALWAYSBOT_VOICE_DEBUG").is_some_and(|v| !v.is_empty() && v != "0")
}

/// What it takes to check that a line heard without the wake word (the
/// follow-up window, talking over the bot) was said to it and not to
/// someone else in the room (`alwaysbot_core::addressed`).
struct FollowUpCheck {
    checker: Option<alwaysbot_brain::addressed::Checker>,
    bot: String,
    last_reply: Option<String>,
    /// What came before, when this goes on after a part that sounded
    /// unfinished: the two are checked together.
    before: Option<String>,
    /// Set when the line was dropped as not meant for the bot.
    dropped: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl FollowUpCheck {
    fn new(
        checker: Option<&alwaysbot_brain::addressed::Checker>,
        bot: &str,
        memory: &Memory,
        before: Option<&str>,
        dropped: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        // Only a reply from just now: one from yesterday is no reason to
        // take what is said in the room for a follow-up.
        let since = chrono::Utc::now() - chrono::Duration::minutes(LAST_REPLY_MINUTES);
        let last_reply = memory.recent_turns(1).ok().and_then(|turns| {
            turns
                .into_iter()
                .rev()
                .find(|turn| turn.role == alwaysbot_core::memory::Role::Bot && turn.at >= since)
                .map(|turn| turn.text)
        });
        Self {
            checker: checker.cloned(),
            bot: bot.to_string(),
            last_reply,
            before: before.map(str::to_string),
            dropped: dropped.clone(),
        }
    }
}

/// Speech recognition, then, for a line heard without the wake word, the
/// check that it was meant for the bot: a line said to someone else comes
/// out empty, as if nothing was heard, so the bot goes quietly back to
/// waiting for its wake word.
fn checked_hearing(hearing: Hearing, check: Option<FollowUpCheck>) -> Hearing {
    let Some(check) = check else {
        return hearing;
    };
    tokio::spawn(async move {
        let text = hearing
            .await
            .map_err(|e| alwaysbot_audio::AudioError::Transcribe(e.to_string()))??;
        if text.trim().is_empty() {
            return Ok(text);
        }
        let whole = match &check.before {
            Some(before) => unfinished::joined(before, &text),
            None => text.clone(),
        };
        let checked = alwaysbot_brain::addressed::check(
            check.checker.as_ref(),
            &check.bot,
            check.last_reply.as_deref(),
            &whole,
        )
        .await;
        let (kept, why) = match checked.verdict {
            alwaysbot_core::addressed::Verdict::ForMe(why) => (true, why),
            alwaysbot_core::addressed::Verdict::NotForMe(why) => (false, why),
            alwaysbot_core::addressed::Verdict::Unsure => (true, "unsure"),
        };
        alwaysbot_core::timing::mark(&format!(
            "checked it was said to the bot ({}, {:.2} s)",
            if checked.by_model { "model" } else { "rules" },
            checked.seconds
        ));
        if std::env::var_os("ALWAYSBOT_VOICE_DEBUG").is_some_and(|v| !v.is_empty() && v != "0") {
            eprintln!(
                "heard without the wake word: {whole:?} {} ({why}; {} in {:.2} s)",
                if kept {
                    "is for the bot"
                } else {
                    "is not for the bot, dropped"
                },
                if checked.by_model { "model" } else { "rules" },
                checked.seconds
            );
        }
        if !kept {
            check
                .dropped
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(if kept { text } else { String::new() })
    })
}

/// What a microphone test that opened its own stream reports. It runs
/// when the face has no voice of its own, so nothing else holds the
/// microphone.
enum AloneCheck {
    Level(mictest::Level),
    Done(mictest::Outcome),
    /// What was said, not recognized: the wake word is taught from it,
    /// and without a speech recognition model the test ends with it.
    Recorded(Vec<f32>),
}

/// Waits for the next report of a test with its own stream, or forever
/// when there is none.
async fn alone_report(alone: &mut Option<UnboundedReceiver<AloneCheck>>) -> Option<AloneCheck> {
    match alone {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// Runs the microphone test with a stream of its own, on its own thread.
/// With `recognize` (and a speech recognition model) it ends with what the
/// bot understood; otherwise with the recording itself.
fn check_alone(
    paths: &Paths,
    config: &Config,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    recognize: bool,
) -> UnboundedReceiver<AloneCheck> {
    use alwaysbot_audio::miccheck::Recorded;
    let (tx, rx) = unbounded_channel();
    let (paths, config) = (paths.clone(), config.clone());
    let recognize = recognize && paths.stt_model(&config).exists();
    std::thread::spawn(move || {
        let mut throttle = mictest::Throttle::new();
        let level_tx = tx.clone();
        let on_level = move |level, mark, hearing| {
            if throttle.due(std::time::Instant::now()) {
                let _ = level_tx.send(AloneCheck::Level(mictest::Level {
                    level,
                    mark,
                    hearing,
                }));
            }
        };
        let report = if recognize {
            AloneCheck::Done(mictest::Outcome::from_result(
                alwaysbot_audio::miccheck::listen_once(
                    &paths,
                    &config,
                    mictest::WAIT_SECONDS,
                    &stop,
                    on_level,
                ),
            ))
        } else {
            match alwaysbot_audio::miccheck::record_once(
                &config,
                mictest::WAIT_SECONDS,
                &stop,
                on_level,
            ) {
                Ok(Recorded::Speech(samples)) => AloneCheck::Recorded(samples),
                Ok(Recorded::Nothing(advice)) => {
                    AloneCheck::Done(mictest::Outcome::Nothing { advice })
                }
                Err(e) => AloneCheck::Done(mictest::Outcome::Failed {
                    error: e.to_string(),
                }),
            }
        };
        let _ = tx.send(report);
    });
    rx
}

/// What the microphone test records for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MicFor {
    /// The words, made out by speech recognition.
    Test,
    /// One recording for teaching the wake word.
    WakeTake,
    /// A try of the saved wake word.
    WakeTry,
}

/// A recording made for the wake word: kept for teaching it, or scored
/// against the saved one.
fn for_wake(
    mic_for: MicFor,
    takes: &mut Vec<Vec<f32>>,
    samples: Vec<f32>,
    paths: &Paths,
    config: &Config,
) -> mictest::Outcome {
    match mic_for {
        MicFor::WakeTry => try_wake(&paths.wake_model(config), &samples),
        _ => take_for_wake(takes, samples),
    }
}

/// How close `samples` come to the saved wake word.
fn try_wake(model: &std::path::Path, samples: &[f32]) -> mictest::Outcome {
    if !model.exists() {
        return mictest::Outcome::Failed {
            error: "no wake word is saved yet; teach it first".to_string(),
        };
    }
    let trimmed = alwaysbot_audio::wake::trim(samples);
    match alwaysbot_audio::wake::score(model, &trimmed) {
        // Rounded as the strictness slider is shown.
        Ok(score) => mictest::Outcome::WakeScore {
            score: (score * 100.0).round() / 100.0,
        },
        Err(e) => mictest::Outcome::Failed {
            error: format!("the wake word could not be checked: {e}"),
        },
    }
}

/// Keeps one recording of the wake phrase and says how many there are.
fn take_for_wake(takes: &mut Vec<Vec<f32>>, samples: Vec<f32>) -> mictest::Outcome {
    takes.push(samples);
    mictest::Outcome::Took {
        taken: takes.len(),
        needed: alwaysbot_audio::wake::SUGGESTED_RECORDINGS,
    }
}

/// Builds the wake word from the recordings, saves it where the bot looks
/// for it, and saves the strictness picked from the recordings.
fn train_wake(paths: &Paths, config: &Config, takes: &[Vec<f32>]) -> mictest::Outcome {
    let phrase = config.bot.wake_phrase();
    match alwaysbot_audio::wake::train(&phrase, takes, &paths.wake_model(config)) {
        Ok(calibration) => {
            // The settings slider moves in steps of 0.05.
            let threshold = alwaysbot_audio::wake::slider_threshold(calibration.threshold);
            let saved = Config::load(&paths.config()).and_then(|mut next| {
                next.voice.wake_threshold = threshold;
                next.save(&paths.config())
            });
            if let Err(e) = saved {
                eprintln!("The wake word strictness could not be saved: {e}");
            }
            mictest::Outcome::WakeSaved {
                phrase,
                threshold,
                clear: calibration.separated,
            }
        }
        Err(e) => mictest::Outcome::Failed {
            error: format!("the wake word could not be built: {e}"),
        },
    }
}

/// Waits for the next thing the voice side has to handle, or forever when
/// the window is text only.
async fn voice_input(voice: &mut Option<VoiceLink>) -> VoiceInput {
    if let Some(link) = voice {
        if let Some(input) = link.next().await {
            return input;
        }
    }
    std::future::pending().await
}

/// Waits for speech recognition to finish, or forever when nothing was said.
async fn understood(hearing: &mut Option<Hearing>) -> Result<String, String> {
    match hearing {
        Some(hearing) => match hearing.await {
            Ok(Ok(text)) => Ok(text),
            Ok(Err(e)) => Err(e.to_string()),
            Err(e) => Err(e.to_string()),
        },
        None => std::future::pending().await,
    }
}

fn dnd_reason(paths: &Paths, config: &Config) -> Option<String> {
    dnd::reason_now(&paths.dnd(), &config.dnd.quiet_hours).map(|reason| reason.short())
}

fn chat_line(name: &str, event: &ReplyEvent) -> Option<ChatEvent> {
    let note = |text: String| Some(ChatEvent::Note { text });
    match event {
        ReplyEvent::Mood(_) => None,
        ReplyEvent::Sentence(text) => Some(ChatEvent::Bot { text: text.clone() }),
        ReplyEvent::Shown(text) => Some(ChatEvent::Shown { text: text.clone() }),
        ReplyEvent::Remember(fact) => note(format!("remembered: {fact}")),
        // What was really forgotten comes as a note once it is done.
        ReplyEvent::Forget(_) => None,
        ReplyEvent::Note(text) => note(text.clone()),
        ReplyEvent::Trick(trick) => note(format!("{name} does a {trick}")),
        ReplyEvent::Card(card) => Some(ChatEvent::Card(card.clone())),
        ReplyEvent::Sheet(title) => Some(ChatEvent::Sheet {
            title: title.clone(),
        }),
        ReplyEvent::SheetText(text) => Some(ChatEvent::SheetText { text: text.clone() }),
        ReplyEvent::Move(what) => note(format!("{name} does a {what}")),
        // Set by the engine before it gets here (see `model_reminder`).
        ReplyEvent::Remind { .. } => None,
    }
}

/// The chat line for a turn that failed. A brain that cannot be reached or
/// refuses is usually a setup problem (no model server running, a model
/// that was never downloaded), so the line says where to fix it instead of
/// leaving a new user with an address and a status code.
fn could_not_answer(name: &str, error: &TurnError) -> String {
    let mut text = format!("{name} could not answer: {error}");
    if let TurnError::Brain(BrainError::Unavailable { .. } | BrainError::Failed { .. }) = error {
        let end = text.trim_end().trim_end_matches('.').len();
        text.truncate(end);
        text.push_str(SETUP_HINT);
    }
    text
}

const SETUP_HINT: &str = ". To pick who answers, open Settings (the gear button) and look \
    under Brain, or choose Change who answers in the tray menu.";

const NO_VOICE: &str = "voice is not set up yet; Settings, under Voice, shows what is missing";
const TEXT_ONLY: &str = "text-only chat is on; type /text to turn voice back on";

/// Moves the face for a piece of the reply and, with a voice, says it.
fn say(presence: &mut Presence, voice: &mut Option<VoiceLink>, event: &ReplyEvent) {
    presence.on_reply(event);
    if let (Some(link), ReplyEvent::Sentence(sentence)) = (voice, event) {
        if let Some(words) = alwaysbot_core::reply::speakable(sentence) {
            link.say(&words);
        }
    }
}

/// Shows a piece of the reply and, with a voice, says it.
fn deliver(
    name: &str,
    presence: &mut Presence,
    voice: &mut Option<VoiceLink>,
    event: &ReplyEvent,
    emit: &mut impl FnMut(Update),
) {
    say(presence, voice, event);
    if let Some(line) = chat_line(name, event) {
        emit(Update::Chat(line));
    }
    if let ReplyEvent::Move(what) = event {
        emit(Update::Move(what.clone()));
    }
}

/// A reply while it streams in, so that a sentence that only repeats the
/// reply's card is said but not written next to it. The card may come
/// before the sentence or after it.
#[derive(Debug, Default)]
struct Streaming {
    card: Option<alwaysbot_core::card::Card>,
    /// The chat line being written.
    line: Vec<ReplyEvent>,
}

impl Streaming {
    /// Like [`deliver`], for the next piece of this reply.
    fn deliver(
        &mut self,
        name: &str,
        presence: &mut Presence,
        voice: &mut Option<VoiceLink>,
        event: &ReplyEvent,
        emit: &mut impl FnMut(Update),
    ) {
        match event {
            ReplyEvent::Sentence(text) => {
                if self.card.as_ref().is_some_and(|card| card.repeats(text)) {
                    say(presence, voice, event);
                    return;
                }
                self.line.push(event.clone());
            }
            ReplyEvent::Shown(_) => self.line.push(event.clone()),
            ReplyEvent::Card(card) => {
                let mut line = std::mem::take(&mut self.line);
                let written = line.len();
                line.retain(|e| !matches!(e, ReplyEvent::Sentence(text) if card.repeats(text)));
                if line.len() < written {
                    emit(Update::Chat(ChatEvent::OnCard));
                    for kept in line.iter().filter_map(|e| chat_line(name, e)) {
                        emit(Update::Chat(kept));
                    }
                }
                self.card = Some(card.clone());
            }
            // Anything else in the chat ends the line.
            _ if chat_line(name, event).is_some() => self.line.clear(),
            _ => {}
        }
        deliver(name, presence, voice, event, emit);
    }
}

/// Something the bot carries for the user until it is opened.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Carried {
    Reminder(Reminder),
    Reply,
    /// Notifications held while the user was busy.
    Notices(Vec<Notice>),
    /// A newer version is out, with its release page.
    Update {
        version: String,
        page: String,
    },
    /// The morning brief, put together while the user was away or busy.
    Brief(Box<crate::brief::Ready>),
    /// Something new a watch found, such as mail from someone.
    Watch(alwaysbot_core::watches::Alert),
    /// The washer or dryer is done, since the time given.
    Laundry(String),
    /// Work that went on after an answer is over.
    Job(Box<Job>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Envelope {
    id: String,
    carried: Carried,
}

impl Envelope {
    fn kind(&self) -> &'static str {
        match self.carried {
            Carried::Reminder(_) => "reminder",
            Carried::Reply => "reply",
            Carried::Notices(_) => "notifications",
            Carried::Update { .. } => "update",
            Carried::Brief(_) => "brief",
            Carried::Watch(_) => "watch",
            Carried::Laundry(_) => "laundry",
            Carried::Job(_) => "job",
        }
    }

    /// The envelope as the window shows it. What a reminder says stays
    /// inside until it is opened.
    fn event(&self, quiet: bool) -> ChatEvent {
        let (label, small) = match &self.carried {
            Carried::Reminder(reminder) => {
                let due = reminder.due_local();
                let late = chrono::Local::now() - due > chrono::Duration::minutes(2);
                let when = alwaysbot_core::hours::time(&due);
                let small = if late {
                    format!("was due at {when}")
                } else {
                    format!("for {when}")
                };
                ("A reminder".to_string(), small)
            }
            Carried::Reply => (
                "Your answer".to_string(),
                "came while you were away".to_string(),
            ),
            Carried::Notices(held) => alwaysbot_core::notices::envelope(held.len()),
            Carried::Update { version, .. } => (
                format!("Version {version} is out"),
                "the release notes are inside".to_string(),
            ),
            Carried::Brief(ready) => ready.label(),
            Carried::Watch(alert) => (alert.label.clone(), alert.small.clone()),
            Carried::Laundry(at) => ("The laundry is done".to_string(), format!("at {at}")),
            Carried::Job(job) => (job.label(), "what came of it is inside".to_string()),
        };
        ChatEvent::Envelope {
            id: self.id.clone(),
            what: self.kind().to_string(),
            label,
            small,
            quiet,
            bring: false,
        }
    }
}

/// Answers a message about reminders here, without the brain
/// (`alwaysbot_core::reminding`). Returns false when it is not about
/// reminders.
#[allow(clippy::too_many_arguments)]
fn about_reminders(
    text: &str,
    shown: &str,
    paths: &Paths,
    name: &str,
    store: &mut Reminders,
    carried: &mut Vec<Envelope>,
    presence: &mut Presence,
    voice: &mut Option<VoiceLink>,
    emit: &mut impl FnMut(Update),
) -> bool {
    let Some(told) = reminding::answer(paths, store, text, chrono::Local::now()) else {
        return false;
    };
    emit(Update::Chat(ChatEvent::You {
        text: shown.to_string(),
    }));
    drop_gone(store, carried, emit);
    local_reply(name, presence, voice, &told.events, emit);
    true
}

/// Puts down the envelopes of reminders that are no longer waiting:
/// canceled, here or in a terminal.
fn drop_gone(store: &Reminders, carried: &mut Vec<Envelope>, emit: &mut impl FnMut(Update)) {
    carried.retain(|envelope| {
        let keep = match &envelope.carried {
            Carried::Reminder(reminder) => store
                .waiting
                .iter()
                .any(|r| r.id == reminder.id && r.due == reminder.due),
            _ => true,
        };
        if !keep {
            emit(Update::Chat(ChatEvent::Opened {
                id: envelope.id.clone(),
                what: envelope.kind().to_string(),
            }));
        }
        keep
    });
}

/// "What have you done today?", "what do you know about me" and their
/// commands open their window here, with a short line; no brain is asked.
/// Returns whether `text` was one of them.
fn about_views(
    text: &str,
    name: &str,
    presence: &mut Presence,
    voice: &mut Option<VoiceLink>,
    emit: &mut impl FnMut(Update),
) -> bool {
    let Some(view) = crate::trust::wanted(text, name) else {
        return false;
    };
    emit(Update::Chat(ChatEvent::You {
        text: text.to_string(),
    }));
    emit(Update::Show(view));
    let line = ReplyEvent::Sentence(view.line().to_string());
    local_reply(name, presence, voice, &[line], emit);
    true
}

/// Does what was asked of the canvas and says so in a line. Something for
/// the brain to write there is returned instead: the request and the
/// sheet's title.
#[allow(clippy::too_many_arguments)]
fn about_canvas(
    ask: alwaysbot_core::canvas::ask::Ask,
    text: &str,
    name: &str,
    presence: &mut Presence,
    voice: &mut Option<VoiceLink>,
    emit: &mut impl FnMut(Update),
) -> Option<(String, String)> {
    use alwaysbot_core::canvas::ask::Ask;
    emit(Update::Chat(ChatEvent::You {
        text: text.to_string(),
    }));
    emit(Update::Canvas(ask.clone()));
    // Which board it goes on is the canvas's to see to.
    let ask = match ask {
        Ask::On(_, ask) | Ask::To(_, _, ask) => *ask,
        ask => ask,
    };
    match ask {
        Ask::Write { request, title } => Some((request, title)),
        ask => {
            let line = ReplyEvent::Sentence(crate::canvas::answer(&ask));
            local_reply(name, presence, voice, &[line], emit);
            None
        }
    }
}

/// Answers the small jobs AlwaysBot does without a model ("save this as
/// a note", "mute until 3"). Returns false when the message is none of
/// them. `dnd` follows a change at once.
#[allow(clippy::too_many_arguments)]
fn about_chores(
    text: &str,
    shown: &str,
    paths: &Paths,
    config: &Config,
    memory: &Memory,
    name: &str,
    dnd: &mut Option<String>,
    presence: &mut Presence,
    voice: &mut Option<VoiceLink>,
    emit: &mut impl FnMut(Update),
) -> bool {
    use alwaysbot_core::chores::{self, Chore};
    let now = chrono::Local::now();
    let Some(chore) = chores::understand(text, now) else {
        return false;
    };
    emit(Update::Chat(ChatEvent::You {
        text: shown.to_string(),
    }));
    let mut events = Vec::new();
    let switch = |on: alwaysbot_core::dnd::DndSwitch, events: &mut Vec<ReplyEvent>| match on
        .save(&paths.dnd())
    {
        Ok(()) => true,
        Err(e) => {
            events.push(ReplyEvent::Note(format!(
                "do-not-disturb could not be saved: {e}"
            )));
            false
        }
    };
    match chore {
        Chore::Note { text: words } => {
            let words = match words {
                Some(words) => Some(words),
                // "this": the bot's last answer.
                None => memory.recent_turns(1).ok().and_then(|turns| {
                    turns
                        .into_iter()
                        .rev()
                        .find(|t| t.role == alwaysbot_core::memory::Role::Bot)
                        .map(|t| t.text)
                }),
            };
            let live = config.with_live_changes(&paths.config());
            match (words, live.memory.vaults.iter().find(|vault| vault.write)) {
                (None, _) => events.push(ReplyEvent::Sentence(
                    "There's nothing to save yet. Say \"take a note:\" and the words.".to_string(),
                )),
                (Some(_), None) => events.push(ReplyEvent::Sentence(
                    "I have no notes folder I may write to. Turn on writing for one in settings."
                        .to_string(),
                )),
                (Some(words), Some(vault)) => {
                    let title = chores::note_title(&words);
                    match alwaysbot_core::notes::write_note(vault, &title, &words, now.date_naive())
                    {
                        Ok(path) => {
                            events.push(ReplyEvent::Sentence("Saved it as a note.".to_string()));
                            events.push(ReplyEvent::Card(alwaysbot_core::card::Card {
                                icon: alwaysbot_core::card::CardIcon::Check,
                                big: "Saved".to_string(),
                                small: alwaysbot_core::card::plain(
                                    &title,
                                    alwaysbot_core::card::MAX_SMALL,
                                ),
                            }));
                            events.push(ReplyEvent::Note(format!("saved to {}", path.display())));
                        }
                        Err(e) => events.push(ReplyEvent::Sentence(format!(
                            "I couldn't save the note: {e}."
                        ))),
                    }
                }
            }
        }
        Chore::MuteUntil(until) => {
            let on = alwaysbot_core::dnd::DndSwitch::on(Some(until.with_timezone(&chrono::Utc)));
            if switch(on, &mut events) {
                events.push(ReplyEvent::Sentence(format!(
                    "Okay, quiet until {}.",
                    alwaysbot_core::hours::time(&until)
                )));
            }
        }
        Chore::Mute => {
            if switch(alwaysbot_core::dnd::DndSwitch::on(None), &mut events) {
                events.push(ReplyEvent::Sentence(
                    "Okay, quiet until you say I can talk again.".to_string(),
                ));
            }
        }
        Chore::Unmute => {
            if switch(alwaysbot_core::dnd::DndSwitch::off(), &mut events) {
                events.push(ReplyEvent::Sentence("I'm back.".to_string()));
            }
        }
        Chore::CannotMute(why) => {
            events.push(ReplyEvent::Sentence(format!("{}.", capitalized(&why))));
        }
    }
    // The answer is said before do-not-disturb silences the voice.
    local_reply(name, presence, voice, &events, emit);
    *dnd = dnd_reason(paths, config);
    presence.set_dnd(dnd.is_some());
    if let Some(link) = voice.as_mut() {
        link.set_dnd(dnd.is_some());
    }
    true
}

/// "Next song", "pause the music" and the like: sent to the music player
/// here, the same way as the buttons under the pet's chat, so it works
/// with every brain. Returns false when the message is not about music.
#[allow(clippy::too_many_arguments)]
fn about_music(
    text: &str,
    shown: &str,
    config: &Config,
    hush: &mut MusicHush,
    name: &str,
    presence: &mut Presence,
    voice: &mut Option<VoiceLink>,
    emit: &mut impl FnMut(Update),
) -> bool {
    use alwaysbot_core::chores::{self, Music};
    if let Some(part) = chores::keep_music(text) {
        emit(Update::Chat(ChatEvent::You {
            text: shown.to_string(),
        }));
        let line = crate::canvas::music::keep_playing(part).unwrap_or_else(|why| why);
        local_reply(name, presence, voice, &[ReplyEvent::Sentence(line)], emit);
        return true;
    }
    let Some(asked) = chores::music(text) else {
        return false;
    };
    emit(Update::Chat(ChatEvent::You {
        text: shown.to_string(),
    }));
    let button = match asked {
        Music::Next => player::Control::Next,
        Music::Previous => player::Control::Previous,
        Music::Pause => player::Control::Pause,
        Music::Play => player::Control::Play,
    };
    let bus = PLAYER_BUS
        .lock()
        .ok()
        .and_then(|bus| bus.clone())
        .or_else(|| {
            player::now_playing(&media::Ignore::new(&config.voice.media_ignore)).map(|s| s.bus)
        });
    let line = match bus {
        _ if cfg!(not(target_os = "linux")) => {
            "I can only steer music on Linux for now.".to_string()
        }
        None => "I don't see a music player I can steer.".to_string(),
        Some(bus) => match player::control(&bus, button) {
            Ok(()) => {
                if asked == Music::Pause {
                    // Paused for the question too: do not play it again after.
                    hush.keep_paused();
                }
                match asked {
                    Music::Next => "Skipping.",
                    Music::Previous => "Going back.",
                    Music::Pause => "Paused.",
                    Music::Play => "Playing.",
                }
                .to_string()
            }
            Err(e) => format!("{}.", capitalized(&e)),
        },
    };
    local_reply(name, presence, voice, &[ReplyEvent::Sentence(line)], emit);
    true
}

/// A screen question asked from the tray, the pet's menu or `/screen`:
/// the usual question, or why screenshot questions cannot be asked.
fn screen_asked(config: &Config) -> Understood {
    if config.screenshot.enabled {
        Understood::Wanted(Wanted::Screen(
            alwaysbot_core::screenshot::DEFAULT_QUESTION.to_string(),
        ))
    } else {
        Understood::Off(
            "Screenshot questions are off. Turn them on under Privacy in the settings.".to_string(),
        )
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The card for a reminder: its time, and what it is for.
/// Whether an envelope must arrive without a sound: do-not-disturb, a
/// call, text only, no voice or a muted one.
fn quiet_now(dnd: bool, call: bool, text_only: bool, voice: &Option<VoiceLink>) -> bool {
    dnd || call
        || text_only
        || voice
            .as_ref()
            .is_none_or(|link| link.muted_by_user() || link.hushed())
}

/// Like [`local_reply`], for a card that shows all that the sentence with
/// it says: the sentence is said but not written, so that the chat does not
/// have the same words twice. Without a card everything is written.
pub(crate) fn card_reply(
    name: &str,
    presence: &mut Presence,
    voice: &mut Option<VoiceLink>,
    events: &[ReplyEvent],
    emit: &mut impl FnMut(Update),
) {
    let carded = events.iter().any(|e| matches!(e, ReplyEvent::Card(_)));
    for event in events {
        if carded && matches!(event, ReplyEvent::Sentence(_)) {
            say(presence, voice, event);
            emit(Update::Chat(ChatEvent::Said));
        } else {
            deliver(name, presence, voice, event, emit);
        }
    }
    local_reply(name, presence, voice, &[], emit);
}

/// A reply made here rather than by the brain: shown, said, and done.
pub(crate) fn local_reply(
    name: &str,
    presence: &mut Presence,
    voice: &mut Option<VoiceLink>,
    events: &[ReplyEvent],
    emit: &mut impl FnMut(Update),
) {
    for event in events {
        deliver(name, presence, voice, event, emit);
    }
    if let Some(link) = voice.as_mut() {
        link.reply_done(true, false);
    }
    presence.finished(true);
    emit(Update::Chat(ChatEvent::Done));
}

/// Opens an envelope: a reminder is shown and said and leaves the file; a
/// reply opens the chat. Returns whether there was one.
#[allow(clippy::too_many_arguments)]
fn open_envelope(
    id: &str,
    paths: &Paths,
    name: &str,
    store: &mut Reminders,
    carried: &mut Vec<Envelope>,
    presence: &mut Presence,
    voice: &mut Option<VoiceLink>,
    emit: &mut impl FnMut(Update),
) -> bool {
    let Some(at) = carried.iter().position(|envelope| envelope.id == id) else {
        return false;
    };
    let envelope = carried.remove(at);
    emit(Update::Chat(ChatEvent::Opened {
        id: envelope.id.clone(),
        what: envelope.kind().to_string(),
    }));
    if let Carried::Reminder(reminder) = envelope.carried.clone() {
        let now = chrono::Local::now().timestamp();
        let mut events = Vec::new();
        if let Err(e) = store.change(&paths.reminders(), |store| {
            store.done(reminder.id, now);
        }) {
            // Crossed off here at least, so it does not ring again.
            store.done(reminder.id, now);
            events.push(ReplyEvent::Note(format!(
                "the reminder could not be crossed off: {e}"
            )));
        }
        events.extend(reminding::read_out(&reminder));
        if reminding::all_on_card(&reminder) {
            card_reply(name, presence, voice, &events, emit);
        } else {
            local_reply(name, presence, voice, &events, emit);
        }
    } else if let Carried::Update { version, page } = envelope.carried.clone() {
        let events = [
            ReplyEvent::Sentence(format!("Version {version} is out.")),
            ReplyEvent::Shown(page),
            ReplyEvent::Note(
                "Download and verify it from the settings window (Privacy tab), or with \
                 `alwaysbot update download`. Nothing is installed by itself."
                    .to_string(),
            ),
        ];
        local_reply(name, presence, voice, &events, emit);
    } else if let Carried::Notices(held) = &envelope.carried {
        card_reply(name, presence, voice, &peek::read_out(paths, held), emit);
    } else if let Carried::Brief(ready) = &envelope.carried {
        crate::brief::WAITING.store(false, std::sync::atomic::Ordering::Relaxed);
        local_reply(name, presence, voice, &ready.events(), emit);
    } else if let Carried::Watch(alert) = &envelope.carried {
        local_reply(name, presence, voice, &watch_events(alert), emit);
    } else if let Carried::Laundry(_) = &envelope.carried {
        let said = ReplyEvent::Sentence("The laundry is done.".to_string());
        local_reply(name, presence, voice, &[said], emit);
    } else if let Carried::Job(job) = &envelope.carried {
        local_reply(name, presence, voice, &job.report(), emit);
        jobs::told(&paths.home, &job.id);
    }
    true
}

/// What an opened watch envelope shows: who, said; the subjects only
/// shown, never said.
fn watch_events(alert: &alwaysbot_core::watches::Alert) -> Vec<ReplyEvent> {
    let mut events = vec![ReplyEvent::Sentence(alert.spoken.clone())];
    events.extend(alert.titles.iter().map(|t| ReplyEvent::Shown(t.clone())));
    if alert.titles.is_empty() && alert.sentence != alert.spoken {
        events.push(ReplyEvent::Shown(alert.sentence.clone()));
    }
    events
}

/// Answers commands and questions about the house here, without the brain:
/// "lights off", "is the garage open". What has to be asked of Home
/// Assistant joins `answering`. Returns false when the message is about
/// something else.
#[allow(clippy::too_many_arguments)]
fn about_home<'a>(
    text: &str,
    shown: &str,
    paths: &Paths,
    name: &str,
    talk: &mut alwaysbot_brain::home::Talk,
    answering: &mut Option<crate::agenda::Answering<'a>>,
    presence: &mut Presence,
    voice: &mut Option<VoiceLink>,
    emit: &mut impl FnMut(Update),
) -> bool {
    use alwaysbot_brain::home::Heard;
    let Ok(home) = alwaysbot_core::home::Home::load(&paths.home) else {
        return false;
    };
    if !home.ready() {
        return false;
    }
    let Some(heard) = talk.hear(text, name, &home, chrono::Utc::now().timestamp()) else {
        return false;
    };
    emit(Update::Chat(ChatEvent::You {
        text: shown.to_string(),
    }));
    match heard {
        Heard::Say(line) => {
            local_reply(name, presence, voice, &[ReplyEvent::Sentence(line)], emit);
        }
        Heard::Job(job) => {
            *answering = Some(crate::home::start(paths, home, job, answering.take()));
        }
    }
    true
}

/// Answers a message about watches here, without the brain: starts
/// looking someone up for a mail watch, takes the answer to the question
/// about a new one, lists them or stops them. Returns false when the
/// message is none of these.
#[allow(clippy::too_many_arguments)]
fn about_watches(
    text: &str,
    shown: &str,
    paths: &Paths,
    config: &Config,
    name: &str,
    asking: &mut Option<crate::watches::Asking>,
    finding: &mut Option<crate::watches::Finding>,
    presence: &mut Presence,
    voice: &mut Option<VoiceLink>,
    emit: &mut impl FnMut(Update),
) -> bool {
    use alwaysbot_core::watches::{self, Asked};
    let now = chrono::Utc::now().timestamp();
    let waiting = asking.take().filter(|a| a.until >= now);
    let asked = watches::understand(text);
    let settled = match (&asked, &waiting) {
        (None, Some(waiting)) => waiting.answer(text),
        _ => None,
    };
    if asked.is_none() && settled.is_none() {
        return false;
    }
    emit(Update::Chat(ChatEvent::You {
        text: shown.to_string(),
    }));
    let mut lines: Vec<ReplyEvent> = Vec::new();
    match (asked, settled) {
        (_, Some(crate::watches::Settled::Save(watch))) => {
            lines.push(ReplyEvent::Sentence(crate::watches::save(paths, *watch)));
        }
        (_, Some(crate::watches::Settled::Dropped)) => {
            lines.push(ReplyEvent::Sentence("Okay, no watch then.".to_string()));
        }
        (_, Some(crate::watches::Settled::Again(question))) => {
            *asking = waiting.map(|mut a| {
                a.until = now + watches::ASK_SECONDS;
                a
            });
            lines.push(ReplyEvent::Sentence(question));
        }
        (Some(Asked::MailFrom { who, out_loud }), None) => {
            lines.push(ReplyEvent::Note(format!(
                "looking for {who} in your contacts and mail, on this computer"
            )));
            *finding = Some(crate::watches::find(paths, &who, out_loud));
            for line in &lines {
                deliver(name, presence, voice, line, emit);
            }
            return true;
        }
        (Some(Asked::Calendar { lead, out_loud }), None) => {
            lines.push(ReplyEvent::Sentence(crate::watches::save_calendar(
                paths, config, lead, out_loud,
            )));
        }
        (Some(Asked::Number { aim, out_loud }), None) => {
            let mut watch = watches::Watch::number(*aim, now);
            watch.out_loud = out_loud;
            lines.push(ReplyEvent::Sentence(crate::watches::save(paths, watch)));
        }
        (Some(Asked::List), None) => {
            let list = crate::watches::list(paths);
            let has = !list.first().is_some_and(|l| l.starts_with("No watches"));
            if has {
                lines.push(ReplyEvent::Sentence(format!(
                    "I'm watching {} {}.",
                    list.len(),
                    if list.len() == 1 { "thing" } else { "things" }
                )));
                lines.extend(list.into_iter().map(ReplyEvent::Shown));
            } else {
                lines.extend(list.into_iter().map(ReplyEvent::Sentence));
            }
        }
        (Some(Asked::Stop(which)), None) => {
            lines.push(ReplyEvent::Sentence(crate::watches::stop(paths, &which)));
        }
        (None, None) => return false,
    }
    local_reply(name, presence, voice, &lines, emit);
    true
}

/// What to say when the user asks for voice and there is none.
fn no_voice(text_only: bool) -> &'static str {
    if text_only {
        TEXT_ONLY
    } else {
        NO_VOICE
    }
}

/// Saves text-only chat as `on` and tells the chat. Returns whether it
/// changed; `text_only` follows what is saved.
fn switch_text_only(
    paths: &Paths,
    config: &Config,
    on: bool,
    text_only: &mut bool,
    emit: &mut impl FnMut(Update),
) -> bool {
    if *text_only == on {
        let text = if on {
            "text-only chat is on already"
        } else {
            "text-only chat is off already"
        };
        emit(Update::Chat(ChatEvent::Note {
            text: text.to_string(),
        }));
        return false;
    }
    if let Err(e) = Config::save_text_only(&paths.config(), on) {
        emit(Update::Chat(ChatEvent::Note {
            text: format!("text-only chat could not be changed: {e}"),
        }));
        return false;
    }
    *text_only = on;
    let voice_back = !on && VoiceLink::ready(paths, config);
    emit(Update::Chat(ChatEvent::Note {
        text: commands::text_only_note(on, voice_back),
    }));
    true
}

/// Looks for calls on its own thread while the engine runs, and stops when
/// it is dropped.
struct CallWatcher {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    changes: UnboundedReceiver<CallChange>,
}

impl CallWatcher {
    fn start(config: &Config) -> Self {
        use std::sync::atomic::{AtomicBool, Ordering};
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let (send, changes) = unbounded_channel();
        let ignore = Ignore::new(&config.voice.call_ignore);
        let end_after = Duration::from_secs_f32(config.voice.call_end_seconds.max(0.0));
        let stopped = std::sync::Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut watch = CallWatch::new(CALL_START_AFTER, end_after);
            let mut first = true;
            while !stopped.load(Ordering::Relaxed) {
                let probe = calls::probe(&ignore);
                // A call already running when the bot starts (or restarts
                // after saving settings) mutes at once.
                let change = if first {
                    first = false;
                    watch.observe_ongoing(std::time::Instant::now(), &probe)
                } else {
                    watch.observe(std::time::Instant::now(), &probe)
                };
                if let Some(change) = change {
                    if send.send(change).is_err() {
                        return;
                    }
                }
                let mut waited = Duration::ZERO;
                while waited < CALL_LOOK_EVERY && !stopped.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(200));
                    waited += Duration::from_millis(200);
                }
            }
        });
        Self { stop, changes }
    }
}

impl Drop for CallWatcher {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Looks for music and video playing on its own thread while the engine
/// runs, and stops when it is dropped.
struct MediaWatcher {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    changes: UnboundedReceiver<Media>,
}

impl MediaWatcher {
    /// A watcher when anything is to act on music or video: the pet, or a
    /// voice that keeps quiet or listens harder.
    fn wanted(config: &Config, voiced: bool) -> Option<Self> {
        if cfg!(test) {
            // Tests send what plays themselves; never look at the machine.
            return None;
        }
        // Big stunts and visits wait for quiet, so they need to know too.
        let pet = config.bot.pet_music
            || config.bot.pet_video
            || config.bot.pet_stunts
            || config.bot.pet_visitors;
        // The follow-up window stays shut while anything plays.
        let voice = voiced
            && (config.voice.quiet_during_video
                || config.voice.stricter_wake_during_media
                || config.bot.follow_up);
        (pet || voice).then(|| Self::start(config))
    }

    fn start(config: &Config) -> Self {
        use std::sync::atomic::{AtomicBool, Ordering};
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let (send, changes) = unbounded_channel();
        let ignore = media::Ignore::new(&config.voice.media_ignore);
        let stopped = std::sync::Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut watch = MediaWatch::new();
            while !stopped.load(Ordering::Relaxed) {
                let probe = media::probe_with(&ignore, &crate::desk::full_screen_window);
                if let Some(change) = watch.observe(std::time::Instant::now(), &probe) {
                    if send.send(change).is_err() {
                        return;
                    }
                }
                let mut waited = Duration::ZERO;
                while waited < MEDIA_LOOK_EVERY && !stopped.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(200));
                    waited += Duration::from_millis(200);
                }
            }
        });
        Self { stop, changes }
    }
}

impl Drop for MediaWatcher {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Pauses the music when the user starts talking to the bot (wake word or
/// talk key) and plays it again once the answer is done. Dropped with the
/// engine, it plays the music again too.
#[derive(Default)]
struct MusicHush {
    hushing: Option<tokio::task::JoinHandle<player::Hushed>>,
}

impl MusicHush {
    fn follow(&mut self, listening: bool, engaged: bool, config: &Config) {
        if self.hushing.is_none() && listening {
            let ignore = media::Ignore::new(&config.voice.media_ignore);
            self.hushing = Some(tokio::task::spawn_blocking(move || player::hush(&ignore)));
        } else if self.hushing.is_some() && !engaged {
            self.release();
        }
    }

    /// The user asked to pause the music: it stays paused after the answer.
    /// Streams that were only turned down are still turned back up.
    fn keep_paused(&mut self) {
        if let Some(hushing) = self.hushing.take() {
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                runtime.spawn(async move {
                    if let Ok(mut hushed) = hushing.await {
                        hushed.paused.clear();
                        if !hushed.is_empty() {
                            drop(tokio::task::spawn_blocking(move || player::restore(hushed)));
                        }
                    }
                });
            }
        }
    }

    fn release(&mut self) {
        if let Some(hushing) = self.hushing.take() {
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                runtime.spawn(async move {
                    if let Ok(hushed) = hushing.await {
                        if !hushed.is_empty() {
                            drop(tokio::task::spawn_blocking(move || player::restore(hushed)));
                        }
                    }
                });
            }
        }
    }
}

impl Drop for MusicHush {
    fn drop(&mut self) {
        self.release();
    }
}

/// The player the "now playing" buttons go to.
pub static PLAYER_BUS: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Looks at the music player every two seconds and sends the song when it
/// changes.
struct SongWatcher {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    changes: UnboundedReceiver<Option<player::NowPlaying>>,
}

impl SongWatcher {
    fn start(config: &Config) -> Self {
        use std::sync::atomic::Ordering;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (send, changes) = unbounded_channel();
        let ignore = media::Ignore::new(&config.voice.media_ignore);
        let stopped = std::sync::Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut last: Option<player::NowPlaying> = None;
            while !stopped.load(Ordering::Relaxed) {
                let now = player::now_playing(&ignore);
                if now != last {
                    if send.send(now.clone()).is_err() {
                        return;
                    }
                    last = now;
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
        Self { stop, changes }
    }
}

impl Drop for SongWatcher {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// The next song change, or never without a watcher.
async fn song_change(watcher: &mut Option<SongWatcher>) -> Option<player::NowPlaying> {
    let Some(watcher) = watcher else {
        return std::future::pending().await;
    };
    match watcher.changes.recv().await {
        Some(song) => song,
        None => std::future::pending().await,
    }
}

/// Shows a new song (or none) and shares it with the brain when allowed.
fn on_song(config: &Config, song: Option<player::NowPlaying>, emit: &mut impl FnMut(Update)) {
    if let Ok(mut bus) = PLAYER_BUS.lock() {
        *bus = song.as_ref().map(|s| s.bus.clone());
    }
    alwaysbot_core::playing::share(
        song.as_ref()
            .filter(|_| config.voice.share_now_playing)
            .map(|s| {
                if s.artist.is_empty() {
                    s.title.clone()
                } else {
                    format!("{} by {}", s.title, s.artist)
                }
            }),
    );
    let shown = song.filter(|_| config.voice.now_playing);
    emit(Update::Chat(ChatEvent::NowPlaying {
        title: shown.as_ref().map(|s| s.title.clone()).unwrap_or_default(),
        artist: shown.as_ref().map(|s| s.artist.clone()).unwrap_or_default(),
        playing: shown.as_ref().is_some_and(|s| s.playing),
    }));
}

/// The next change in what plays, or never without a watcher.
async fn media_change(watcher: &mut Option<MediaWatcher>) -> Media {
    let Some(watcher) = watcher else {
        return std::future::pending().await;
    };
    match watcher.changes.recv().await {
        Some(media) => media,
        None => std::future::pending().await,
    }
}

/// Makes the voice match what plays: quiet over a video, and a surer
/// wake word while anything plays, as the settings say.
fn on_media(config: &Config, media: Media, voice: &mut Option<VoiceLink>) {
    if let Some(link) = voice.as_mut() {
        link.set_hushed(media.video && config.voice.quiet_during_video);
        link.set_media_playing(media.any());
        link.set_wake_bar(if media.any() {
            config.voice.media_wake_bar()
        } else {
            None
        });
    }
}

/// The next call change, or never without a watcher.
async fn call_change(watcher: &mut Option<CallWatcher>) -> Option<String> {
    let Some(watcher) = watcher else {
        return std::future::pending().await;
    };
    match watcher.changes.recv().await {
        Some(CallChange::Started(who)) => Some(who),
        Some(CallChange::Ended) => None,
        None => std::future::pending().await,
    }
}

/// Mutes for a call or ends that, and tells the chat. `call` follows.
fn on_call(
    who: Option<String>,
    call: &mut Option<String>,
    voice: &mut Option<VoiceLink>,
    emit: &mut impl FnMut(Update),
) {
    let Some(link) = voice.as_mut() else {
        *call = None;
        return;
    };
    if *call == who {
        return;
    }
    let text = match &who {
        Some(who) => {
            link.set_call_muted(true);
            format!("you're on a call ({who}), so I muted myself until it ends; typing still works")
        }
        None => {
            link.set_call_muted(false);
            if link.muted_by_user() {
                "the call is over; the microphone stays off because you muted it".to_string()
            } else {
                "the call is over; I'm listening again".to_string()
            }
        }
    };
    *call = who;
    emit(Update::Chat(ChatEvent::Note { text }));
}

/// Settles a held call as the user said. An "always" or "never" is kept for
/// the tool, so it is not asked about again, and the chat says so.
fn settle(paths: &Paths, held: &Held, said: Said, emit: &mut impl FnMut(Update)) {
    let said = approval::counted(held, said);
    emit(Update::Chat(ChatEvent::Asked {
        id: held.id.clone(),
    }));
    activity::permission(paths, &held.tool, said.allows(), activity::said_by(said));
    if !said.stands() {
        return;
    }
    let path = paths.standing_answers();
    let mut standing = Standing::load(&path);
    standing.set(&held.tool, said.allows());
    let text = match standing.save(&path) {
        Ok(()) if said.allows() => format!(
            "{} will run without asking from now on; the settings window can change that",
            held.tool
        ),
        Ok(()) => format!(
            "{} will be turned down without asking from now on; the settings window can \
             change that",
            held.tool
        ),
        Err(e) => format!("could not keep that answer for next time: {e}"),
    };
    emit(Update::Chat(ChatEvent::Note { text }));
}

/// Whether a notes folder lets AlwaysBot write, so "save to notes" can be
/// offered.
fn can_save(paths: &Paths, config: &Config) -> bool {
    let live = config.with_live_changes(&paths.config());
    live.memory.vaults.iter().any(|vault| vault.write)
}

/// Catches what was dropped: the bot holds it up and offers what it can do.
fn catch(
    item: &Handed,
    paths: &Paths,
    config: &Config,
    voice: &mut Option<VoiceLink>,
    emit: &mut impl FnMut(Update),
) {
    let label = item.label();
    activity::record(
        paths,
        Entry::new(activity::Kind::File, "you handed me something")
            .target(label.clone())
            .allowed_by(AllowedBy::YouAsked),
    );
    emit(Update::Chat(ChatEvent::Caught {
        label: label.clone(),
        preview: item.preview(),
        choices: item.choices(can_save(paths, config)),
    }));
    if let Some(link) = voice.as_mut().filter(|link| link.voiced()) {
        let offer = if matches!(item.kind, handed::Kind::Link) {
            "Save it, or ask me about it?"
        } else {
            "Shall I summarize it?"
        };
        // Asked out loud, it listens for the answer once it has said it,
        // so "yes" starts the summary. Only when it may speak: muted, on
        // a call or with do-not-disturb it neither asks nor listens.
        let question = format!("Got it. {offer}");
        if link.may_ask() {
            link.ask(&question);
        } else {
            link.say(&question);
        }
    }
}

/// Does what was chosen for the thing held. Saving and remembering happen
/// here; summarizing and questions return what to show and what to send.
fn use_held(
    item: &Handed,
    action: Action,
    paths: &Paths,
    config: &Config,
    memory: &Memory,
    sheet_for: &mut Option<String>,
    emit: &mut impl FnMut(Update),
) -> Option<(String, String)> {
    emit(Update::Chat(ChatEvent::LetGo));
    let sheet = config.bot.info_sheet;
    if let Some(request) = item.request(&action, sheet) {
        // A summary goes on the Info Sheet whole.
        *sheet_for =
            (sheet && action == Action::Summarize).then(|| format!("Summary of {}", item.label()));
        return Some(request);
    }
    let note = |text: String| Update::Chat(ChatEvent::Note { text });
    match action {
        Action::Save => {
            emit(Update::Chat(ChatEvent::You {
                text: format!("Save {} to notes", item.label()),
            }));
            let live = config.with_live_changes(&paths.config());
            match live.memory.vaults.iter().find(|vault| vault.write) {
                None => emit(note(
                    "no notes folder lets AlwaysBot write; turn on `write = true` for one \
                     under [[memory.vaults]]"
                        .to_string(),
                )),
                Some(vault) => {
                    let today = chrono::Local::now().date_naive();
                    let mut text = item.content.clone();
                    if item.cut {
                        text.push_str("\n\n(cut: it was longer than this)");
                    }
                    match alwaysbot_core::notes::write_inbox(
                        vault,
                        &item.note_title(),
                        &text,
                        today,
                    ) {
                        Ok(path) => {
                            emit(Update::Chat(ChatEvent::Card(alwaysbot_core::card::Card {
                                icon: alwaysbot_core::card::CardIcon::Check,
                                big: "Saved".to_string(),
                                small: item.note_title().chars().take(60).collect(),
                            })));
                            emit(note(format!("saved to {}", path.display())));
                        }
                        Err(e) => emit(note(format!("could not save it: {e}"))),
                    }
                }
            }
        }
        Action::Remember => {
            let fact = item.fact().unwrap_or_default();
            emit(Update::Chat(ChatEvent::You {
                text: format!("Remember {}", item.label()),
            }));
            let from = alwaysbot_core::memory::Learned::File(item.label());
            match memory.remember_as(&fact, None, &from) {
                Ok(true) => {
                    activity::record(
                        paths,
                        Entry::new(
                            activity::Kind::Memory,
                            "remembered something from what you handed me",
                        )
                        .target(item.label())
                        .allowed_by(AllowedBy::YouAsked),
                    );
                    emit(Update::Chat(ChatEvent::Card(alwaysbot_core::card::Card {
                        icon: alwaysbot_core::card::CardIcon::Star,
                        big: "Remembered".to_string(),
                        small: item.preview(),
                    })));
                    // The card has a short one whole.
                    if item.preview() != fact {
                        emit(note(format!("remembered: {fact}")));
                    }
                }
                Ok(false) if memory.private().unwrap_or(false) => {
                    emit(note("not saved: this conversation is private".to_string()))
                }
                Ok(false) => emit(note("already remembered".to_string())),
                Err(e) => emit(note(format!("could not remember it: {e}"))),
            }
        }
        Action::PutDown => emit(note(format!("put {} down", item.label()))),
        Action::Summarize | Action::Ask(_) => {}
    }
    emit(Update::Chat(ChatEvent::Done));
    None
}

/// Why the engine came to an end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Quit,
    /// It should start again with the configuration as it is now.
    Reload,
    /// Text-only chat was turned off: start again so the voice comes back.
    VoiceBack,
}

/// What answers: the brain, and for a brain with tools, what holds the
/// tool calls that wait for the user's answer.
#[derive(Clone, Copy)]
pub struct Mind<'a> {
    pub brain: &'a dyn Brain,
    pub gate: Option<&'a dyn Gatekeeper>,
}

/// Runs until [`Command::Quit`], [`Command::Reload`] or until every sender
/// is gone, then saves a summary of the chat. `hint` is a one-time word
/// about voice (`voicehint`), shown once the page is ready for it.
#[allow(clippy::too_many_arguments)]
pub async fn run(
    paths: &Paths,
    config: &Config,
    Mind { brain, gate }: Mind<'_>,
    memory: &Memory,
    mut voice: Option<VoiceLink>,
    mut hint: Option<crate::voicehint::VoiceHint>,
    told: &mut crate::voicenews::Told,
    desk: &mut crate::agent_calls::Desk,
    commands: &mut UnboundedReceiver<Command>,
    mut emit: impl FnMut(Update),
) -> Ended {
    let name = config.bot.name.clone();
    // A policy that is not one of the presets is treated like "ask".
    let preset = permissions::current(&paths.symbiont());
    let asks = preset.is_none_or(Preset::asks);
    let ask_ticks = config.brain.symbiont.ask_seconds * TICKS_PER_SECOND;
    let mut polling: Option<Polling<'_>> = None;
    let mut deciding: Option<Deciding<'_>> = None;
    let mut next_poll = 0;
    // The last tick a reply, a recording or the voice was going on.
    let mut busy_at = 0;
    let mut asking: Option<Asking> = None;
    // Held calls already answered or turned down, so they are not asked twice.
    let mut answered: HashSet<String> = HashSet::new();
    let mut gate_trouble_shown = false;
    let decide = |id: String, answer: Verdict| -> Deciding<'_> {
        Box::pin(async move {
            let result = match gate {
                Some(gate) => gate.answer(&id, answer).await,
                None => Err("nothing to answer".to_string()),
            };
            (id, answer.allows(), result)
        })
    };
    // Calls the user turned down in this reply, by tool and arguments: the
    // model asking for the same one again is turned down without a second
    // question.
    let mut refused: Vec<Refused> = Vec::new();
    let session = Uuid::new_v4().to_string();
    let session = session.as_str();
    let mut presence = Presence::new();
    let mut dnd = dnd_reason(paths, config);
    presence.set_dnd(dnd.is_some());
    if let Some(link) = voice.as_mut() {
        link.set_dnd(dnd.is_some());
    }
    // What the talk button says wakes the bot: the old name's phrase while
    // the wake word is still the one taught before a rename.
    let wake_phrase = voice.as_ref().map_or_else(
        || config.bot.wake_phrase(),
        |link| link.wake_phrase().to_string(),
    );

    let (events_in, mut events) = unbounded_channel::<ReplyEvent>();
    let mut turn: Option<Turn<'_>> = None;
    // Whether the running reply answers something said out loud.
    let mut spoken_turn = false;
    let mut streaming = Streaming::default();
    let mut hearing: Option<Hearing> = None;
    // The microphone test: speech recognition of what was said in it, a
    // test with its own stream, and the meter's pace.
    let mut mic_hearing: Option<Hearing> = None;
    let mut mic_alone: Option<UnboundedReceiver<AloneCheck>> = None;
    let mut mic_stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>> = None;
    let mut mic_throttle = mictest::Throttle::new();
    let mut mic_heard_talking = false;
    // Whether the recording running now teaches the wake word, and the
    // recordings of the wake phrase so far.
    let mut mic_for = MicFor::Test;
    let mut wake_takes: Vec<Vec<f32>> = Vec::new();
    // What the user said before a pause, when it sounded unfinished, and
    // how often the bot has listened on for the rest.
    let mut said_so_far: Option<String> = None;
    // Whether that start was heard without the wake word.
    let mut fragment_unasked = false;
    // Something dropped on the bot that it holds until told what to do.
    let mut holding: Option<Handed> = None;
    // The Info Sheet title the next reply goes under, such as a summary.
    let mut sheet_for: Option<String> = None;
    let mut listened_on = 0u8;
    // The model that tells talk meant for the bot from talk in the room,
    // and when it was last asked to load.
    let follow_up_checker = config
        .voice
        .check_follow_up
        .then(|| alwaysbot_brain::addressed::Checker::for_setup(&config.brain, &paths.symbiont()))
        .flatten();
    let mut checker_warmed: Option<std::time::Instant> = None;
    // Set by the follow-up check when it dropped a line, and how many
    // answers in a row went to lines heard without the wake word.
    let overheard = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut unasked_run = 0u8;
    // The answer begun while the user is still talking.
    let mut early = Early::default();
    // `canvas`: asked for on the canvas, whose window may still be opening.
    let ask =
        |text: String, stored: String, sheet: Option<String>, canvas: bool, start| -> Turn<'_> {
            let sink = events_in.clone();
            Box::pin(async move {
                // A vault connected or a model chosen while the face runs
                // counts from now on.
                // It keeps the character's moves (`config.bot.moves`).
                let mut live = config.with_live_changes(&paths.config());
                // With the canvas open a long answer always has a place to go.
                let canvas = canvas || crate::canvas::is_open();
                if canvas && !live.bot.info_sheet {
                    live.to_mut().bot.info_sheet = true;
                }
                let brain = alwaysbot_brain::for_turn(brain, &config.brain, &live.brain);
                let brain = WithHeadStart::new(brain.get(), start);
                take_turn_full(
                    &brain,
                    memory,
                    &live,
                    session,
                    &text,
                    &stored,
                    sheet.as_deref(),
                    Extras {
                        canvas,
                        ..Extras::default()
                    },
                    |event| {
                        let _ = sink.send(event.clone());
                    },
                )
                .await
                .map(|outcome| outcome.origin)
            })
        };
    // A turn that first reads what the user allowed: the clipboard, a
    // part of the screen, or the kept notifications.
    let ask_peek = |job: peek::Job| -> Turn<'_> {
        let sink = events_in.clone();
        Box::pin(async move {
            let live = config.with_live_changes(&paths.config());
            let shown = job.shown.clone();
            let holding_up = sink.clone();
            let prepared = match job
                .prepare(paths, &live, move |event| {
                    let _ = holding_up.send(event);
                })
                .await
            {
                Ok(prepared) => prepared,
                Err(why) => {
                    let _ = sink.send(ReplyEvent::Sentence(why));
                    return Ok(None);
                }
            };
            let brain = alwaysbot_brain::for_turn(brain, &config.brain, &live.brain);
            let extras = Extras {
                canvas: crate::canvas::is_open(),
                ..prepared.extras
            };
            take_turn_full(
                brain.get(),
                memory,
                &live,
                session,
                &prepared.sent,
                &shown,
                prepared.sheet.as_deref(),
                extras,
                |event| {
                    let _ = sink.send(event.clone());
                },
            )
            .await
            .map(|outcome| outcome.origin)
        })
    };
    let mut ticker = tokio::time::interval(TICK);
    // After a stall or the computer's sleep, go on from here instead of
    // making up for the ticks that were missed.
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut exchanges = 0;
    let mut shown: Option<FaceView> = None;
    let mut ended = Ended::Quit;
    let mut text_only = config.voice.text_only;
    if text_only {
        // Whoever started the engine should not have opened a voice; make
        // sure nothing listens or speaks.
        voice = None;
    }
    // Text-only chat was turned off: start again once no reply is running.
    let mut voice_back = false;
    // The call the bot muted itself for, and what watches for calls. Only
    // a bot that can hear needs muting.
    let mut call: Option<String> = None;
    // Reminders that wait, and the envelopes the bot carries.
    let mut store = Reminders::default();
    let mut store_seen = reminders::Seen::default();
    store.reload_if_changed(&paths.reminders(), &mut store_seen);
    let mut carried: Vec<Envelope> = Vec::new();
    let mut shown_timers: Vec<Timer> = Vec::new();
    // The morning brief being put together, whether the user asked for it
    // meanwhile, and whether a carried one was brought to the user.
    let mut briefing: Option<crate::brief::Briefing<'_>> = None;
    let mut answering: Option<crate::agenda::Answering<'_>> = None;
    // A command for the house waiting for the user's yes, and whether the
    // room is cold.
    let mut home_talk = alwaysbot_brain::home::Talk::default();
    let mut cold_room = false;
    let mut brief_asked = false;
    let mut brief_brought = true;
    // A mail watch's person being looked up, and a new watch waiting for
    // the user's answer.
    let mut finding: Option<crate::watches::Finding> = None;
    let mut watch_asking: Option<crate::watches::Asking> = None;
    // A memory tidy-up running while the user is away, and the tick before
    // which none starts (after one could not reach the brain).
    let mut tidying: Option<Tidying<'_>> = None;
    let mut tidy_after = 0u64;
    let mut next_reply_envelope = 0u64;
    // When the user last clicked, typed or talked.
    let mut last_touch = 0u64;
    let mut call_watcher =
        (voice.is_some() && config.voice.mute_during_calls).then(|| CallWatcher::start(config));
    // Music and video playing, and what watches for them. Titles never
    // reach this loop; only whether music or a video plays.
    let mut media = Media::default();
    let mut media_watcher = MediaWatcher::wanted(config, voice.is_some());
    // The clipboard, the screen and notifications, and what watches for
    // notifications (only when turned on).
    let mut peeks = Peeks {
        pending: None,
        board: Board::default(),
        asked: 0,
    };
    let mut notice_watcher = crate::notices::NoticeWatcher::wanted(config, paths);
    // The song under the pet's chat, and the brain's line about it.
    let mut song_watcher = (config.voice.now_playing || config.voice.share_now_playing)
        .then(|| SongWatcher::start(config));
    // Music paused while the user talks to the bot.
    let mut music_hush = MusicHush::default();
    // How things stand, for calls from coding agents.
    macro_rules! scene {
        () => {{
            let voice_busy = voice.as_ref().is_some_and(|link| {
                let view = link.view();
                view.speaking || link.listening() || link.thinking() || hearing.is_some()
            });
            crate::agent_calls::Scene {
                paths,
                now: presence.ticks(),
                free: !voice_busy
                    && turn.is_none()
                    && asking.is_none()
                    && peeks.pending.is_none()
                    && holding.is_none()
                    && said_so_far.is_none()
                    && briefing.is_none()
                    && answering.is_none()
                    && finding.is_none()
                    && watch_asking.is_none()
                    && mic_hearing.is_none()
                    && mic_alone.is_none()
                    && presence.ticks().saturating_sub(busy_at) >= AGENT_QUIET_TICKS,
                hold: dnd.is_some() || call.is_some(),
                quiet: quiet_now(dnd.is_some(), call.is_some(), text_only, &voice),
                media: media.any(),
                voice_busy,
                ask_ticks,
            }
        }};
    }

    // `/brain` or `/name` changed the settings: start again with them once
    // the answer was said.
    let mut start_over = false;

    loop {
        if start_over
            && turn.is_none()
            && hearing.is_none()
            && !voice.as_ref().is_some_and(|link| link.view().speaking)
        {
            ended = Ended::Reload;
            break;
        }
        if voice_back && turn.is_none() && hearing.is_none() {
            // The speech models take a while to load: say so instead of
            // still showing "text only" until they are in.
            if let Some(mut view) = shown.take() {
                view.text_only = false;
                view.doing = "voice starting…";
                emit(Update::Face(view));
            }
            ended = Ended::VoiceBack;
            break;
        }
        // The user said the start of a thought and nothing more came: answer
        // what there is.
        if said_so_far.is_some()
            && hearing.is_none()
            && turn.is_none()
            && voice
                .as_ref()
                .is_none_or(|link| !link.listening() && !link.thinking())
        {
            let text = said_so_far.take().unwrap_or_default();
            listened_on = 0;
            // Only the start of a sentence, heard without the wake word
            // ("And..."): someone in the room, not a request. Dropped.
            let overheard = fragment_unasked && config.voice.check_follow_up;
            if overheard && voice_debug() {
                eprintln!("heard without the wake word: {text:?} and nothing more, dropped");
            }
            if !text.is_empty() && !overheard {
                let (shown, sent) = match holding.take() {
                    Some(item) => match use_held(
                        &item,
                        item.answer(&text),
                        paths,
                        config,
                        memory,
                        &mut sheet_for,
                        &mut emit,
                    ) {
                        Some(request) => request,
                        None => continue,
                    },
                    None => (text.clone(), text),
                };
                presence.asked();
                emit(Update::Chat(ChatEvent::You {
                    text: shown.clone(),
                }));
                turn = Some(ask(sent, shown, sheet_for.take(), false, None));
                spoken_turn = false;
            }
            continue;
        }
        // Something said out loud was answered here, without the brain (the
        // canvas, music, a reminder): the voice side is done with it too,
        // or the bot would look as if it still thinks.
        if turn.is_none()
            && hearing.is_none()
            && briefing.is_none()
            && answering.is_none()
            && finding.is_none()
        {
            if let Some(link) = voice.as_mut() {
                link.settled();
            }
        }
        // Facts learned in the reply now running say whether it was typed
        // or said.
        memory.set_learning(if spoken_turn {
            alwaysbot_core::memory::Learned::Spoken
        } else {
            alwaysbot_core::memory::Learned::Typed
        });
        if let Some(trouble) = voice.as_mut().and_then(VoiceLink::take_mic_trouble) {
            emit(Update::Chat(ChatEvent::Note { text: trouble }));
        }
        if let Some(link) = voice.as_mut() {
            told.hear(link.take_voice_news());
        }
        let voice_view = voice.as_ref().map(VoiceLink::view);
        let hands_free = voice.as_ref().is_some_and(VoiceLink::hands_free);
        let voiced = voice.as_ref().is_some_and(VoiceLink::voiced);
        presence.set_voice(voice_view);
        let voice_busy = voice_view
            .is_some_and(|v| v.speaking || matches!(v.state, State::Listening | State::Speaking));
        if config.voice.pause_music_on_wake {
            let listening = voice.as_ref().is_some_and(VoiceLink::listening);
            let engaged = voice_busy
                || turn.is_some()
                || hearing.is_some()
                || said_so_far.is_some()
                || voice.as_ref().is_some_and(VoiceLink::thinking);
            music_hush.follow(listening, engaged, config);
        }
        presence.set_media(
            media.music && config.bot.pet_music,
            media.video && config.bot.pet_video,
        );
        let view = FaceView {
            name: name.clone(),
            mood: presence.mood().as_str(),
            talking: presence.talking(),
            trick: presence.trick().map(|(trick, _)| trick.as_str()),
            doing: presence.caption(),
            dnd: dnd.clone(),
            busy: presence.activity() != Activity::Idle,
            stoppable: turn.is_some() || voice_busy,
            voice: voice.as_ref().map(|link| VoiceFace {
                muted: link.muted_by_user(),
                wake_phrase: hands_free.then(|| wake_phrase.clone()),
                voiced,
            }),
            text_only,
            private: memory.private().unwrap_or(false),
            call: call.clone(),
            dance_to_music: media.music && config.bot.pet_music,
            watching_video: media.video && config.bot.pet_video,
            media_playing: media.any(),
            joining: presence.joining(),
            asking: asking.is_some() || peeks.pending.is_some() || desk.asking(),
            cold: cold_room,
        };
        if shown.as_ref() != Some(&view) {
            emit(Update::Face(view.clone()));
            shown = Some(view);
        }

        // The user spoke up or asked to talk while a reply was on its way:
        // that reply is dropped, whatever it was going to say.
        // While the bot waits for a yes or no, listening is for the answer.
        if asking.is_none()
            && voice.as_ref().is_some_and(VoiceLink::listening)
            && (turn.is_some() || hearing.is_some())
        {
            if let Some(hearing) = hearing.take() {
                hearing.abort();
            }
            if turn.take().is_some() {
                refused.clear();
                while events.try_recv().is_ok() {}
                presence.cancelled();
                emit(Update::Chat(ChatEvent::Note {
                    text: "interrupted".to_string(),
                }));
                emit(Update::Chat(ChatEvent::Done));
            }
            spoken_turn = false;
            continue;
        }

        tokio::select! {
            _ = ticker.tick() => {
                presence.tick();
                if let Some(link) = voice.as_mut() {
                    link.tend_microphone();
                }
                let now = presence.ticks();
                // The page asks for the face once it listens; this is for a
                // page that was already open, after a restart of the engine.
                if now >= HINT_AFTER_TICKS && turn.is_none() && hearing.is_none() {
                    show_hint(paths, hint.take(), &mut emit);
                }
                // Word about the voice waits until nothing else is going
                // on, so it does not push a reply out of the bubble.
                if turn.is_some() || hearing.is_some() || voice_busy {
                    busy_at = now;
                }
                if now >= VOICE_NEWS_AFTER_TICKS && now - busy_at >= VOICE_NEWS_QUIET_TICKS {
                    if let Some(text) = told.next_line() {
                        emit(Update::Chat(ChatEvent::Shown { text }));
                        emit(Update::Chat(ChatEvent::Done));
                    }
                }
                let scene = scene!();
                desk.tick(&scene, &name, &mut presence, &mut voice, &mut emit);
                if let (Some(gate), true, None) = (gate, turn.is_some(), polling.as_ref()) {
                    if now >= next_poll {
                        polling = Some(Box::pin(gate.held()));
                    }
                }
                if asking.as_ref().is_some_and(|a| now >= a.until) && deciding.is_none() {
                    let held = asking.take().map(|a| a.held).expect("asking");
                    if let Some(link) = voice.as_mut() {
                        link.stop_asking();
                    }
                    emit(Update::Chat(ChatEvent::Asked { id: held.id.clone() }));
                    emit(Update::Chat(ChatEvent::Note {
                        text: format!("no answer, so {} was not used", held.tool),
                    }));
                    activity::permission(paths, &held.tool, false, AllowedBy::NoAnswer);
                    refused.push(Refused::of(&held));
                    deciding = Some(decide(held.id, Verdict::NoAnswer));
                }
                if let Some(pending) = peeks.pending.take_if(|p| now >= p.until) {
                    if let Some(link) = voice.as_mut() {
                        link.stop_asking();
                    }
                    emit(Update::Chat(ChatEvent::Asked { id: pending.id }));
                    emit(Update::Chat(ChatEvent::Note {
                        text: match pending.wanted {
                            Wanted::Press(_) => "no answer, so I left it",
                            _ => "no answer, so nothing was read",
                        }
                        .to_string(),
                    }));
                }
                let held_back =
                    crate::desk::FULL_SCREEN.load(std::sync::atomic::Ordering::Relaxed);
                if now.is_multiple_of(TICKS_PER_SECOND) {
                    // Notifications are forgotten after a while, and those
                    // held while busy are offered as one envelope after.
                    peeks
                        .board
                        .prune(std::time::Instant::now(), config.notifications.keep());
                    let busy = peek::busy(
                        dnd.is_some(),
                        call.is_some(),
                        voice.as_ref().is_some_and(VoiceLink::muted_by_user),
                    );
                    let offered = carried
                        .iter()
                        .any(|e| matches!(e.carried, Carried::Notices(_)));
                    if !busy && !offered && peeks.board.held() > 0 {
                        let envelope = Envelope {
                            id: format!("notices-{now}"),
                            carried: Carried::Notices(peeks.board.take_held()),
                        };
                        let quiet = quiet_now(dnd.is_some(), call.is_some(), text_only, &voice);
                        emit(Update::Chat(envelope.event(quiet)));
                        carried.push(envelope);
                    }
                    // A brief carried while the user was away or busy is
                    // brought once they are back and free.
                    let away = presence.ticks().saturating_sub(last_touch) >= AWAY_TICKS;
                    if !brief_brought && turn.is_none() && !away && !busy {
                        if let Some(envelope) =
                            carried.iter().find(|e| matches!(e.carried, Carried::Brief(_)))
                        {
                            let quiet = quiet_now(dnd.is_some(), call.is_some(), text_only, &voice);
                            let mut event = envelope.event(quiet);
                            if let ChatEvent::Envelope { bring, .. } = &mut event {
                                *bring = true;
                            }
                            emit(Update::Chat(event));
                        }
                        brief_brought = true;
                        crate::brief::WAITING.store(false, std::sync::atomic::Ordering::Relaxed);
                    }
                    // Set or canceled in a terminal meanwhile.
                    if store.reload_if_changed(&paths.reminders(), &mut store_seen) {
                        drop_gone(&store, &mut carried, &mut emit);
                    }
                    let clock = chrono::Local::now().timestamp();
                    let timers: Vec<Timer> = store
                        .timers(clock)
                        .map(|r| Timer {
                            id: r.id,
                            due: r.due,
                            text: r.text.clone(),
                        })
                        .collect();
                    if timers != shown_timers {
                        emit(Update::Chat(ChatEvent::Timers {
                            timers: timers.clone(),
                        }));
                        shown_timers = timers;
                    }
                }
                if now.is_multiple_of(TICKS_PER_SECOND) && !held_back {
                    let clock = chrono::Local::now().timestamp();
                    let fresh: Vec<Reminder> = store
                        .due(clock)
                        .filter(|r| {
                            !carried
                                .iter()
                                .any(|e| e.carried == Carried::Reminder((*r).clone()))
                        })
                        .cloned()
                        .collect();
                    let quiet = quiet_now(dnd.is_some(), call.is_some(), text_only, &voice);
                    for reminder in fresh {
                        let envelope = Envelope {
                            id: format!("reminder-{}", reminder.id),
                            carried: Carried::Reminder(reminder),
                        };
                        emit(Update::Chat(envelope.event(quiet)));
                        carried.push(envelope);
                    }
                }
                // Jobs that ended: told at once when the bot is free, else
                // carried until opened. One not heard about yet is found
                // again after a restart, as its file says so.
                if now.is_multiple_of(JOBS_TICKS) {
                    jobs::looking(&paths.home);
                    let fresh: Vec<Job> = jobs::untold(&paths.home)
                        .into_iter()
                        .filter(|job| {
                            !carried.iter().any(
                                |e| matches!(&e.carried, Carried::Job(held) if held.id == job.id),
                            )
                        })
                        .collect();
                    let quiet = quiet_now(dnd.is_some(), call.is_some(), text_only, &voice);
                    let busy = peek::busy(
                        dnd.is_some(),
                        call.is_some(),
                        voice.as_ref().is_some_and(VoiceLink::muted_by_user),
                    );
                    // While an answer runs or something is full screen, a
                    // later look finds it again.
                    if turn.is_none() && !held_back {
                        for job in fresh {
                            if !busy {
                                local_reply(
                                    &name,
                                    &mut presence,
                                    &mut voice,
                                    &job.report(),
                                    &mut emit,
                                );
                                jobs::told(&paths.home, &job.id);
                                // Said into an empty room, perhaps: the
                                // envelope leads back to it in the chat.
                                if now.saturating_sub(last_touch) >= AWAY_TICKS
                                    && !carried.iter().any(|e| e.carried == Carried::Reply)
                                {
                                    next_reply_envelope += 1;
                                    let envelope = Envelope {
                                        id: format!("reply-{next_reply_envelope}"),
                                        carried: Carried::Reply,
                                    };
                                    emit(Update::Chat(envelope.event(quiet)));
                                    carried.push(envelope);
                                }
                                // One at a time, so that each is heard.
                                break;
                            }
                            let envelope = Envelope {
                                id: format!("job-{}", job.id),
                                carried: Carried::Job(Box::new(job)),
                            };
                            emit(Update::Chat(envelope.event(quiet)));
                            carried.push(envelope);
                        }
                    }
                }
                // A tidy-up still waiting on the brain stops when the user
                // is back, so their own message does not queue behind it on
                // a local model server. Dropping it cancels the request;
                // nothing in memory has changed yet at that point.
                if tidying.is_some()
                    && (turn.is_some()
                        || call.is_some()
                        || now.saturating_sub(last_touch) < TIDY_AWAY_TICKS)
                {
                    tidying = None;
                    eprintln!("Memory tidy-up stopped: you are back.");
                }
                // Memory is tidied once in a while when the user has been
                // away for some time, nothing runs and no call is on.
                if now.is_multiple_of(60 * TICKS_PER_SECOND)
                    && now >= tidy_after
                    && tidying.is_none()
                    && turn.is_none()
                    && call.is_none()
                    && now.saturating_sub(last_touch) >= TIDY_AWAY_TICKS
                    && alwaysbot_brain::tidy::allowed(config, false).is_ok()
                    && alwaysbot_core::tidy::due(memory, chrono::Utc::now()).unwrap_or(false)
                {
                    tidying = Some(Box::pin(alwaysbot_brain::tidy::tidy_memory(
                        brain, memory, config, false,
                    )));
                }
                if presence.ticks().is_multiple_of(DND_REFRESH_TICKS) {
                    dnd = dnd_reason(paths, config);
                    presence.set_dnd(dnd.is_some());
                    if let Some(link) = voice.as_mut() {
                        link.set_dnd(dnd.is_some());
                    }
                }
            }
            Some(event) = events.recv() => {
                for event in reminding::from_model(event, paths, &mut store) {
                    streaming.deliver(&name, &mut presence, &mut voice, &event, &mut emit);
                }
            }
            done = settled(&mut tidying) => {
                tidying = None;
                match done {
                    Ok(out) if out.plan.too_much || !out.plan.removals.is_empty() => {
                        // Said in the chat, never out loud: the user was away.
                        emit(Update::Chat(ChatEvent::Note {
                            text: out.describe(),
                        }));
                    }
                    Ok(_) => {}
                    Err(e) => {
                        eprintln!("Memory could not be tidied: {e}");
                        tidy_after = presence.ticks() + 3600 * TICKS_PER_SECOND;
                    }
                }
            }
            said = settled(&mut answering) => {
                answering = None;
                local_reply(&name, &mut presence, &mut voice, &said, &mut emit);
            }
            ready = settled(&mut briefing) => {
                briefing = None;
                let mut ready = ready;
                ready.asked |= std::mem::take(&mut brief_asked);
                let away = presence.ticks().saturating_sub(last_touch) >= AWAY_TICKS;
                let busy = peek::busy(
                    dnd.is_some(),
                    call.is_some(),
                    voice.as_ref().is_some_and(VoiceLink::muted_by_user),
                );
                if turn.is_none() && (ready.asked || (!away && !busy)) {
                    local_reply(&name, &mut presence, &mut voice, &ready.events(), &mut emit);
                } else {
                    // One brief at a time; the newest is carried.
                    carried.retain(|e| {
                        let keep = !matches!(e.carried, Carried::Brief(_));
                        if !keep {
                            emit(Update::Chat(ChatEvent::Opened {
                                id: e.id.clone(),
                                what: e.kind().to_string(),
                            }));
                        }
                        keep
                    });
                    brief_brought = ready.asked;
                    crate::brief::WAITING.store(!brief_brought, std::sync::atomic::Ordering::Relaxed);
                    let envelope = Envelope {
                        id: format!("brief-{}", chrono::Local::now().timestamp()),
                        carried: Carried::Brief(Box::new(ready)),
                    };
                    let quiet = away || quiet_now(dnd.is_some(), call.is_some(), text_only, &voice);
                    emit(Update::Chat(envelope.event(quiet)));
                    carried.push(envelope);
                }
            }
            found = settled(&mut finding) => {
                finding = None;
                let now = chrono::Utc::now().timestamp();
                let (question, asking) = crate::watches::Asking::after(found, now);
                watch_asking = asking;
                local_reply(&name, &mut presence, &mut voice, &[ReplyEvent::Sentence(question)], &mut emit);
            }
            song = song_change(&mut song_watcher) => {
                on_song(config, song, &mut emit);
            }
            playing = media_change(&mut media_watcher) => {
                media = playing;
                on_media(config, media, &mut voice);
            }
            found = crate::notices::next(&mut notice_watcher) => {
                let busy = peek::busy(
                    dnd.is_some(),
                    call.is_some(),
                    voice.as_ref().is_some_and(VoiceLink::muted_by_user),
                );
                on_notice(found, busy, &mut peeks, config, &mut notice_watcher, &mut emit);
            }
            who = call_change(&mut call_watcher) => {
                if who.is_some() {
                    said_so_far = None;
                }
                on_call(who, &mut call, &mut voice, &mut emit);
            }
            found = settled(&mut polling) => {
                polling = None;
                next_poll = presence.ticks() + HELD_POLL_TICKS;
                match found {
                    Ok(held) => {
                        let fresh = held.into_iter().find(|held| !answered.contains(&held.id));
                        if let (Some(held), None, None) = (fresh, asking.as_ref(), deciding.as_ref()) {
                            answered.insert(held.id.clone());
                            let standing = Standing::load(&paths.standing_answers()).get(&held.tool);
                            if refused.contains(&Refused::of(&held)) {
                                // Asked again after a no in this reply.
                                emit(Update::Chat(ChatEvent::Note {
                                    text: format!(
                                        "{name} asked for {} again; turned down, as before",
                                        held.tool
                                    ),
                                }));
                                activity::permission(paths, &held.tool, false, AllowedBy::YouSaidNo);
                                deciding = Some(decide(held.id, Verdict::No));
                            } else if let (true, Some(allow)) = (asks, standing) {
                                // Answered once and for all earlier.
                                emit(Update::Chat(ChatEvent::Note {
                                    text: if allow {
                                        format!("{name} used {} (you said always)", held.tool)
                                    } else {
                                        format!(
                                            "{name} wanted to use {}; turned down (you said never)",
                                            held.tool
                                        )
                                    },
                                }));
                                let by = if allow { AllowedBy::StandingAlways } else { AllowedBy::StandingNever };
                                activity::permission(paths, &held.tool, allow, by);
                                deciding = Some(decide(held.id, Verdict::from_allow(allow)));
                            } else if asks {
                                let mut shown = approval::details(&held);
                                let whole = shown.left_out == 0;
                                if !whole {
                                    shown.lines.insert(
                                        0,
                                        format!(
                                            "NOT SHOWN: {} characters; the call is too long",
                                            shown.left_out
                                        ),
                                    );
                                }
                                emit(Update::Chat(ChatEvent::Ask {
                                    id: held.id.clone(),
                                    text: approval::question(&name, &held),
                                    tool: approval::spoken_tool(&held.tool),
                                    to: approval::destination(&paths.symbiont(), &held.tool),
                                    title: None,
                                    line: None,
                                    offer: (!approval::may_stand(&held)).then(|| vec!["once", "no", "never"]),
                                    details: shown.lines,
                                }));
                                if let Some(link) = voice.as_mut() {
                                    link.ask(&approval::spoken_question(&held));
                                }
                                presence.touch();
                                asking = Some(Asking {
                                    held,
                                    until: presence.ticks() + ask_ticks,
                                });
                            } else {
                                emit(Update::Chat(ChatEvent::Note {
                                    text: format!(
                                        "{name} wanted to use {}; turned down because \
                                         permissions are locked",
                                        held.tool
                                    ),
                                }));
                                activity::permission(paths, &held.tool, false, AllowedBy::Preset("locked".to_string()));
                                deciding = Some(decide(held.id, Verdict::Locked));
                            }
                        }
                    }
                    Err(e) => {
                        if !gate_trouble_shown {
                            gate_trouble_shown = true;
                            emit(Update::Chat(ChatEvent::Note {
                                text: format!("tools that ask first will be turned down: {e}"),
                            }));
                        }
                        // Look again less often while the runtime API is unhappy.
                        next_poll = presence.ticks() + 5 * HELD_POLL_TICKS;
                    }
                }
            }
            (id, allow, result) = settled(&mut deciding) => {
                deciding = None;
                let text = match (allow, result) {
                    (true, Ok(())) => "allowed".to_string(),
                    (false, Ok(())) => "turned down".to_string(),
                    (_, Err(e)) => alwaysbot_brain::approvals::late_answer(&e),
                };
                let _ = id;
                emit(Update::Chat(ChatEvent::Note { text }));
            }
            result = finished(&mut turn) => {
                turn = None;
                refused.clear();
                if let Some(held) = asking.take().map(|a| a.held) {
                    // The reply came without the call; the question is moot.
                    if let Some(link) = voice.as_mut() {
                        link.stop_asking();
                    }
                    emit(Update::Chat(ChatEvent::Asked { id: held.id }));
                }
                // Show whatever the reply still had in flight first.
                while let Ok(event) = events.try_recv() {
                    for event in reminding::from_model(event, paths, &mut store) {
                        streaming.deliver(&name, &mut presence, &mut voice, &event, &mut emit);
                    }
                }
                streaming = Streaming::default();
                if let Some(link) = voice.as_mut() {
                    link.reply_done(result.is_ok(), spoken_turn);
                }
                let was_spoken = std::mem::take(&mut spoken_turn);
                presence.finished(result.is_ok());
                match result {
                    Ok(origin) => {
                        exchanges += 1;
                        if let Some(page) = origin.as_ref().and_then(|o| o.page.clone()) {
                            emit(Update::Chat(ChatEvent::SheetSource {
                                label: page.label,
                                url: page.url,
                            }));
                        }
                        if let Some(origin) = origin {
                            emit(Update::Chat(ChatEvent::Answered {
                                by: origin.label(),
                                away: origin.left_this_computer(),
                            }));
                        }
                    }
                    Err(e) => {
                        let text = could_not_answer(&name, &e);
                        emit(Update::Chat(ChatEvent::Failed { text: text.clone() }));
                        emit(Update::Chat(ChatEvent::Note { text }));
                    }
                }
                emit(Update::Chat(ChatEvent::Done));
                let away = presence.ticks().saturating_sub(last_touch) >= AWAY_TICKS;
                if away && !was_spoken {
                    next_reply_envelope += 1;
                    let envelope = Envelope {
                        id: format!("reply-{next_reply_envelope}"),
                        carried: Carried::Reply,
                    };
                    // One reply envelope at a time; the newest says it.
                    carried.retain(|e| {
                        let keep = e.carried != Carried::Reply;
                        if !keep {
                            emit(Update::Chat(ChatEvent::Opened {
                                id: e.id.clone(),
                                what: e.kind().to_string(),
                            }));
                        }
                        keep
                    });
                    let quiet = quiet_now(dnd.is_some(), call.is_some(), text_only, &voice);
                    emit(Update::Chat(envelope.event(quiet)));
                    carried.push(envelope);
                }
            }
            input = voice_input(&mut voice) => {
                let Some(link) = voice.as_mut() else { continue };
                let utterance = link.feed(input);
                // Not on the frame that ends the recording: what was begun
                // waits for the recognized words.
                if config.voice.start_early && utterance.is_none() && hearing.is_none() {
                    let free = turn.is_none()
                        && asking.is_none()
                        && holding.is_none()
                        && peeks.pending.is_none();
                    let pause = link.pause();
                    // As `ask` will send it, or the start is for nothing.
                    let canvas = crate::canvas::is_open();
                    let made_ready = early.hear(
                        brain,
                        memory,
                        || {
                            let mut live = config.with_live_changes(&paths.config()).into_owned();
                            live.bot.info_sheet |= canvas;
                            live
                        },
                        Heard {
                            listening: free && link.listening() && link.asked(),
                            pausing: pause.on,
                            said: pause.said,
                            language: link.heard_language(),
                            before: said_so_far.as_deref(),
                            canvas,
                        },
                    );
                    if made_ready {
                        // The same model checks talk nobody asked for, so
                        // it needs no loading of its own.
                        checker_warmed = Some(std::time::Instant::now());
                    }
                }
                for event in link.take_check_events() {
                    use alwaysbot_audio::miccheck::CheckEvent;
                    match event {
                        CheckEvent::Level { level, mark, hearing } => {
                            // A change of whether the user is heard is
                            // shown at once; the bar at its own pace.
                            let changed = std::mem::replace(&mut mic_heard_talking, hearing) != hearing;
                            if mic_throttle.due(std::time::Instant::now()) || changed {
                                emit(Update::MicLevel(mictest::Level { level, mark, hearing }));
                            }
                        }
                        CheckEvent::Heard(samples) => {
                            emit(Update::MicLevel(mictest::Level::QUIET));
                            if mic_for != MicFor::Test {
                                emit(Update::MicHeard(for_wake(mic_for, &mut wake_takes, samples, paths, config)));
                            } else {
                                mic_hearing = Some(link.transcribe(samples));
                            }
                        }
                        CheckEvent::Nothing(advice) => {
                            emit(Update::MicLevel(mictest::Level::QUIET));
                            emit(Update::MicHeard(mictest::Outcome::Nothing { advice }));
                        }
                    }
                }
                if let Some(samples) = utterance {
                    alwaysbot_core::timing::begin(&format!(
                        "you stopped talking ({:.1} s of speech, then {:.1} s of silence waited for)",
                        samples.len() as f32 / alwaysbot_audio::SAMPLE_RATE as f32,
                        config.voice.silence_seconds
                    ));
                    if asking.is_some() && hearing.is_none() {
                        hearing = Some(link.transcribe(samples));
                    } else if turn.is_some() || hearing.is_some() {
                        // One reply at a time, however the question arrives.
                        link.not_understood();
                    } else {
                        // Heard without the wake word: maybe said to
                        // someone else. The rest of an unfinished part is
                        // checked together with it. An answer to an offer
                        // and yes or no to a question are not checked.
                        let check = (config.voice.check_follow_up
                            && !link.asked()
                            && holding.is_none()
                            && peeks.pending.is_none())
                        .then(|| {
                            FollowUpCheck::new(
                                follow_up_checker.as_ref(),
                                &name,
                                memory,
                                said_so_far.as_deref(),
                                &overheard,
                            )
                        });
                        {
                            // Load the model while the reply is worked out
                            // and said, so the follow-up check is quick.
                            if let Some(checker) = follow_up_checker.as_ref() {
                                let now = std::time::Instant::now();
                                if checker_warmed.is_none_or(|at| now - at > CHECKER_WARM_AGAIN) {
                                    checker_warmed = Some(now);
                                    let checker = checker.clone();
                                    tokio::spawn(async move {
                                        if let Err(e) = checker.warm().await {
                                            if std::env::var_os("ALWAYSBOT_VOICE_DEBUG").is_some() {
                                                eprintln!("follow-up check: could not load {}: {e}", checker.model());
                                            }
                                        }
                                    });
                                }
                            }
                        }
                        hearing = Some(checked_hearing(link.transcribe(samples), check));
                    }
                }
            }
            _ = early.work() => {}
            heard = understood(&mut hearing) => {
                hearing = None;
                if overheard.swap(false, std::sync::atomic::Ordering::Relaxed) {
                    // Talk in the room, maybe a call: until it is over, only
                    // the bot's name starts listening.
                    if let Some(link) = voice.as_mut() {
                        link.pause_follow_up(OVERHEARD_PAUSE);
                    }
                    unasked_run = 0;
                }
                let begun = early.take();
                alwaysbot_core::timing::mark(&match &heard {
                    Ok(text) => format!("speech recognized ({} characters)", text.chars().count()),
                    Err(_) => "speech recognition failed".to_string(),
                });
                if peeks.pending.is_some() && voice.is_some() {
                    let text = heard.unwrap_or_default();
                    let text = text.trim();
                    if !text.is_empty() {
                        emit(Update::Chat(ChatEvent::You { text: text.to_string() }));
                    }
                    match approval::heard_said(text) {
                        Some(said) => {
                            if approval::answer_said(text) == Some(Said::Always) {
                                emit(Update::Chat(ChatEvent::Note {
                                    text: approval::ALWAYS_BY_HAND.to_string(),
                                }));
                            }
                            if let Some(job) = peek_answer(
                                said, &mut peeks, &name, paths, config, &mut presence, &mut voice,
                                &mut emit,
                            ) {
                                presence.asked();
                                turn = Some(ask_peek(job));
                                spoken_turn = true;
                            }
                        }
                        None => {
                            if let Some(link) = voice.as_mut() {
                                link.not_understood();
                            }
                            emit(Update::Chat(ChatEvent::Note {
                                text: "answer yes or no; click a button or say the wake word first"
                                    .to_string(),
                            }));
                        }
                    }
                    continue;
                }
                let Some(link) = voice.as_mut() else { continue };
                if asking.is_some() {
                    let text = heard.unwrap_or_default();
                    let text = text.trim();
                    if !text.is_empty() {
                        emit(Update::Chat(ChatEvent::You { text: text.to_string() }));
                    }
                    match approval::heard_said(text) {
                        Some(said) if deciding.is_none() => {
                            if approval::answer_said(text) == Some(Said::Always) {
                                emit(Update::Chat(ChatEvent::Note {
                                    text: approval::ALWAYS_BY_HAND.to_string(),
                                }));
                            }
                            let held = asking.take().map(|a| a.held).expect("asking");
                            settle(paths, &held, said, &mut emit);
                            if !said.allows() {
                                refused.push(Refused::of(&held));
                            }
                            deciding = Some(decide(held.id, Verdict::from_allow(said.allows())));
                            // The talk is spoken now; the reply is said out loud.
                            spoken_turn = true;
                        }
                        _ => {
                            link.not_understood();
                            emit(Update::Chat(ChatEvent::Note {
                                text: "answer yes or no; click a button or say the wake word first"
                                    .to_string(),
                            }));
                        }
                    }
                    continue;
                }
                if desk.asking() {
                    let text = heard.as_deref().unwrap_or_default().to_string();
                    let scene = scene!();
                    let heard =
                        desk.heard(&text, &scene, &name, &mut presence, &mut voice, &mut emit);
                    if heard != crate::agent_calls::Heard::NotMine {
                        continue;
                    }
                }
                let Some(link) = voice.as_mut() else { continue };
                let heard = heard.map(|text| match said_so_far.take() {
                    // Heard without the wake word and the rest was not for
                    // the bot (or nothing came): the start is not either.
                    Some(_) if fragment_unasked && config.voice.check_follow_up && text.trim().is_empty() => {
                        String::new()
                    }
                    Some(before) => unfinished::joined(&before, &text),
                    None => text,
                });
                match heard {
                    // It sounds like the start of a thought ("What is..."):
                    // listen on for the rest instead of answering a piece.
                    Ok(text)
                        if unfinished::sounds_unfinished(&text)
                            // "Yes, please" to an offer is a whole answer.
                            && holding
                                .as_ref()
                                .is_none_or(|item| matches!(item.answer(&text), Action::Ask(_)))
                            && listened_on < MAX_LISTEN_ON
                            && turn.is_none()
                            && link.thinking() =>
                    {
                        listened_on += 1;
                        said_so_far = Some(text.trim().to_string());
                        fragment_unasked = !link.asked();
                        alwaysbot_core::timing::mark(&format!(
                            "sounds unfinished; listening up to {LISTEN_ON_SECONDS} s more"
                        ));
                        link.listen_on(LISTEN_ON_SECONDS);
                    }
                    Ok(text) if !text.trim().is_empty() && turn.is_none() && link.thinking() => {
                        listened_on = 0;
                        let text = text.trim().to_string();
                        // Said in the second language: the brain hears so.
                        let heard_in = link.heard_language();
                        if holding.is_none() && alwaysbot_core::addressed::told_off(&text) {
                            // It answered talk with someone else: a word of
                            // sorry, and only its name for a while.
                            home_talk = Default::default();
                            link.pause_follow_up(FOLLOW_UP_PAUSE);
                            emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                            let sorry = ReplyEvent::Sentence(
                                "Sorry, I'll wait for my name.".to_string(),
                            );
                            local_reply(&name, &mut presence, &mut voice, &[sorry], &mut emit);
                            continue;
                        }
                        // A yes or no to a question about the house comes
                        // before anything else it could mean.
                        if holding.is_none()
                            && home_talk.waits(chrono::Utc::now().timestamp())
                            && about_home(
                                &text,
                                &text,
                                paths,
                                &name,
                                &mut home_talk,
                                &mut answering,
                                &mut presence,
                                &mut voice,
                                &mut emit,
                            )
                        {
                            continue;
                        }
                        if holding.is_none()
                            && about_views(&text, &name, &mut presence, &mut voice, &mut emit)
                        {
                            continue;
                        }
                        if let Some(wish) =
                            crate::canvas::wanted(&text).filter(|_| holding.is_none())
                        {
                            if let Some((request, title)) = about_canvas(
                                wish, &text, &name, &mut presence, &mut voice, &mut emit,
                            ) {
                                let request = alwaysbot_core::languages::for_brain(
                                    request,
                                    heard_in.as_deref(),
                                    &config.voice,
                                );
                                presence.asked();
                                turn = Some(ask(request, text, Some(title), true, None));
                                spoken_turn = true;
                            }
                            continue;
                        }
                        if holding.is_none() && crate::brief::wanted(&text, &name) {
                            emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                            if briefing.is_none() {
                                briefing = Some(crate::brief::start(paths, config, true));
                            } else {
                                brief_asked = true;
                            }
                            continue;
                        }
                        if let Some(ask) = crate::agenda::wanted(&text).filter(|_| holding.is_none()) {
                            emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                            if answering.is_none() {
                                answering = Some(crate::agenda::start(paths, config, ask));
                            }
                            continue;
                        }
                        if holding.is_none()
                            && (about_music(
                                &text,
                                &text,
                                config,
                                &mut music_hush,
                                &name,
                                &mut presence,
                                &mut voice,
                                &mut emit,
                            ) || about_watches(
                                &text,
                                &text,
                                paths,
                                config,
                                &name,
                                &mut watch_asking,
                                &mut finding,
                                &mut presence,
                                &mut voice,
                                &mut emit,
                            ) || about_reminders(
                                &text,
                                &text,
                                paths,
                                &name,
                                &mut store,
                                &mut carried,
                                &mut presence,
                                &mut voice,
                                &mut emit,
                            ) || about_chores(
                                &text,
                                &text,
                                paths,
                                config,
                                memory,
                                &name,
                                &mut dnd,
                                &mut presence,
                                &mut voice,
                                &mut emit,
                            ) || about_home(
                                &text,
                                &text,
                                paths,
                                &name,
                                &mut home_talk,
                                &mut answering,
                                &mut presence,
                                &mut voice,
                                &mut emit,
                            ))
                        {
                            continue;
                        }
                        let peeked = holding
                            .is_none()
                            .then(|| peek::understand(&text, config, &peeks.board, std::time::Instant::now()))
                            .flatten();
                        if let Some(understood) = peeked {
                            emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                            let until = presence.ticks() + ask_ticks;
                            if let Some(job) = peek_start(
                                understood, true, &mut peeks, until, &name, paths, config,
                                &mut presence, &mut voice, &mut emit,
                            ) {
                                presence.asked();
                                turn = Some(ask_peek(job));
                                spoken_turn = true;
                            }
                            continue;
                        }
                        let (shown, sent) = match holding.take() {
                            Some(item) => match use_held(
                                &item,
                                item.answer(&text),
                                paths,
                                config,
                                memory,
                                &mut sheet_for,
                                &mut emit,
                            ) {
                                Some(request) => request,
                                None => continue,
                            },
                            None => (text.clone(), text),
                        };
                        let sent = alwaysbot_core::languages::for_brain(
                            sent,
                            heard_in.as_deref(),
                            &config.voice,
                        );
                        presence.asked();
                        emit(Update::Chat(ChatEvent::You {
                            text: shown.clone(),
                        }));
                        turn = Some(ask(sent, shown, sheet_for.take(), false, begun));
                        spoken_turn = true;
                        if let Some(link) = voice.as_mut() {
                            if link.asked() {
                                unasked_run = 0;
                            } else {
                                unasked_run += 1;
                                if unasked_run >= MAX_UNASKED_RUN {
                                    // Enough answers without its name in a
                                    // row: the next needs the wake word, so
                                    // a conversation cannot keep it going.
                                    link.skip_next_follow_up();
                                    unasked_run = 0;
                                }
                            }
                        }
                    }
                    Ok(_) => link.not_understood(),
                    Err(e) => {
                        link.not_understood();
                        emit(Update::Chat(ChatEvent::Note {
                            text: format!("could not understand that: {e}"),
                        }));
                    }
                }
            }
            heard = understood(&mut mic_hearing) => {
                mic_hearing = None;
                emit(Update::MicHeard(mictest::Outcome::from_result(
                    heard.map(|text| alwaysbot_audio::miccheck::Heard::Text(text.trim().to_string())),
                )));
            }
            report = alone_report(&mut mic_alone) => match report {
                Some(AloneCheck::Level(level)) => emit(Update::MicLevel(level)),
                Some(AloneCheck::Done(outcome)) => {
                    mic_alone = None;
                    mic_stop = None;
                    emit(Update::MicLevel(mictest::Level::QUIET));
                    emit(Update::MicHeard(outcome));
                }
                Some(AloneCheck::Recorded(samples)) => {
                    mic_alone = None;
                    mic_stop = None;
                    emit(Update::MicLevel(mictest::Level::QUIET));
                    let outcome = if mic_for != MicFor::Test {
                        for_wake(mic_for, &mut wake_takes, samples, paths, config)
                    } else {
                        mictest::Outcome::unrecognized(samples.len())
                    };
                    emit(Update::MicHeard(outcome));
                }
                None => {
                    mic_alone = None;
                    mic_stop = None;
                }
            },
            command = commands.recv() => {
                let from_menu = command == Some(Command::Private);
                let command = if from_menu {
                    Some(Command::Send("/private".to_string()))
                } else {
                    command
                };
                // `/stop` is the Stop button, whatever the bot is doing.
                let command = match command {
                    Some(Command::Send(text))
                        if commands::parse(&text) == Some(commands::Command::Stop) =>
                    {
                        emit(Update::Chat(ChatEvent::You { text }));
                        let busy = turn.is_some()
                            || asking.is_some()
                            || holding.is_some()
                            || peeks.pending.is_some()
                            || voice.as_ref().is_some_and(|link| link.view().speaking);
                        if !busy {
                            emit(Update::Chat(ChatEvent::Note {
                                text: "there is nothing to stop".to_string(),
                            }));
                        }
                        Some(Command::Cancel)
                    }
                    command => command,
                };
                if !matches!(
                    command,
                    None | Some(Command::Refresh | Command::Reload | Command::Call(_) | Command::Media(_) | Command::Notified(_) | Command::Brief { asked: false } | Command::Watched(_) | Command::Home(_) | Command::AgentCall(_) | Command::Quit)
                ) {
                    last_touch = presence.ticks();
                }
                match command {
                None | Some(Command::Quit) => break,
                // Made into `/private` above.
                Some(Command::Private) => {}
                Some(Command::PreviewVoice(audio)) => {
                    let refused = match voice.as_mut() {
                        _ if text_only => Some("Text-only chat is on, so nothing is said out loud."),
                        None => Some("Voice is not running. Check the Voice tab for what is missing."),
                        Some(link) => link.play_sample(audio).err(),
                    };
                    emit(Update::VoicePreview(refused.map(str::to_string)));
                }
                Some(command @ (Command::MicTest(true) | Command::WakeRecord { .. } | Command::WakeTry)) => {
                    mic_for = match command {
                        Command::WakeRecord { .. } => MicFor::WakeTake,
                        Command::WakeTry => MicFor::WakeTry,
                        _ => MicFor::Test,
                    };
                    if matches!(command, Command::WakeRecord { first: true }) {
                        wake_takes.clear();
                    }
                    // A test that still runs is replaced.
                    if let Some(stop) = mic_stop.take() {
                        stop.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    mic_alone = None;
                    if let Some(hearing) = mic_hearing.take() {
                        hearing.abort();
                    }
                    match voice.as_mut() {
                        // The face's own microphone stream: a second one
                        // can be refused by the sound system.
                        Some(link) => {
                            link.start_mic_check(mictest::WAIT_SECONDS);
                            if let Some(trouble) = link.take_mic_trouble() {
                                link.stop_mic_check();
                                emit(Update::MicHeard(mictest::Outcome::Failed { error: trouble }));
                            }
                        }
                        None => {
                            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                            mic_alone =
                                Some(check_alone(paths, config, stop.clone(), mic_for == MicFor::Test));
                            mic_stop = Some(stop);
                        }
                    }
                }
                Some(Command::MicTest(false)) => {
                    emit(Update::MicLevel(mictest::Level::QUIET));
                    // Stop means "I am done": what was said so far is
                    // recognized. A test with its own stream does the same
                    // on its thread and reports as usual.
                    if let Some(stop) = mic_stop.as_ref() {
                        stop.store(true, std::sync::atomic::Ordering::SeqCst);
                        continue;
                    }
                    if mic_hearing.is_some() {
                        // Already recognizing what was said.
                        continue;
                    }
                    match voice.as_mut().and_then(VoiceLink::stop_mic_check) {
                        Some(Ok(samples)) if mic_for != MicFor::Test => {
                            emit(Update::MicHeard(for_wake(mic_for, &mut wake_takes, samples, paths, config)));
                        }
                        Some(Ok(samples)) => {
                            if let Some(link) = voice.as_ref() {
                                mic_hearing = Some(link.transcribe(samples));
                            }
                        }
                        Some(Err(advice)) => {
                            emit(Update::MicHeard(mictest::Outcome::Nothing { advice }));
                        }
                        None => emit(Update::MicHeard(mictest::Outcome::Nothing {
                            advice: "The test was not running.".to_string(),
                        })),
                    }
                }
                Some(Command::Reload) => {
                    ended = Ended::Reload;
                    break;
                }
                Some(Command::WakeFinish) => {
                    let outcome = train_wake(paths, config, &wake_takes);
                    let saved = matches!(outcome, mictest::Outcome::WakeSaved { .. });
                    emit(Update::MicHeard(outcome));
                    if saved {
                        // Start over so the new wake word listens at once.
                        wake_takes.clear();
                        ended = Ended::Reload;
                        break;
                    }
                }
                Some(Command::Brief { asked }) => {
                    if briefing.is_none() {
                        briefing = Some(crate::brief::start(paths, config, asked));
                    } else if asked {
                        brief_asked = true;
                    }
                }
                Some(Command::Around) => {}
                Some(Command::AgentCall(incoming)) => {
                    let answering = turn.is_some().then_some(config.brain.kind);
                    desk.arrive(incoming, answering, paths, config);
                }
                Some(Command::AnswerAgent { id, text }) => {
                    presence.touch();
                    if !desk.answered(&id, text.as_deref(), &mut voice, &mut emit) {
                        // It was withdrawn or put away meanwhile.
                        emit(Update::Chat(ChatEvent::Asked { id }));
                        emit(Update::Chat(ChatEvent::Note {
                            text: "that question is not open any more".to_string(),
                        }));
                    }
                }
                Some(Command::Watched(looked)) => {
                    for why in looked.failing {
                        emit(Update::Chat(ChatEvent::Note { text: why }));
                    }
                    let busy = peek::busy(
                        dnd.is_some(),
                        call.is_some(),
                        voice.as_ref().is_some_and(VoiceLink::muted_by_user),
                    );
                    let quiet = quiet_now(dnd.is_some(), call.is_some(), text_only, &voice);
                    let mut said = false;
                    let stamp = chrono::Utc::now().timestamp_millis();
                    for (n, alert) in looked.alerts.into_iter().enumerate() {
                        let id = format!("watch-{}-{stamp}-{n}", alert.watch);
                        // Said out loud only when asked for, nothing keeps
                        // the bot quiet and no reply is running.
                        if alert.out_loud && !quiet && !busy && turn.is_none() && !said {
                            said = true;
                            local_reply(&name, &mut presence, &mut voice, &[ReplyEvent::Sentence(alert.spoken.clone())], &mut emit);
                        }
                        let envelope = Envelope {
                            id,
                            carried: Carried::Watch(alert),
                        };
                        emit(Update::Chat(envelope.event(quiet)));
                        carried.push(envelope);
                    }
                }
                Some(Command::AskHome(device, act)) => {
                    let now = chrono::Utc::now().timestamp();
                    let question = home_talk.ask(device, act, now);
                    local_reply(
                        &name,
                        &mut presence,
                        &mut voice,
                        &[ReplyEvent::Sentence(question)],
                        &mut emit,
                    );
                }
                Some(Command::Home(crate::home::Noticed::Cold(cold))) => cold_room = cold,
                Some(Command::Home(crate::home::Noticed::Doorbell)) => {
                    emit(Update::Chat(ChatEvent::Noticed));
                    let busy = peek::busy(
                        dnd.is_some(),
                        call.is_some(),
                        voice.as_ref().is_some_and(VoiceLink::muted_by_user),
                    );
                    if turn.is_none() && !busy {
                        let said = ReplyEvent::Sentence("Someone's at the door.".to_string());
                        local_reply(&name, &mut presence, &mut voice, &[said], &mut emit);
                    } else {
                        let at = alwaysbot_core::hours::time(&chrono::Local::now());
                        emit(Update::Chat(ChatEvent::Note {
                            text: format!("the doorbell rang at {at}"),
                        }));
                    }
                }
                Some(Command::Home(crate::home::Noticed::LaundryDone)) => {
                    // One at a time; a second load replaces the first.
                    carried.retain(|e| {
                        let keep = !matches!(e.carried, Carried::Laundry(_));
                        if !keep {
                            emit(Update::Chat(ChatEvent::Opened {
                                id: e.id.clone(),
                                what: e.kind().to_string(),
                            }));
                        }
                        keep
                    });
                    let quiet = quiet_now(dnd.is_some(), call.is_some(), text_only, &voice);
                    let envelope = Envelope {
                        id: format!("laundry-{}", chrono::Utc::now().timestamp_millis()),
                        carried: Carried::Laundry(alwaysbot_core::hours::time(
                            &chrono::Local::now(),
                        )),
                    };
                    emit(Update::Chat(envelope.event(quiet)));
                    carried.push(envelope);
                }
                Some(Command::UpdateOut { version, page }) => {
                    let id = format!("update-{version}");
                    if !carried.iter().any(|e| e.id == id) {
                        let envelope = Envelope {
                            id,
                            carried: Carried::Update { version, page },
                        };
                        // A calm notice: never a sound.
                        emit(Update::Chat(envelope.event(true)));
                        carried.push(envelope);
                    }
                }
                Some(Command::Refresh) => {
                    shown = None;
                    if turn.is_none() && hearing.is_none() {
                        show_hint(paths, hint.take(), &mut emit);
                    }
                    for envelope in &carried {
                        emit(Update::Chat(envelope.event(true)));
                    }
                    desk.refresh(&mut emit);
                }
                Some(Command::Touch) => {
                    presence.touch();
                    if let Some(link) = voice.as_mut() {
                        link.nudge();
                    }
                }
                Some(Command::Composing(on)) => {
                    presence.touch();
                    if let Some(link) = voice.as_mut() {
                        link.nudge();
                    }
                    presence.set_composing(on);
                }
                Some(Command::ToggleDnd) => {
                    if let Err(e) = dnd::toggle(&paths.dnd()) {
                        emit(Update::Chat(ChatEvent::Note {
                            text: format!("do not disturb could not be changed: {e}"),
                        }));
                    }
                    dnd = dnd_reason(paths, config);
                    presence.set_dnd(dnd.is_some());
                    if let Some(link) = voice.as_mut() {
                        link.set_dnd(dnd.is_some());
                    }
                }
                Some(Command::Dnd(on)) => {
                    let switch = if on {
                        dnd::DndSwitch::on(None)
                    } else {
                        dnd::DndSwitch::off()
                    };
                    if let Err(e) = switch.save(&paths.dnd()) {
                        emit(Update::Chat(ChatEvent::Note {
                            text: format!("do not disturb could not be changed: {e}"),
                        }));
                    }
                    dnd = dnd_reason(paths, config);
                    presence.set_dnd(dnd.is_some());
                    if let Some(link) = voice.as_mut() {
                        link.set_dnd(dnd.is_some());
                    }
                }
                Some(Command::Poke) => {
                    presence.touch();
                    match carried.last().map(|envelope| envelope.id.clone()) {
                        Some(id) if turn.is_none() => {
                            open_envelope(
                                &id,
                                paths,
                                &name,
                                &mut store,
                                &mut carried,
                                &mut presence,
                                &mut voice,
                                &mut emit,
                            );
                        }
                        None if turn.is_none() && !desk.asking() && {
                            let scene = scene!();
                            desk.open(None, &scene, &name, &mut presence, &mut voice, &mut emit)
                        } => {}
                        // The click opened the chat, which says beside the
                        // name what the bot is doing: no line for it.
                        _ => {}
                    }
                }
                Some(Command::Media(playing)) => {
                    media = playing;
                    on_media(config, media, &mut voice);
                }
                Some(Command::Call(who)) => {
                    if who.is_some() {
                        said_so_far = None;
                    }
                    on_call(who, &mut call, &mut voice, &mut emit);
                }
                Some(Command::Talk)
                    if turn.is_none()
                        && carried.iter().any(|e| matches!(e.carried, Carried::Reminder(_))) =>
                {
                    presence.touch();
                    let id = carried
                        .iter()
                        .find(|e| matches!(e.carried, Carried::Reminder(_)))
                        .map(|e| e.id.clone())
                        .expect("a reminder");
                    open_envelope(
                        &id,
                        paths,
                        &name,
                        &mut store,
                        &mut carried,
                        &mut presence,
                        &mut voice,
                        &mut emit,
                    );
                }
                Some(Command::Talk) => match voice.as_mut() {
                    Some(_) if call.is_some() => {
                        presence.touch();
                        emit(Update::Chat(ChatEvent::Note {
                            text: "muted while you're on a call; type instead, or turn off \
                                   \"Mute while I'm on a call\" in the settings"
                                .to_string(),
                        }));
                    }
                    Some(link) => {
                        presence.touch();
                        link.push_to_talk();
                    }
                    None => emit(Update::Chat(ChatEvent::Note {
                        text: no_voice(text_only).to_string(),
                    })),
                },
                Some(Command::ToggleMute) => match voice.as_mut() {
                    Some(link) => {
                        let muted = link.toggle_mute();
                        if !muted && call.is_some() {
                            emit(Update::Chat(ChatEvent::Note {
                                text: "still muted while you're on a call; I'll listen \
                                       again when it ends"
                                    .to_string(),
                            }));
                        }
                    }
                    None => emit(Update::Chat(ChatEvent::Note {
                        text: no_voice(text_only).to_string(),
                    })),
                },
                Some(Command::TextOnly(wanted)) => {
                    let on = wanted.unwrap_or(!text_only);
                    if switch_text_only(paths, config, on, &mut text_only, &mut emit) {
                        if on {
                            if let Some(mut link) = voice.take() {
                                // Dropping the link closes the microphone
                                // and the speakers.
                                link.hush();
                            }
                            hearing = None;
                            spoken_turn = false;
                            voice_back = false;
                        } else {
                            voice_back = true;
                        }
                    }
                }
                Some(Command::Answer { id, allow, always })
                    if peeks.pending.as_ref().is_some_and(|p| p.id == id) =>
                {
                    if let Some(link) = voice.as_mut().filter(|link| link.listening()) {
                        link.hush();
                    }
                    if let Some(job) = peek_answer(
                        Said::new(allow, always),
                        &mut peeks,
                        &name,
                        paths,
                        config,
                        &mut presence,
                        &mut voice,
                        &mut emit,
                    ) {
                        if turn.is_none() {
                            presence.asked();
                            turn = Some(ask_peek(job));
                        }
                    }
                }
                Some(Command::Answer { id, allow, always })
                    if {
                        let scene = scene!();
                        let said = Said::new(allow, always);
                        desk.permitted(
                            &id, said, &scene, &name, &mut presence, &mut voice, &mut emit,
                        )
                    } => {}
                Some(Command::Answer { id, allow, always }) => {
                    let matches = asking.as_ref().is_some_and(|a| a.held.id == id);
                    if matches && deciding.is_none() {
                        let held = asking.take().map(|a| a.held).expect("asking");
                        if let Some(link) = voice.as_mut() {
                            link.stop_asking();
                            if link.listening() {
                                link.hush();
                            }
                        }
                        let said = Said::new(allow, always);
                        settle(paths, &held, said, &mut emit);
                        if !allow {
                            refused.push(Refused::of(&held));
                        }
                        deciding = Some(decide(held.id, Verdict::from_allow(allow)));
                    }
                }
                Some(Command::Cancel) => {
                    said_so_far = None;
                    if let Some(pending) = peeks.pending.take() {
                        emit(Update::Chat(ChatEvent::Asked { id: pending.id }));
                    }
                    if holding.take().is_some() {
                        emit(Update::Chat(ChatEvent::LetGo));
                    }
                    listened_on = 0;
                    if let Some(held) = asking.take().map(|a| a.held) {
                        emit(Update::Chat(ChatEvent::Asked { id: held.id.clone() }));
                        activity::permission(paths, &held.tool, false, AllowedBy::YouSaidNo);
                        if deciding.is_none() {
                            deciding = Some(decide(held.id, Verdict::No));
                        }
                    }
                    if turn.is_none() {
                        // Nothing to wait for; stop talking or listening.
                        if let Some(link) = voice.as_mut() {
                            link.hush();
                        }
                    }
                    if turn.take().is_some() {
                        refused.clear();
                        while events.try_recv().is_ok() {}
                        if let Some(link) = voice.as_mut() {
                            link.reply_done(false, spoken_turn);
                        }
                        spoken_turn = false;
                        presence.cancelled();
                        emit(Update::Chat(ChatEvent::Note { text: "stopped".to_string() }));
                        // What it wrote so far stays, and so does where the
                        // words went.
                        let reach = brain.reach();
                        emit(Update::Chat(ChatEvent::Answered {
                            by: format!("{} · {}", reach.label(), brain.name()),
                            away: reach != alwaysbot_core::reach::Reach::ThisComputer,
                        }));
                        emit(Update::Chat(ChatEvent::Done));
                    }
                }
                Some(Command::Send(text)) if peeks.pending.is_some() => {
                    let text = text.trim().to_string();
                    if text.is_empty() {
                        continue;
                    }
                    emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                    match approval::answer_said(&text) {
                        Some(said) => {
                            if let Some(link) = voice.as_mut().filter(|link| link.listening()) {
                                link.hush();
                            }
                            if let Some(job) = peek_answer(
                                said, &mut peeks, &name, paths, config, &mut presence, &mut voice,
                                &mut emit,
                            ) {
                                if turn.is_none() {
                                    presence.asked();
                                    turn = Some(ask_peek(job));
                                }
                            }
                        }
                        None => emit(Update::Chat(ChatEvent::Note {
                            text: "answer yes or no first".to_string(),
                        })),
                    }
                }
                Some(Command::Send(text)) if asking.is_some() => {
                    let text = text.trim().to_string();
                    if text.is_empty() {
                        continue;
                    }
                    emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                    match approval::answer_said(&text) {
                        Some(said) if deciding.is_none() => {
                            let held = asking.take().map(|a| a.held).expect("asking");
                            if let Some(link) = voice.as_mut() {
                                link.stop_asking();
                                if link.listening() {
                                    link.hush();
                                }
                            }
                            settle(paths, &held, said, &mut emit);
                            if !said.allows() {
                                refused.push(Refused::of(&held));
                            }
                            deciding = Some(decide(held.id, Verdict::from_allow(said.allows())));
                        }
                        _ => emit(Update::Chat(ChatEvent::Note {
                            text: "answer yes or no first".to_string(),
                        })),
                    }
                }
                Some(Command::Send(text)) => {
                    said_so_far = None;
                    listened_on = 0;
                    let text = text.trim().to_string();
                    // One reply at a time.
                    if text.is_empty() || turn.is_some() {
                        continue;
                    }
                    if let Some(link) = voice.as_mut().filter(|link| link.listening()) {
                        // A typed message takes over from listening.
                        link.hush();
                    }
                    presence.touch();
                    presence.set_composing(false);
                    let command = commands::parse(&text);
                    if command == Some(commands::Command::TextOnly) {
                        // Answered here: the brain has no say over the
                        // microphone.
                        emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                        let on = !text_only;
                        if switch_text_only(paths, config, on, &mut text_only, &mut emit) {
                            if on {
                                if let Some(mut link) = voice.take() {
                                    link.hush();
                                }
                                hearing = None;
                                voice_back = false;
                            } else {
                                voice_back = true;
                            }
                        }
                        emit(Update::Chat(ChatEvent::Done));
                        continue;
                    }
                    match &command {
                        Some(commands::Command::Mute) => {
                            emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                            let note = match voice.as_mut() {
                                Some(link) => {
                                    let muted = link.toggle_mute();
                                    match (muted, call.is_some()) {
                                        (true, _) => "microphone off; /mute turns it back on",
                                        (false, true) => {
                                            "still muted while you're on a call; I'll listen \
                                             again when it ends"
                                        }
                                        (false, false) => "microphone on",
                                    }
                                }
                                None => no_voice(text_only),
                            };
                            emit(Update::Chat(ChatEvent::Note {
                                text: note.to_string(),
                            }));
                            emit(Update::Chat(ChatEvent::Done));
                            continue;
                        }
                        Some(commands::Command::Pet | commands::Command::Settings) => {
                            emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                            emit(if command == Some(commands::Command::Pet) {
                                Update::PetMode
                            } else {
                                Update::Settings
                            });
                            emit(Update::Chat(ChatEvent::Done));
                            continue;
                        }
                        Some(commands::Command::Quit) => {
                            emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                            emit(Update::Quit);
                            emit(Update::Chat(ChatEvent::Done));
                            continue;
                        }
                        Some(asked @ (commands::Command::Brain(_) | commands::Command::Name(_))) => {
                            emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                            let Some(mut change) =
                                alwaysbot_brain::switching::change(paths, asked).await
                            else {
                                continue;
                            };
                            if change.changed && matches!(asked, commands::Command::Name(_)) {
                                // The start with the new name says what wakes
                                // it (`voicehint::renamed`).
                                change.events.retain(|e| !matches!(e, ReplyEvent::Shown(_)));
                                if let Ok(fresh) = Config::load(&paths.config()) {
                                    emit(Update::Renamed(fresh.bot.name));
                                }
                            }
                            presence.asked();
                            local_reply(&name, &mut presence, &mut voice, &change.events, &mut emit);
                            start_over |= change.changed;
                            continue;
                        }
                        Some(commands::Command::Character(wanted)) => {
                            emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                            let (line, chosen) = commands::character(paths, wanted.as_deref());
                            let mut parser = alwaysbot_core::reply::ReplyParser::new();
                            let events: Vec<ReplyEvent> =
                                parser.push(&line).into_iter().chain(parser.finish()).collect();
                            presence.asked();
                            local_reply(&name, &mut presence, &mut voice, &events, &mut emit);
                            if let Some(id) = chosen {
                                emit(Update::Character(id));
                            }
                            continue;
                        }
                        _ => {}
                    }
                    // `/dnd` and `/reminders` are answered as the same
                    // request in words is.
                    let meant = command
                        .as_ref()
                        .and_then(|command| commands::as_words(command, dnd.is_some()));
                    presence.asked();
                    if command == Some(commands::Command::Clear) {
                        emit(Update::Chat(ChatEvent::Clear));
                    }
                    if holding.is_none()
                        && command.is_none()
                        && home_talk.waits(chrono::Utc::now().timestamp())
                        && about_home(
                            &text,
                            &text,
                            paths,
                            &name,
                            &mut home_talk,
                            &mut answering,
                            &mut presence,
                            &mut voice,
                            &mut emit,
                        )
                    {
                        continue;
                    }
                    if holding.is_none()
                        && about_views(&text, &name, &mut presence, &mut voice, &mut emit)
                    {
                        continue;
                    }
                    let wish = match &command {
                        Some(commands::Command::Canvas) => {
                            Some(alwaysbot_core::canvas::ask::Ask::Open)
                        }
                        Some(_) => None,
                        None => crate::canvas::wanted(&text).filter(|_| holding.is_none()),
                    };
                    if let Some(wish) = wish {
                        if let Some((request, title)) =
                            about_canvas(wish, &text, &name, &mut presence, &mut voice, &mut emit)
                        {
                            turn = Some(ask(request, text, Some(title), true, None));
                        }
                        continue;
                    }
                    if holding.is_none()
                        && (command == Some(commands::Command::Brief)
                            || (command.is_none() && crate::brief::wanted(&text, &name)))
                    {
                        emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                        if briefing.is_none() {
                            briefing = Some(crate::brief::start(paths, config, true));
                        } else {
                            brief_asked = true;
                        }
                        continue;
                    }
                    if let Some(ask) = crate::agenda::wanted(&text)
                        .filter(|_| holding.is_none() && command.is_none())
                    {
                        emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                        if answering.is_none() {
                            answering = Some(crate::agenda::start(paths, config, ask));
                        }
                        continue;
                    }
                    let words = meant.as_deref().unwrap_or(&text);
                    if (command.is_none() || meant.is_some())
                        && holding.is_none()
                        && (about_music(
                            words,
                            &text,
                            config,
                            &mut music_hush,
                            &name,
                            &mut presence,
                            &mut voice,
                            &mut emit,
                        ) || about_watches(
                            words,
                            &text,
                            paths,
                            config,
                            &name,
                            &mut watch_asking,
                            &mut finding,
                            &mut presence,
                            &mut voice,
                            &mut emit,
                        ) || about_reminders(
                            words,
                            &text,
                            paths,
                            &name,
                            &mut store,
                            &mut carried,
                            &mut presence,
                            &mut voice,
                            &mut emit,
                        ) || about_chores(
                            words,
                            &text,
                            paths,
                            config,
                            memory,
                            &name,
                            &mut dnd,
                            &mut presence,
                            &mut voice,
                            &mut emit,
                        ) || about_home(
                            words,
                            &text,
                            paths,
                            &name,
                            &mut home_talk,
                            &mut answering,
                            &mut presence,
                            &mut voice,
                            &mut emit,
                        ))
                    {
                        continue;
                    }
                    let peeked = if command == Some(commands::Command::Screen) {
                        Some(screen_asked(config))
                    } else {
                        (command.is_none() && holding.is_none())
                            .then(|| {
                                peek::understand(&text, config, &peeks.board, std::time::Instant::now())
                            })
                            .flatten()
                    };
                    if let Some(understood) = peeked {
                        emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                        let until = presence.ticks() + ask_ticks;
                        if let Some(job) = peek_start(
                            understood, false, &mut peeks, until, &name, paths, config,
                            &mut presence, &mut voice, &mut emit,
                        ) {
                            turn = Some(ask_peek(job));
                        }
                        continue;
                    }
                    let (shown, sent) = match holding.take().filter(|_| command.is_none()) {
                        Some(item) => match use_held(
                            &item,
                            item.answer(&text),
                            paths,
                            config,
                            memory,
                            &mut sheet_for,
                            &mut emit,
                        ) {
                            Some(request) => request,
                            None => continue,
                        },
                        None => (text.clone(), text),
                    };
                    if !from_menu {
                        emit(Update::Chat(ChatEvent::You {
                            text: shown.clone(),
                        }));
                    }
                    turn = Some(ask(sent, shown, sheet_for.take(), false, None));
                }
                Some(Command::Catch(item)) => {
                    presence.touch();
                    if let Some(link) = voice.as_mut() {
                        link.nudge();
                    }
                    catch(&item, paths, config, &mut voice, &mut emit);
                    holding = Some(item);
                }
                Some(Command::LetGo) => {
                    if holding.take().is_some() {
                        emit(Update::Chat(ChatEvent::LetGo));
                    }
                }
                Some(Command::AskAbout(item, question)) => {
                    if turn.is_some() {
                        continue;
                    }
                    presence.touch();
                    let asked = Action::Ask(question);
                    if let Some((shown, sent)) =
                        use_held(&item, asked, paths, config, memory, &mut sheet_for, &mut emit)
                    {
                        presence.asked();
                        emit(Update::Chat(ChatEvent::You {
                            text: shown.clone(),
                        }));
                        turn = Some(ask(sent, shown, None, false, None));
                    }
                }
                Some(Command::Choose(id)) => {
                    let Some(action) = handed::Action::from_id(&id) else {
                        continue;
                    };
                    if turn.is_some() {
                        continue;
                    }
                    let Some(item) = holding.take() else {
                        continue;
                    };
                    presence.touch();
                    if let Some((shown, sent)) =
                        use_held(&item, action, paths, config, memory, &mut sheet_for, &mut emit)
                    {
                        presence.asked();
                        emit(Update::Chat(ChatEvent::You {
                            text: shown.clone(),
                        }));
                        turn = Some(ask(sent, shown, sheet_for.take(), false, None));
                    }
                }
                Some(Command::Press(action)) => {
                    if turn.is_some() || peeks.pending.is_some() || asking.is_some() {
                        emit(Update::Chat(ChatEvent::Note {
                            text: "one thing at a time: press that button again in a moment"
                                .to_string(),
                        }));
                        continue;
                    }
                    presence.touch();
                    let until = presence.ticks() + ask_ticks;
                    let understood = Understood::Wanted(Wanted::Press(action));
                    if let Some(job) = peek_start(
                        understood, false, &mut peeks, until, &name, paths, config,
                        &mut presence, &mut voice, &mut emit,
                    ) {
                        presence.asked();
                        turn = Some(ask_peek(job));
                    }
                }
                Some(Command::AskScreen) => {
                    if turn.is_some() || peeks.pending.is_some() || asking.is_some() {
                        continue;
                    }
                    presence.touch();
                    let understood = screen_asked(config);
                    let until = presence.ticks() + ask_ticks;
                    if let Some(job) = peek_start(
                        understood, false, &mut peeks, until, &name, paths, config,
                        &mut presence, &mut voice, &mut emit,
                    ) {
                        presence.asked();
                        turn = Some(ask_peek(job));
                    }
                }
                Some(Command::Notified(notice)) => {
                    let busy = peek::busy(
                        dnd.is_some(),
                        call.is_some(),
                        voice.as_ref().is_some_and(VoiceLink::muted_by_user),
                    );
                    on_notice(Ok(notice), busy, &mut peeks, config, &mut notice_watcher, &mut emit);
                }
                Some(Command::Open(id)) => {
                    let scene = scene!();
                    if turn.is_none()
                        && !desk.open(
                            Some(&id), &scene, &name, &mut presence, &mut voice, &mut emit,
                        )
                    {
                        open_envelope(
                            &id,
                            paths,
                            &name,
                            &mut store,
                            &mut carried,
                            &mut presence,
                            &mut voice,
                            &mut emit,
                        );
                    }
                }
                }
            }
        }
    }

    desk.restarted(presence.ticks());
    if let Some(held) = asking.take().map(|a| a.held) {
        // Closing down is no answer, and no answer is no.
        if let Some(gate) = gate {
            let _ = gate.decide(&held.id, false).await;
        }
    }
    drop(call_watcher);
    drop(media_watcher);
    drop(notice_watcher);
    drop(polling);
    drop(deciding);
    drop(turn);
    let config = config.with_live_changes(&paths.config());
    let saving = exchanges >= 2 && !memory.private().unwrap_or(true);
    if saving {
        // A slow local model can take a minute over it; say why the bot
        // has not gone yet.
        emit(Update::Chat(ChatEvent::Note {
            text: "saving this conversation first…".to_string(),
        }));
    }
    let saved = summarise_session(brain, memory, &config, session, exchanges).await;
    if let Err(e) = &saved {
        eprintln!("The session summary could not be saved: {e}");
    }
    if saving && ended != Ended::Quit {
        emit(Update::Chat(ChatEvent::Note {
            text: if saved.is_ok() {
                "saved, go on"
            } else {
                "it could not be saved this time; go on"
            }
            .to_string(),
        }));
    }
    ended
}

/// Shows the notes that were not shown at the last start and remembers
/// these as the ones shown.
/// How long after the engine starts a voice hint waits for the page to
/// ask for the face before it is shown anyway.
const HINT_AFTER_TICKS: u64 = 3 * TICKS_PER_SECOND;

/// A word about the voice going or coming back waits this long after the
/// engine starts, so a voice hint shown at start is read first ...
const VOICE_NEWS_AFTER_TICKS: u64 = 8 * TICKS_PER_SECOND;
/// ... and this long after the last reply, recording or speech.
const VOICE_NEWS_QUIET_TICKS: u64 = 4 * TICKS_PER_SECOND;

/// How often the jobs in the background are looked at.
const JOBS_TICKS: u64 = 2 * TICKS_PER_SECOND;

/// A call from a coding agent waits this long after the bot was last busy.
const AGENT_QUIET_TICKS: u64 = 2 * TICKS_PER_SECOND;

/// Shows a one-time voice hint in the bubble and the chat, never spoken,
/// and remembers that it was shown.
fn show_hint(
    paths: &Paths,
    hint: Option<crate::voicehint::VoiceHint>,
    emit: &mut impl FnMut(Update),
) {
    let Some(hint) = hint else { return };
    emit(Update::Chat(ChatEvent::Shown { text: hint.text }));
    emit(Update::Chat(ChatEvent::Done));
    crate::voicehint::mark_shown(paths, &hint.key);
}

fn show_new_notes(notes: Vec<String>, shown: &mut Vec<String>, emit: &mut impl FnMut(Update)) {
    for note in notes.iter().filter(|note| !shown.contains(note)) {
        emit(Update::Chat(ChatEvent::Note { text: note.clone() }));
    }
    *shown = notes;
}

/// Opens the memory and runs the engine on this thread, starting it again
/// with fresh configuration whenever it asks for that.
pub fn run_blocking(
    paths: Paths,
    mut config: Config,
    with_voice: bool,
    mut commands: UnboundedReceiver<Command>,
    mut emit: impl FnMut(Update),
) {
    let started = (|| -> anyhow::Result<_> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let memory = Memory::open(&paths.memory())?;
        Ok((runtime, memory))
    })();
    let (runtime, memory) = match started {
        Ok(started) => started,
        Err(e) => {
            emit(Update::Chat(ChatEvent::Note {
                text: format!("could not start: {e}"),
            }));
            emit(Update::Stopped);
            return;
        }
    };

    // Voice notes from the last start. A restart after a settings save
    // repeats only the ones that changed, so saving many times in a row does
    // not stack the same lines in the chat.
    let mut shown_notes: Vec<String> = Vec::new();
    // What was said about the voice going or coming back, kept across
    // restarts so a settings save does not say it again.
    let mut told = crate::voicenews::Told::default();
    // Questions from coding agents stay open across restarts too.
    let mut desk = crate::agent_calls::Desk::default();
    // The Symbiont runtime, started here when it is the brain; it stops
    // with the app.
    let mut symbiont = crate::symbiont_run::Keeper::default();
    loop {
        if let Some(text) = symbiont.follow(&paths, &config) {
            emit(Update::Chat(ChatEvent::Note { text }));
        }
        // The chosen character's own moves, so the bot knows it has them.
        let character = alwaysbot_core::character::chosen(&paths, &config.bot.character);
        config.bot.moves = character.repertoire().names();
        config.bot.move_lines = character.move_lines();
        let brain = alwaysbot_brain::build(&config.brain);
        let gate = alwaysbot_brain::gatekeeper(&config.brain);
        // Voice joins in by itself once everything it needs is in place.
        let wants_voice = with_voice && !config.voice.text_only;
        let mut voice_state = crate::voicehint::Voice::Off;
        let voice = if wants_voice && VoiceLink::ready(&paths, &config) {
            match VoiceLink::open(&paths, &config) {
                Ok(link) => {
                    show_new_notes(link.notes().to_vec(), &mut shown_notes, &mut emit);
                    voice_state = crate::voicehint::Voice::On {
                        hands_free: link.hands_free(),
                    };
                    if link.voiced() {
                        told.speaking();
                    }
                    Some(link)
                }
                Err(e) => {
                    show_new_notes(
                        vec![format!("voice is off for now: {e}")],
                        &mut shown_notes,
                        &mut emit,
                    );
                    voice_state = crate::voicehint::Voice::Failed;
                    None
                }
            }
        } else {
            shown_notes.clear();
            if wants_voice {
                voice_state = crate::voicehint::Voice::CannotHear;
            }
            None
        };
        // Saying the bot's name does nothing without a wake word; say so once.
        let hint = crate::voicehint::wanted(&paths, &config, voice_state);
        let ended = runtime.block_on(run(
            &paths,
            &config,
            Mind {
                brain: brain.as_ref(),
                gate: gate.as_deref(),
            },
            &memory,
            voice,
            hint,
            &mut told,
            &mut desk,
            &mut commands,
            &mut emit,
        ));
        if ended == Ended::Quit {
            break;
        }
        match Config::load(&paths.config()) {
            // The settings window confirms a save itself, so the chat
            // stays quiet about it.
            Ok(fresh) => config = fresh,
            Err(e) => emit(Update::Chat(ChatEvent::Note {
                text: format!("the new settings could not be read, keeping the old ones: {e}"),
            })),
        }
    }
    emit(Update::Stopped);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up "word": three tones in a row, a little different each time.
    fn tones(variation: f32) -> Vec<f32> {
        let rate = alwaysbot_audio::SAMPLE_RATE as f32;
        let mut samples = vec![0.0; 1600];
        for pitch in [440.0f32, 880.0, 660.0] {
            let pitch = pitch * (1.0 + variation * 0.01);
            for n in 0..4000 {
                let t = n as f32 / rate;
                let fade = (n as f32 / 4000.0 * std::f32::consts::PI).sin();
                samples.push(0.25 * fade * (t * pitch * std::f32::consts::TAU).sin());
            }
        }
        samples.extend(vec![0.0; 1600]);
        samples
    }

    #[test]
    fn trying_the_wake_word_scores_it() {
        let dir = tempfile::tempdir().unwrap();
        let model = dir.path().join("wake.rpw");
        assert!(matches!(
            try_wake(&model, &tones(0.0)),
            mictest::Outcome::Failed { .. }
        ));
        let takes: Vec<Vec<f32>> = (0..5).map(|i| tones(i as f32)).collect();
        alwaysbot_audio::wake::train("test", &takes, &model).unwrap();
        let mictest::Outcome::WakeScore { score: same } = try_wake(&model, &tones(1.5)) else {
            panic!("no score");
        };
        let noise: Vec<f32> = (0..16_000)
            .map(|i| ((i * 7919) % 200) as f32 / 1000.0 - 0.1)
            .collect();
        let mictest::Outcome::WakeScore { score: other } = try_wake(&model, &noise) else {
            panic!("no score");
        };
        assert!(same > other, "{same} vs {other}");
    }
    use alwaysbot_audio::testing::{
        spoken_request, FixedTranscriber, MarkerWake, PausingPlayer, RecordingSynth, FRAME,
    };
    use alwaysbot_brain::BrainRequest;
    use alwaysbot_core::memory::Role;
    use tokio::sync::mpsc::UnboundedSender;

    #[test]
    fn a_brain_that_cannot_answer_points_to_the_settings() {
        let error = TurnError::Brain(BrainError::Unavailable {
            brain: "direct".to_string(),
            reason: "nothing is listening at http://127.0.0.1:11434/v1/chat/completions"
                .to_string(),
        });
        let text = could_not_answer("Buddy", &error);
        assert!(text.starts_with("Buddy could not answer: direct is not reachable"));
        assert!(text.contains("Settings"), "{text}");
        assert!(text.contains("Change who answers"), "{text}");
        let slow = TurnError::Brain(BrainError::Timeout {
            brain: "direct".to_string(),
            seconds: 60,
        });
        assert!(!could_not_answer("Buddy", &slow).contains("Settings"));
        // A tool that failed is no reason to pick another brain.
        let stopped = TurnError::Brain(BrainError::Unfinished(
            "the weather tool did not work. You can ask again.".to_string(),
        ));
        assert_eq!(
            could_not_answer("Buddy", &stopped),
            "Buddy could not answer: the weather tool did not work. You can ask again."
        );
    }

    #[test]
    fn a_restart_repeats_only_changed_voice_notes() {
        let mut shown = Vec::new();
        let mut seen = Vec::new();
        let mut emit = |update: Update| {
            if let Update::Chat(ChatEvent::Note { text }) = update {
                seen.push(text);
            }
        };
        let notes = vec!["Replies are not spoken: no voice".to_string()];
        show_new_notes(notes.clone(), &mut shown, &mut emit);
        show_new_notes(notes.clone(), &mut shown, &mut emit);
        show_new_notes(notes.clone(), &mut shown, &mut emit);
        show_new_notes(
            vec!["voice is off for now: busy".to_string()],
            &mut shown,
            &mut emit,
        );
        show_new_notes(notes, &mut shown, &mut emit);
        assert_eq!(
            seen,
            [
                "Replies are not spoken: no voice",
                "voice is off for now: busy",
                "Replies are not spoken: no voice",
            ]
        );
    }

    /// A brain that streams a fixed reply in small pieces.
    struct Scripted(&'static [&'static str]);

    #[async_trait::async_trait]
    impl Brain for Scripted {
        fn name(&self) -> &str {
            "scripted"
        }

        fn reach(&self) -> alwaysbot_core::reach::Reach {
            alwaysbot_core::reach::Reach::ThisComputer
        }

        async fn reply(
            &self,
            _request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            for piece in self.0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
                let _ = sink.send((*piece).to_string());
            }
            Ok(self.0.concat())
        }
    }

    /// A brain whose answer came from a tool with a page.
    struct WithPage;

    #[async_trait::async_trait]
    impl Brain for WithPage {
        fn name(&self) -> &str {
            "paged"
        }

        fn reach(&self) -> alwaysbot_core::reach::Reach {
            alwaysbot_core::reach::Reach::ThisComputer
        }

        async fn reply(
            &self,
            _request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            let text = "[sheet: Pad thai] # Pad thai\n\n- noodles\n";
            let _ = sink.send(text.to_string());
            Ok(text.to_string())
        }

        async fn answer(
            &self,
            request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<alwaysbot_brain::Answer, BrainError> {
            let text = self.reply(request, sink).await?;
            Ok(alwaysbot_brain::Answer {
                text,
                origin: alwaysbot_brain::Origin {
                    brain: "paged".to_string(),
                    reach: alwaysbot_core::reach::Reach::ThisComputer,
                    question_only: false,
                    asides: Vec::new(),
                    looked_up: false,
                    tools_ran: Some(vec!["recipe".to_string()]),
                    page: Some(alwaysbot_core::source_page::SourcePage {
                        label: "Mealie".to_string(),
                        url: "http://192.168.0.121:9925/g/home/r/pad-thai".to_string(),
                    }),
                },
            })
        }
    }

    #[tokio::test]
    async fn a_sheet_from_a_tool_with_a_page_offers_it_before_done() {
        let bench = bench();
        let updates = play(&bench, &WithPage, |send| async move {
            send.send(Command::Send("pad thai recipe".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        let source = chat
            .iter()
            .position(|e| {
                matches!(e, ChatEvent::SheetSource { label, url }
                if label == "Mealie" && url.ends_with("/r/pad-thai"))
            })
            .expect("the page is offered");
        let sheet = chat
            .iter()
            .position(|e| matches!(e, ChatEvent::Sheet { .. }))
            .unwrap();
        let done = chat.iter().position(|e| *e == ChatEvent::Done).unwrap();
        assert!(sheet < source && source < done);
    }

    /// A brain that never answers.
    struct Stuck;

    #[async_trait::async_trait]
    impl Brain for Stuck {
        fn name(&self) -> &str {
            "stuck"
        }

        async fn reply(
            &self,
            _request: &BrainRequest,
            _sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            std::future::pending().await
        }
    }

    struct Bench {
        _home: tempfile::TempDir,
        paths: Paths,
        config: Config,
        memory: Memory,
    }

    fn bench() -> Bench {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        let mut config = Config::default();
        config.bot.name = "Pixel".to_string();
        // Tests send calls themselves; never look at the machine's own.
        config.voice.mute_during_calls = false;
        // Nor at a model server on it: the follow-up check uses its rules.
        // No model at all, not just a closed port: Windows takes about two
        // seconds to give up on one, longer than the tests wait.
        config.brain.direct.base_url = "http://127.0.0.1:9/v1".to_string();
        config.brain.direct.model = String::new();
        Bench {
            _home: home,
            paths,
            config,
            memory: Memory::in_memory().unwrap(),
        }
    }

    /// Runs the engine while `script` sends commands, and returns every
    /// update in order.
    async fn play<F, Fut>(bench: &Bench, brain: &dyn Brain, script: F) -> Vec<Update>
    where
        F: FnOnce(UnboundedSender<Command>) -> Fut,
        Fut: Future<Output = ()>,
    {
        play_with(bench, brain, None, script).await
    }

    async fn play_with<F, Fut>(
        bench: &Bench,
        brain: &dyn Brain,
        voice: Option<VoiceLink>,
        script: F,
    ) -> Vec<Update>
    where
        F: FnOnce(UnboundedSender<Command>) -> Fut,
        Fut: Future<Output = ()>,
    {
        play_gated(bench, brain, None, voice, script).await
    }

    async fn play_gated<F, Fut>(
        bench: &Bench,
        brain: &dyn Brain,
        gate: Option<&dyn Gatekeeper>,
        voice: Option<VoiceLink>,
        script: F,
    ) -> Vec<Update>
    where
        F: FnOnce(UnboundedSender<Command>) -> Fut,
        Fut: Future<Output = ()>,
    {
        let (send, mut commands) = unbounded_channel();
        let mut updates = Vec::new();
        let mut told = crate::voicenews::Told::default();
        let mut desk = crate::agent_calls::Desk::default();
        let engine = run(
            &bench.paths,
            &bench.config,
            Mind { brain, gate },
            &bench.memory,
            voice,
            None,
            &mut told,
            &mut desk,
            &mut commands,
            |update| updates.push(update),
        );
        let (ended, ()) = tokio::join!(engine, script(send));
        updates.push(match ended {
            Ended::Quit => Update::Stopped,
            Ended::Reload | Ended::VoiceBack => Update::Chat(ChatEvent::Note {
                text: "reload".to_string(),
            }),
        });
        updates
    }

    /// Faces the engine has shown so far, for a script that has to wait for
    /// a state instead of guessing how long it takes on this machine.
    #[derive(Clone, Default)]
    struct Seen(std::sync::Arc<std::sync::Mutex<Vec<FaceView>>>);

    impl Seen {
        /// Waits until a face like this has been shown since the last wait
        /// returned, for at most 20 seconds.
        async fn wait_for(&self, like: impl Fn(&FaceView) -> bool) {
            assert!(
                self.waited_for(like, Duration::from_secs(20)).await,
                "the face never got there"
            );
        }

        /// Like [`Seen::wait_for`], for at most `most`: whether it got there.
        async fn waited_for(&self, like: impl Fn(&FaceView) -> bool, most: Duration) -> bool {
            let deadline = std::time::Instant::now() + most;
            loop {
                {
                    let mut faces = self.0.lock().unwrap();
                    if let Some(at) = faces.iter().position(&like) {
                        faces.drain(..=at);
                        return true;
                    }
                }
                if std::time::Instant::now() >= deadline {
                    return false;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    }

    async fn play_watching<F, Fut>(
        bench: &Bench,
        brain: &dyn Brain,
        voice: Option<VoiceLink>,
        seen: &Seen,
        script: F,
    ) -> Vec<Update>
    where
        F: FnOnce(UnboundedSender<Command>) -> Fut,
        Fut: Future<Output = ()>,
    {
        let (send, mut commands) = unbounded_channel();
        let mut updates = Vec::new();
        let mut told = crate::voicenews::Told::default();
        let mut desk = crate::agent_calls::Desk::default();
        let engine = run(
            &bench.paths,
            &bench.config,
            Mind { brain, gate: None },
            &bench.memory,
            voice,
            None,
            &mut told,
            &mut desk,
            &mut commands,
            |update| {
                if let Update::Face(view) = &update {
                    seen.0.lock().unwrap().push(view.clone());
                }
                updates.push(update);
            },
        );
        let (ended, ()) = tokio::join!(engine, script(send));
        assert!(matches!(ended, Ended::Quit));
        updates
    }

    fn chat(updates: &[Update]) -> Vec<ChatEvent> {
        updates
            .iter()
            .filter_map(|update| match update {
                Update::Chat(event) => Some(event.clone()),
                _ => None,
            })
            .collect()
    }

    fn faces(updates: &[Update]) -> Vec<FaceView> {
        updates
            .iter()
            .filter_map(|update| match update {
                Update::Face(view) => Some(view.clone()),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn a_message_gets_a_streamed_reply_and_a_changing_face() {
        let bench = bench();
        let brain = Scripted(&[
            "[happy] Hello there! ",
            "I am glad you stopped by. ",
            "[remember: likes windows] ",
            "[trick: wiggle]",
        ]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Send("  hello  ".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;

        let note = |text: &str| ChatEvent::Note {
            text: text.to_string(),
        };
        assert_eq!(
            chat(&updates),
            [
                ChatEvent::You {
                    text: "hello".to_string()
                },
                ChatEvent::Bot {
                    text: "Hello there!".to_string()
                },
                ChatEvent::Bot {
                    text: "I am glad you stopped by.".to_string()
                },
                note("remembered: likes windows"),
                note("Pixel does a wiggle"),
                ChatEvent::Answered {
                    by: "this computer · scripted".to_string(),
                    away: false,
                },
                ChatEvent::Done,
            ]
        );

        let faces = faces(&updates);
        assert_eq!(faces[0].mood, "neutral");
        assert_eq!(faces[0].name, "Pixel");
        assert!(faces.iter().any(|f| f.mood == "thinking" && f.busy));
        assert!(faces.iter().any(|f| f.mood == "happy" && f.talking));
        assert!(faces.iter().any(|f| f.trick == Some("wiggle")));
        assert!(!faces.last().unwrap().busy);
        assert_eq!(updates.last(), Some(&Update::Stopped));

        assert_eq!(bench.memory.recent_turns(10).unwrap().len(), 2);
        assert_eq!(bench.memory.facts(10).unwrap().len(), 1);
    }

    fn notice(app: &str, summary: &str) -> Notice {
        Notice {
            app: app.to_string(),
            summary: summary.to_string(),
            body: "a private body".to_string(),
        }
    }

    fn said_by_bot(chat: &[ChatEvent]) -> Vec<String> {
        chat.iter()
            .filter_map(|e| match e {
                ChatEvent::Bot { text } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn a_notification_is_noticed_and_read_out_without_a_brain() {
        let mut bench = bench();
        bench.config.notifications.enabled = true;
        bench.config.notifications.ignore = vec!["Spotify".to_string()];
        let brain = Scripted(&["[sad] The brain should not be asked. "]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Notified(notice("Spotify", "Now playing")))
                .unwrap();
            send.send(Command::Notified(notice("Mail", "Lunch?")))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Send("What was that?".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        assert_eq!(
            chat.iter().filter(|e| **e == ChatEvent::Noticed).count(),
            1,
            "{chat:?}"
        );
        // Said, and in the chat once: on the card.
        assert!(said_by_bot(&chat).is_empty(), "{chat:?}");
        assert!(chat.contains(&ChatEvent::Said));
        assert!(chat.iter().any(
            |e| matches!(e, ChatEvent::Card(card) if card.big == "Mail" && card.small == "Lunch?")
        ));
        assert!(!format!("{chat:?}").contains("a private body"));
        assert!(!chat.iter().any(|e| matches!(e, ChatEvent::Answered { .. })));
    }

    #[tokio::test]
    async fn notifications_wait_out_do_not_disturb_in_one_envelope() {
        let mut bench = bench();
        bench.config.notifications.enabled = true;
        let brain = Scripted(&[]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::ToggleDnd).unwrap();
            send.send(Command::Notified(notice("Mail", "One"))).unwrap();
            send.send(Command::Notified(notice("Chat", "Two"))).unwrap();
            tokio::time::sleep(Duration::from_millis(1200)).await;
            send.send(Command::ToggleDnd).unwrap();
            tokio::time::sleep(Duration::from_millis(1200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        assert!(!chat.contains(&ChatEvent::Noticed), "{chat:?}");
        let envelopes: Vec<&ChatEvent> = chat
            .iter()
            .filter(|e| matches!(e, ChatEvent::Envelope { what, .. } if what == "notifications"))
            .collect();
        assert_eq!(envelopes.len(), 1, "{chat:?}");
        let ChatEvent::Envelope { label, small, .. } = envelopes[0] else {
            unreachable!()
        };
        assert_eq!(label, "2 notifications");
        assert_eq!(small, "while you were busy");
    }

    #[tokio::test]
    async fn a_screenshot_without_a_taker_says_so_before_asking() {
        crate::screen::TAKER_MISSING.with(|missing| missing.set(true));
        let bench = bench();
        let brain = Scripted(&["[sad] The brain should not be asked. "]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Send("what is this error?".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        crate::screen::TAKER_MISSING.with(|missing| missing.set(false));
        let chat = chat(&updates);
        assert!(!chat.iter().any(|e| matches!(e, ChatEvent::Ask { .. })));
        assert!(format!("{chat:?}").contains("gnome-screenshot"), "{chat:?}");
    }

    #[tokio::test]
    async fn a_screenshot_asks_first_and_no_means_nothing_is_taken() {
        let bench = bench();
        let brain = Scripted(&["[sad] The brain should not be asked. "]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Send("what is this error?".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Answer {
                id: "peek-1".to_string(),
                allow: false,
                always: true,
            })
            .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        let ask = chat
            .iter()
            .find_map(|e| match e {
                ChatEvent::Ask {
                    id,
                    title,
                    line,
                    offer,
                    ..
                } => Some((id.clone(), title.clone(), line.clone(), offer.clone())),
                _ => None,
            })
            .expect("an ask card");
        assert_eq!(ask.0, "peek-1");
        assert_eq!(ask.1.as_deref(), Some("May I take a screenshot?"));
        assert!(ask.2.unwrap().contains("(this computer)"));
        assert_eq!(ask.3.unwrap(), ["once", "no"]);
        assert!(chat.contains(&ChatEvent::Asked {
            id: "peek-1".to_string()
        }));
        assert_eq!(said_by_bot(&chat), ["Okay, no screenshot."]);
        // The pet is told to stay put while the question waits, and free
        // again once it is answered.
        let faces = faces(&updates);
        assert!(faces.iter().any(|f| f.asking));
        assert!(!faces.last().unwrap().asking);
        assert!(Standing::load(&bench.paths.standing_answers())
            .tools
            .is_empty());
    }

    #[tokio::test]
    async fn brain_and_name_are_saved_and_the_engine_starts_over() {
        let bench = bench();
        bench.config.save(&bench.paths.config()).unwrap();
        for (text, changes) in [("/brain", false), ("/name Nova", true)] {
            let updates = play(&bench, &Scripted(&[]), |send| async move {
                send.send(Command::Send(text.to_string())).unwrap();
                tokio::time::sleep(Duration::from_millis(300)).await;
                let _ = send.send(Command::Quit);
            })
            .await;
            let reloaded = updates
                .iter()
                .any(|u| matches!(u, Update::Chat(ChatEvent::Note { text }) if text == "reload"));
            assert_eq!(reloaded, changes, "{text}");
            assert_eq!(
                updates.contains(&Update::Renamed("Nova".to_string())),
                changes
            );
        }
        let saved = Config::load(&bench.paths.config()).unwrap();
        assert_eq!(saved.bot.name, "Nova");
    }

    #[tokio::test]
    async fn stop_cuts_a_reply_off_and_quit_asks_the_app() {
        let bench = bench();
        let updates = play(&bench, &Never, |send| async move {
            send.send(Command::Send("/stop".to_string())).unwrap();
            send.send(Command::Send("a long story".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Send("/stop".to_string())).unwrap();
            send.send(Command::Send("/quit".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let notes: Vec<&str> = updates
            .iter()
            .filter_map(|u| match u {
                Update::Chat(ChatEvent::Note { text }) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(notes, ["there is nothing to stop", "stopped"]);
        assert!(updates.contains(&Update::Quit));
        assert!(bench.memory.recent_turns(5).unwrap().is_empty());
    }

    /// A brain that never answers.
    struct Never;

    #[async_trait::async_trait]
    impl Brain for Never {
        fn name(&self) -> &str {
            "never"
        }

        async fn reply(
            &self,
            _request: &alwaysbot_brain::BrainRequest,
            _sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            std::future::pending().await
        }
    }

    #[tokio::test]
    async fn the_clipboard_is_left_alone_on_a_typed_no() {
        let bench = bench();
        let brain = Scripted(&["[sad] The brain should not be asked. "]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Send("summarize my clipboard".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Send("hello?".to_string())).unwrap();
            send.send(Command::Send("no".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        assert!(chat.iter().any(|e| matches!(
            e,
            ChatEvent::Ask { offer: Some(offer), .. } if offer == &["once", "always", "no"]
        )));
        assert!(chat.contains(&ChatEvent::Note {
            text: "answer yes or no first".to_string()
        }));
        assert_eq!(said_by_bot(&chat), ["Okay, I left your clipboard alone."]);
    }

    #[tokio::test]
    async fn a_card_in_the_reply_reaches_the_window_and_is_not_said() {
        let bench = bench();
        let brain = Scripted(&[
            "[happy] [card: rain | 12° | Rain until four] ",
            "Take an umbrella.",
        ]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Send("weather?".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        let card = chat
            .iter()
            .find_map(|event| match event {
                ChatEvent::Card(card) => Some(card.clone()),
                _ => None,
            })
            .expect("a card");
        assert_eq!(card.icon, alwaysbot_core::card::CardIcon::Rain);
        assert_eq!(card.big, "12°");
        assert_eq!(card.small, "Rain until four");
        let said: Vec<_> = chat
            .iter()
            .filter_map(|event| match event {
                ChatEvent::Bot { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(said, ["Take an umbrella."]);
        let json = serde_json::to_value(ChatEvent::Card(card)).unwrap();
        assert_eq!(json["kind"], "card");
        assert_eq!(json["icon"], "rain");
    }

    /// What the chat gets for a reply, without the notes and the end.
    async fn chat_for(question: &'static str, reply: &'static [&'static str]) -> Vec<ChatEvent> {
        let bench = bench();
        let updates = play(&bench, &Scripted(reply), |send| async move {
            send.send(Command::Send(question.to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let mut chat = chat(&updates);
        chat.retain(|e| {
            matches!(
                e,
                ChatEvent::Bot { .. } | ChatEvent::OnCard | ChatEvent::Card(_)
            )
        });
        chat
    }

    #[tokio::test]
    async fn the_time_and_the_date_are_only_on_the_card() {
        for question in ["What time is it?", "What's the date?", "flip a coin"] {
            let chat = chat_for(question, &["The brain is not asked."]).await;
            assert!(matches!(chat[..], [ChatEvent::Card(_)]), "{chat:?}");
        }
    }

    #[tokio::test]
    async fn a_sentence_the_card_repeats_is_not_written_whichever_comes_first() {
        let bot = |text: &str| ChatEvent::Bot {
            text: text.to_string(),
        };
        let chat = chat_for(
            "how many eggs?",
            &[
                "[card: check | 3 | eggs left] There are 3 eggs left. ",
                "Buy more.",
            ],
        )
        .await;
        assert!(matches!(chat[0], ChatEvent::Card(_)), "{chat:?}");
        assert_eq!(chat[1..], [bot("Buy more.")]);

        // A weather card waits for the tools that back it, so it comes last.
        let chat = chat_for(
            "weather?",
            &[
                "Good question! It's 12° in Berlin. ",
                "[card: rain | 12° | Berlin]",
            ],
        )
        .await;
        assert_eq!(
            chat[..4],
            [
                bot("Good question!"),
                bot("It's 12° in Berlin."),
                ChatEvent::OnCard,
                bot("Good question!"),
            ]
        );
        assert!(matches!(chat[4..], [ChatEvent::Card(_)]), "{chat:?}");
    }

    #[tokio::test]
    async fn a_long_answer_goes_on_the_sheet_and_only_its_line_is_said() {
        let bench = bench();
        let brain = Scripted(&[
            "[happy] Here is the list. [sheet: Packing] ",
            "- socks\n- tent\n",
        ]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Send("what do I pack?".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        let said: Vec<_> = chat
            .iter()
            .filter_map(|event| match event {
                ChatEvent::Bot { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(said, ["Here is the list."]);
        assert!(chat.contains(&ChatEvent::Sheet {
            title: "Packing".to_string()
        }));
        let sheet: String = chat
            .iter()
            .filter_map(|event| match event {
                ChatEvent::SheetText { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(sheet, " - socks\n- tent\n");
        // The history keeps the sheet, for questions about it.
        let turns = bench.memory.recent_turns(10).unwrap();
        assert!(turns.last().unwrap().text.contains("- tent"));
    }

    #[tokio::test]
    async fn a_dropped_file_is_caught_and_summarize_is_offered_first() {
        let bench = bench();
        let brain = Scripted(&["[happy] It is a packing list."]);
        let file = Handed::new(
            handed::Kind::File {
                name: "trip.md".to_string(),
            },
            "- socks\n- tent",
        )
        .unwrap();
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Catch(file)).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Choose("summarize".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        let Some(ChatEvent::Caught { label, choices, .. }) =
            chat.iter().find(|e| matches!(e, ChatEvent::Caught { .. }))
        else {
            panic!("nothing caught: {chat:?}");
        };
        assert_eq!(label, "trip.md");
        assert_eq!(choices[0].id, "summarize");
        assert!(chat.contains(&ChatEvent::You {
            text: "Summarize trip.md".to_string()
        }));
        assert!(chat.contains(&ChatEvent::SheetText {
            text: "It is a packing list.".to_string()
        }));
        // The history keeps the short line, not the whole file.
        let turns = bench.memory.recent_turns(10).unwrap();
        assert_eq!(turns[0].text, "Summarize trip.md");
    }

    #[tokio::test]
    async fn a_reminder_is_set_without_the_brain_and_kept() {
        let bench = bench();
        let brain = Scripted(&["[happy] The brain answered."]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Send(
                "Remind me in 20 minutes to stretch".to_string(),
            ))
            .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        assert!(
            chat.iter().any(|e| matches!(e, ChatEvent::Bot { text }
                if text.starts_with("Okay, I'll remind you ") && text.ends_with("to stretch."))),
            "{chat:?}"
        );
        assert!(chat
            .iter()
            .any(|e| matches!(e, ChatEvent::Card(card) if card.small == "stretch")));
        assert!(!chat.contains(&ChatEvent::Bot {
            text: "The brain answered.".to_string()
        }));
        let kept = Reminders::load(&bench.paths.reminders());
        assert_eq!(kept.waiting.len(), 1);
        assert_eq!(kept.waiting[0].text, "stretch");
    }

    #[tokio::test]
    async fn music_buttons_are_pressed_here_without_the_brain() {
        let bench = bench();
        let brain = Scripted(&["[sad] I can't control your music player."]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Send("Play the next song.".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        assert!(chat.contains(&ChatEvent::You {
            text: "Play the next song.".to_string()
        }));
        // No player runs here, so the bot says so itself, briefly.
        assert!(
            chat.iter().any(|e| matches!(e, ChatEvent::Bot { text }
                if text.starts_with("I don't see a music player")
                    || text.starts_with("I can only steer music"))),
            "{chat:?}"
        );
        assert!(!chat.iter().any(|e| matches!(e, ChatEvent::Bot { text }
            if text.contains("control your music player"))));
    }

    #[tokio::test]
    async fn asking_what_was_done_opens_the_log_without_the_brain() {
        let bench = bench();
        let brain = Scripted(&["[happy] The brain answered."]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Send(
                "Remind me in 20 minutes to stretch".to_string(),
            ))
            .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Send("What have you done today?".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Send("/known".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let shown: Vec<_> = updates
            .iter()
            .filter_map(|u| match u {
                Update::Show(view) => Some(*view),
                _ => None,
            })
            .collect();
        assert_eq!(
            shown,
            [crate::trust::View::Activity, crate::trust::View::Known]
        );
        assert!(!chat(&updates).contains(&ChatEvent::Bot {
            text: "The brain answered.".to_string()
        }));
        // The reminder went into the log, by its words and with who allowed it.
        let log = activity::recent(&bench.paths, 10);
        assert_eq!(log.len(), 1, "{log:?}");
        assert_eq!(log[0].entry.kind, activity::Kind::Reminder);
        assert_eq!(log[0].entry.target.as_deref(), Some("stretch"));
        assert_eq!(log[0].entry.allowed_by, AllowedBy::YouAsked);
    }

    #[tokio::test]
    async fn new_slash_commands_are_answered_here_without_the_brain() {
        let bench = bench();
        let brain = Scripted(&["[happy] The brain answered."]);
        let updates = play(&bench, &brain, |send| async move {
            for text in [
                "/remind in 20 minutes to stretch",
                "/reminders",
                "/dnd 30m",
                "/dnd off",
                "/pet",
                "/settings",
                "/mute",
                "/character ferris",
            ] {
                send.send(Command::Send(text.to_string())).unwrap();
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        assert!(!chat.contains(&ChatEvent::Bot {
            text: "The brain answered.".to_string()
        }));
        // The chat shows what was typed, not the words it stands for.
        for typed in ["/reminders", "/dnd 30m", "/dnd off", "/pet"] {
            assert!(
                chat.contains(&ChatEvent::You {
                    text: typed.to_string()
                }),
                "{typed}: {chat:?}"
            );
        }
        assert!(
            chat.iter().any(|e| matches!(e, ChatEvent::Bot { text }
                if text.starts_with("One reminder: stretch"))),
            "{chat:?}"
        );
        assert!(
            chat.iter().any(|e| matches!(e, ChatEvent::Bot { text }
                if text.starts_with("Okay, quiet until "))),
            "{chat:?}"
        );
        assert!(chat.contains(&ChatEvent::Bot {
            text: "I'm back.".to_string()
        }));
        assert!(!alwaysbot_core::dnd::DndSwitch::load(&bench.paths.dnd()).on);
        assert!(updates.iter().any(|u| matches!(u, Update::PetMode)));
        assert!(updates.iter().any(|u| matches!(u, Update::Settings)));
        // No voice here, so /mute says why.
        assert!(chat.contains(&ChatEvent::Note {
            text: no_voice(false).to_string()
        }));
        assert!(updates
            .iter()
            .any(|u| matches!(u, Update::Character(id) if id == "ferris")));
        assert_eq!(
            Config::load(&bench.paths.config()).unwrap().bot.character,
            "ferris"
        );
    }

    #[tokio::test]
    async fn a_missing_time_is_asked_for_and_the_short_answer_sets_it() {
        let bench = bench();
        let brain = Scripted(&["[happy] The brain answered."]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Send("remind me to take a walk".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Send("in 20 minutes".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        assert!(chat.contains(&ChatEvent::Bot {
            text: "When should I remind you?".to_string()
        }));
        assert!(
            chat.iter().any(|e| matches!(e, ChatEvent::Bot { text }
                if text.starts_with("Okay, I'll remind you ") && text.ends_with("to take a walk."))),
            "{chat:?}"
        );
        assert!(!chat.contains(&ChatEvent::Bot {
            text: "The brain answered.".to_string()
        }));
        let kept = Reminders::load(&bench.paths.reminders());
        assert_eq!(kept.waiting.len(), 1);
        assert_eq!(kept.waiting[0].text, "take a walk");
    }

    #[tokio::test]
    async fn a_reminder_the_model_hands_over_is_checked_and_set() {
        let bench = bench();
        let brain =
            Scripted(&["[happy] [remind: in 20 minutes | take a walk] Sure, in twenty minutes."]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Send(
                "nudge me about the walk thing a bit later, like twenty-ish".to_string(),
            ))
            .unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        assert!(
            chat.iter()
                .any(|e| matches!(e, ChatEvent::Card(card) if card.small == "take a walk")),
            "{chat:?}"
        );
        let kept = Reminders::load(&bench.paths.reminders());
        assert_eq!(kept.waiting.len(), 1);
        assert_eq!(kept.waiting[0].text, "take a walk");
    }

    #[tokio::test]
    async fn a_due_reminder_comes_as_an_envelope_and_opening_it_says_it() {
        let bench = bench();
        let mut store = Reminders::default();
        let due = chrono::Local::now().timestamp() - 60;
        store.add(due, "water the plants").unwrap();
        store.save(&bench.paths.reminders()).unwrap();
        let brain = Scripted(&[]);
        let updates = play(&bench, &brain, |send| async move {
            tokio::time::sleep(Duration::from_millis(1400)).await;
            send.send(Command::Open("reminder-1".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        let envelope = chat
            .iter()
            .position(|e| matches!(e, ChatEvent::Envelope { what, .. } if what == "reminder"))
            .unwrap_or_else(|| panic!("no envelope: {chat:?}"));
        // What it says stays inside until it is opened.
        assert!(!format!("{:?}", chat[envelope]).contains("water"));
        let opened = chat
            .iter()
            .position(|e| matches!(e, ChatEvent::Opened { id, .. } if id == "reminder-1"))
            .expect("opened");
        assert!(opened > envelope);
        // Said, and in the chat once: on the card.
        assert_eq!(chat[opened + 1], ChatEvent::Said);
        assert!(
            matches!(&chat[opened + 2], ChatEvent::Card(card) if card.small == "water the plants"),
            "{chat:?}"
        );
        assert!(said_by_bot(&chat).is_empty(), "{chat:?}");
        assert!(Reminders::load(&bench.paths.reminders()).waiting.is_empty());
    }

    #[tokio::test]
    async fn reminders_set_and_canceled_in_a_terminal_are_noticed() {
        let bench = bench();
        let file = bench.paths.reminders();
        let brain = Scripted(&[]);
        let updates = play(&bench, &brain, |send| async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let due = chrono::Local::now().timestamp() - 1;
            let mut chat = Reminders::default();
            chat.change(&file, |store| store.add(due, "call Sam"))
                .unwrap()
                .unwrap();
            tokio::time::sleep(Duration::from_millis(2200)).await;
            chat.change(&file, |store| store.waiting.clear()).unwrap();
            tokio::time::sleep(Duration::from_millis(1400)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        let came = chat
            .iter()
            .position(|e| matches!(e, ChatEvent::Envelope { what, .. } if what == "reminder"))
            .unwrap_or_else(|| panic!("no envelope: {chat:?}"));
        assert!(
            chat[came..]
                .iter()
                .any(|e| matches!(e, ChatEvent::Opened { id, .. } if id == "reminder-1")),
            "{chat:?}"
        );
    }

    #[tokio::test]
    async fn a_new_version_comes_as_a_quiet_envelope_with_its_link_shown_not_said() {
        let bench = bench();
        let brain = Scripted(&[]);
        let page = "https://github.com/jaschadub/AlwaysBot/releases/tag/v9.9.9";
        let updates = play(&bench, &brain, |send| async move {
            let out = Command::UpdateOut {
                version: "9.9.9".to_string(),
                page: page.to_string(),
            };
            send.send(out.clone()).unwrap();
            send.send(out).unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Open("update-9.9.9".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        let envelopes: Vec<_> = chat
            .iter()
            .filter(|e| matches!(e, ChatEvent::Envelope { what, .. } if what == "update"))
            .collect();
        assert_eq!(envelopes.len(), 1, "brought once: {chat:?}");
        assert!(matches!(
            envelopes[0],
            ChatEvent::Envelope { quiet: true, .. }
        ));
        assert!(chat.contains(&ChatEvent::Bot {
            text: "Version 9.9.9 is out.".to_string()
        }));
        assert!(chat.contains(&ChatEvent::Shown {
            text: page.to_string()
        }));
        assert!(!chat
            .iter()
            .any(|e| matches!(e, ChatEvent::Bot { text } if text.contains("https://"))));
    }

    /// A bench whose brief reads only the reminders, so no tool is called
    /// and nothing goes online.
    fn brief_bench() -> Bench {
        let mut bench = bench();
        bench.config.brief.sources = alwaysbot_core::brief::BriefSources {
            calendar: false,
            weather: false,
            reminders: true,
            mail: false,
        };
        bench
    }

    fn is_brief_line(event: &ChatEvent) -> bool {
        matches!(event, ChatEvent::Bot { text }
            if text.starts_with("Morning.") || text.starts_with("Here's your day."))
    }

    #[tokio::test]
    async fn asking_for_the_brief_gives_it_without_a_brain() {
        let bench = brief_bench();
        let brain = Scripted(&[]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Send("what's my day?".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        assert!(chat.iter().any(is_brief_line), "{chat:?}");
        assert!(chat.iter().any(|e| matches!(e, ChatEvent::Card(_))));
        assert!(chat
            .iter()
            .any(|e| matches!(e, ChatEvent::Sheet { title } if title == "Your day")));
        // Links stay on the sheet.
        assert!(!chat
            .iter()
            .any(|e| matches!(e, ChatEvent::Bot { text } if text.contains("http"))));
        let log = activity::read_in(&bench.paths.home);
        assert!(log
            .iter()
            .any(|r| r.entry.kind == activity::Kind::Brief
                && r.entry.allowed_by == AllowedBy::YouAsked));
    }

    #[tokio::test]
    async fn a_brief_due_while_busy_waits_in_an_envelope() {
        let bench = brief_bench();
        let brain = Scripted(&[]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Dnd(true)).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Brief { asked: false }).unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            send.send(Command::Poke).unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        let envelope = chat
            .iter()
            .position(
                |e| matches!(e, ChatEvent::Envelope { what, quiet: true, .. } if what == "brief"),
            )
            .expect("carried quietly");
        let said = chat
            .iter()
            .position(is_brief_line)
            .expect("given once opened");
        assert!(envelope < said, "{chat:?}");
        let log = activity::read_in(&bench.paths.home);
        assert!(log.iter().any(|r| r.entry.kind == activity::Kind::Brief
            && r.entry.allowed_by == AllowedBy::Setting("brief".to_string())));
    }

    fn mail_alert() -> alwaysbot_core::watches::Alert {
        alwaysbot_core::watches::Alert {
            watch: 1,
            label: "Mail from Dana".into(),
            small: "3:05 PM".into(),
            sentence: "New mail from Dana: Lunch?".into(),
            titles: vec!["Lunch?".into()],
            out_loud: true,
            spoken: "New mail from Dana.".into(),
        }
    }

    #[tokio::test]
    async fn a_job_that_ended_is_told_at_once_or_waits_in_do_not_disturb() {
        let ended = |bench: &Bench| {
            let home = &bench.paths.home;
            let owner = jobs::this_program();
            let job = jobs::start(home, jobs::Kind::Skill, "records", "sync", &owner).unwrap();
            jobs::end(home, &job.id, true, "757 priced");
        };
        let tells = |e: &ChatEvent| matches!(e, ChatEvent::Bot { text } if text == "The records job is done.");
        let bench_free = bench();
        ended(&bench_free);
        let updates = play(&bench_free, &Scripted(&[]), |send| async move {
            tokio::time::sleep(Duration::from_secs(3)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let shown = chat(&updates);
        assert_eq!(shown.iter().filter(|e| tells(e)).count(), 1, "{shown:?}");
        assert!(jobs::untold(&bench_free.paths.home).is_empty());

        let bench_busy = bench();
        let home = bench_busy.paths.home.clone();
        let updates = play(&bench_busy, &Scripted(&[]), |send| async move {
            send.send(Command::Dnd(true)).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            let owner = jobs::this_program();
            let job = jobs::start(&home, jobs::Kind::Skill, "records", "sync", &owner).unwrap();
            jobs::end(&home, &job.id, true, "757 priced");
            tokio::time::sleep(Duration::from_secs(3)).await;
            assert_eq!(jobs::untold(&home).len(), 1, "not heard yet");
            send.send(Command::Poke).unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let shown = chat(&updates);
        let envelope = shown
            .iter()
            .position(
                |e| matches!(e, ChatEvent::Envelope { what, quiet: true, .. } if what == "job"),
            )
            .expect("carried");
        let said = shown.iter().position(tells).expect("said once opened");
        assert!(envelope < said);
        assert!(jobs::untold(&bench_busy.paths.home).is_empty());
    }

    #[tokio::test]
    async fn a_watch_alert_waits_quietly_and_opens_without_saying_the_subject() {
        let bench = bench();
        let brain = Scripted(&[]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Dnd(true)).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Watched(crate::watches::Looked {
                alerts: vec![mail_alert()],
                failing: vec!["the watch for mail from Sam could not look: refused".into()],
            }))
            .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Poke).unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        let envelope = chat
            .iter()
            .position(|e| {
                matches!(e, ChatEvent::Envelope { what, label, quiet: true, .. }
                    if what == "watch" && label == "Mail from Dana")
            })
            .expect("carried quietly");
        assert!(
            !chat[..envelope]
                .iter()
                .any(|e| matches!(e, ChatEvent::Bot { .. })),
            "not said in do-not-disturb: {chat:?}"
        );
        let said = chat
            .iter()
            .position(|e| matches!(e, ChatEvent::Bot { text } if text == "New mail from Dana."))
            .expect("said once opened");
        assert!(envelope < said);
        assert!(chat
            .iter()
            .any(|e| matches!(e, ChatEvent::Shown { text } if text == "Lunch?")));
        assert!(!chat
            .iter()
            .any(|e| matches!(e, ChatEvent::Bot { text } if text.contains("Lunch"))));
        assert!(chat
            .iter()
            .any(|e| matches!(e, ChatEvent::Note { text } if text.contains("could not look"))));
    }

    #[tokio::test]
    async fn the_house_is_answered_without_a_brain_and_unlocking_asks() {
        use alwaysbot_core::home::{Device, Home, May};
        let bench = bench();
        let door = Device {
            id: "lock.front_door".into(),
            name: "Front door".into(),
            may: May::Use,
            ..Device::default()
        };
        let home = Home {
            // Nothing listens there, and no token is saved.
            url: "http://127.0.0.1:9".into(),
            devices: vec![door],
            ..Home::default()
        };
        home.save(&bench.paths.home).unwrap();
        let brain = Scripted(&[]);
        let updates = play(&bench, &brain, |send| async move {
            for text in [
                "unlock the front door",
                "no",
                "unlock the front door",
                "yes",
            ] {
                send.send(Command::Send(text.into())).unwrap();
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
            send.send(Command::Quit).unwrap();
        })
        .await;
        let said: Vec<String> = chat(&updates)
            .into_iter()
            .filter_map(|e| match e {
                ChatEvent::Bot { text } => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(said.len(), 4, "{said:?}");
        assert!(
            said[0].ends_with('?') && said[0].contains("Front door"),
            "{said:?}"
        );
        assert_eq!(said[1], "Okay, I'll leave it.");
        assert!(
            said[3].contains("token"),
            "tried only after the yes: {said:?}"
        );
    }

    #[tokio::test]
    async fn the_pet_reacts_to_the_house() {
        use crate::home::Noticed;
        let bench = bench();
        let brain = Scripted(&[]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Home(Noticed::Cold(true))).unwrap();
            send.send(Command::Home(Noticed::Doorbell)).unwrap();
            send.send(Command::Home(Noticed::LaundryDone)).unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Dnd(true)).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Home(Noticed::Doorbell)).unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        assert!(updates
            .iter()
            .any(|u| matches!(u, Update::Face(view) if view.cold)));
        let chat = chat(&updates);
        assert_eq!(chat.iter().filter(|e| **e == ChatEvent::Noticed).count(), 2);
        let said = |e: &&ChatEvent| matches!(e, ChatEvent::Bot { text } if text == "Someone's at the door.");
        assert_eq!(chat.iter().filter(said).count(), 1, "not in do-not-disturb");
        assert!(chat
            .iter()
            .any(|e| matches!(e, ChatEvent::Note { text } if text.contains("doorbell rang"))));
        assert!(chat
            .iter()
            .any(|e| matches!(e, ChatEvent::Envelope { what, .. } if what == "laundry")));
    }

    #[tokio::test]
    async fn calendar_questions_are_answered_without_a_brain() {
        let mut bench = bench();
        let brain = Scripted(&[]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Send("what my next cal event".into()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let said = chat(&updates);
        assert!(
            said.iter().any(|e| matches!(e, ChatEvent::Bot { text }
            if text.contains("I don't know your calendar yet"))),
            "{said:?}"
        );

        let file = bench.paths.home.join("cal.ics");
        let today = chrono::Local::now().date_naive();
        std::fs::write(
            &file,
            format!(
                "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:a\r\n\
                 DTSTART;VALUE=DATE:{}\r\nSUMMARY:Holiday\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
                today.format("%Y%m%d")
            ),
        )
        .unwrap();
        bench.config.brief.calendar_from = alwaysbot_core::brief::CalendarFrom::Files;
        bench.config.brief.calendar_files = file.display().to_string();
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Send("what's on my calendar today?".into()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        assert!(
            chat.iter().any(|e| matches!(e, ChatEvent::Bot { text }
            if text == "You have 1 event today.")),
            "{chat:?}"
        );
        assert!(chat
            .iter()
            .any(|e| matches!(e, ChatEvent::Shown { text } if text == "All day: Holiday")));
    }

    #[tokio::test]
    async fn watches_are_listed_and_stopped_without_a_brain() {
        let bench = bench();
        alwaysbot_core::watches::Watches::update(
            &bench.paths.home.join(alwaysbot_core::watches::FILE),
            |w| {
                w.add(alwaysbot_core::watches::Watch::mail(
                    Some("Dana"),
                    "d@x.com",
                    "t",
                    0,
                ))
            },
        )
        .unwrap()
        .unwrap();
        let brain = Scripted(&[]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Send("what are you watching?".into()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Send("stop watching mail from Dana".into()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Send(
                "alert me when an email arrives from Sam".into(),
            ))
            .unwrap();
            tokio::time::sleep(Duration::from_millis(600)).await;
            send.send(Command::Send(
                "alert me 10 minutes before my meetings".into(),
            ))
            .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        assert!(
            chat.iter().any(|e| matches!(e, ChatEvent::Shown { text }
            if text == "1. mail from Dana (d@x.com), every 5 min")),
            "{chat:?}"
        );
        assert!(chat.iter().any(|e| matches!(e, ChatEvent::Bot { text }
            if text == "Okay, I stopped watching for mail from Dana.")));
        // No calendar is set up here.
        assert!(
            chat.iter().any(|e| matches!(e, ChatEvent::Bot { text }
            if text.contains("I don't know your calendar yet"))),
            "{chat:?}"
        );
        // No mail program is set up here, so it says how.
        assert!(
            chat.iter().any(|e| matches!(e, ChatEvent::Bot { text }
            if text.contains("alwaysbot mcp add"))),
            "{chat:?}"
        );
        assert!(alwaysbot_core::watches::Watches::load(
            &bench.paths.home.join(alwaysbot_core::watches::FILE)
        )
        .watches
        .is_empty());
    }

    #[tokio::test]
    async fn a_brief_due_while_the_user_is_around_is_given_at_once() {
        let bench = brief_bench();
        let brain = Scripted(&[]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Brief { asked: false }).unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        assert!(chat.iter().any(is_brief_line), "{chat:?}");
        assert!(!chat
            .iter()
            .any(|e| matches!(e, ChatEvent::Envelope { what, .. } if what == "brief")));
    }

    #[tokio::test]
    async fn a_summary_goes_on_the_sheet_whole_and_only_one_line_is_said() {
        static REPLIES: [&str; 1] =
            ["[neutral] # Trip plan\n\n- Leave **Friday** at eight\n- Bring the camp stove"];
        let bench = bench();
        let brain = Scripted(&REPLIES);
        let file = Handed::new(
            handed::Kind::File {
                name: "trip.md".to_string(),
            },
            "- socks\n- tent",
        )
        .unwrap();
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Catch(file)).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Choose("summarize".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        let said: Vec<_> = chat
            .iter()
            .filter_map(|e| match e {
                ChatEvent::Bot { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(said, ["Here it is, on the Info Sheet."], "{chat:?}");
        assert!(chat.contains(&ChatEvent::Sheet {
            title: "Summary of trip.md".to_string()
        }));
        let sheet: String = chat
            .iter()
            .filter_map(|e| match e {
                ChatEvent::SheetText { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            sheet,
            "# Trip plan\n\n- Leave **Friday** at eight\n- Bring the camp stove"
        );
    }

    #[tokio::test]
    async fn what_is_said_while_holding_something_is_about_it() {
        let bench = bench();
        let brain = Scripted(&["[neutral] Four digits."]);
        let text = Handed::new(handed::Kind::Text, "the gate code is 4411").unwrap();
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Catch(text.clone())).unwrap();
            send.send(Command::Choose("remember".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Catch(text)).unwrap();
            send.send(Command::Send("how long is it?".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        // On the card, and not again in a note.
        assert!(chat.iter().any(|e| matches!(e, ChatEvent::Card(card)
            if card.big == "Remembered" && card.small == "the gate code is 4411")));
        assert!(!chat
            .iter()
            .any(|e| matches!(e, ChatEvent::Note { text } if text.starts_with("remembered"))));
        assert_eq!(bench.memory.facts(10).unwrap().len(), 1);
        assert!(chat.contains(&ChatEvent::You {
            text: "how long is it? (about this text)".to_string()
        }));
    }

    #[tokio::test]
    async fn slash_clear_empties_the_chat_and_skips_the_brain() {
        let bench = bench();
        bench.memory.add_turn("old", Role::User, "hi").unwrap();
        bench.memory.add_turn("old", Role::Bot, "hello").unwrap();
        // A brain with nothing to say: the answer must come from the bot.
        let brain = Scripted(&[]);
        let updates = play(&bench, &brain, |send| async move {
            send.send(Command::Send("/clear".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;

        let chat = chat(&updates);
        assert_eq!(chat[0], ChatEvent::Clear);
        assert_eq!(
            chat[1],
            ChatEvent::You {
                text: "/clear".to_string()
            }
        );
        assert!(
            matches!(&chat[2], ChatEvent::Bot { text } if text.starts_with("Fresh start!")),
            "{chat:?}"
        );
        assert_eq!(chat.last(), Some(&ChatEvent::Done));
        assert!(bench.memory.recent_turns(10).unwrap().is_empty());
    }

    fn link(
        bench: &Bench,
        heard: &'static str,
        sentence_takes: Duration,
    ) -> (VoiceLink, UnboundedSender<VoiceInput>, RecordingSynth) {
        let synth = RecordingSynth::default();
        let (link, microphone) = VoiceLink::from_parts(
            Box::new(MarkerWake),
            Box::new(FixedTranscriber(heard)),
            Box::new(synth.clone()),
            Box::new(PausingPlayer(sentence_takes)),
            &bench.config,
        );
        (link, microphone, synth)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_spoken_question_is_answered_out_loud() {
        let mut bench = bench();
        bench.config.bot.follow_up = false;
        bench.config.voice.silence_seconds = 0.2;
        let (link, microphone, synth) = link(&bench, " good morning ", Duration::ZERO);
        let brain = Scripted(&["[happy] Hello there! ", "I am glad you stopped by."]);
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            for frame in spoken_request() {
                microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
            }
            tokio::time::sleep(Duration::from_millis(1000)).await;
            send.send(Command::ToggleMute).unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;

        let chat = chat(&updates);
        assert_eq!(
            chat[0],
            ChatEvent::You {
                text: "good morning".to_string()
            }
        );
        assert_eq!(chat.last(), Some(&ChatEvent::Done));
        assert_eq!(synth.said(), ["Hello there!", "I am glad you stopped by."]);

        let faces = faces(&updates);
        let voice = faces[0].voice.as_ref().unwrap();
        assert_eq!(voice.wake_phrase.as_deref(), Some("hey pixel"));
        assert!(voice.voiced);
        assert!(!voice.muted);
        assert!(faces.iter().any(|f| f.mood == "listening" && f.stoppable));
        assert!(faces.iter().any(|f| f.mood == "thinking"));
        assert!(faces.last().unwrap().voice.as_ref().unwrap().muted);
        assert_eq!(bench.memory.recent_turns(10).unwrap().len(), 2);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_spoken_request_answered_without_the_brain_ends_the_thinking() {
        // Said out loud, and typed back only while do-not-disturb is on.
        for quiet in [false, true] {
            for heard in ["Show canvas.", "what have you done today?"] {
                let mut bench = bench();
                bench.config.voice.silence_seconds = 0.2;
                let takes = Duration::from_millis(100);
                let (link, microphone, synth) = link(&bench, heard, takes);
                let updates = play_with(&bench, &Stuck, Some(link), |send| async move {
                    let mut request = spoken_request().into_iter();
                    microphone
                        .send(VoiceInput::Frame(request.next().unwrap()))
                        .ok()
                        .unwrap();
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    if quiet {
                        send.send(Command::ToggleDnd).unwrap();
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    for frame in request {
                        microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
                    }
                    tokio::time::sleep(Duration::from_millis(1000)).await;
                    send.send(Command::Quit).unwrap();
                })
                .await;
                let chat = chat(&updates);
                assert!(
                    chat.iter().any(|e| matches!(e, ChatEvent::Bot { .. })),
                    "{heard}: {chat:?}"
                );
                assert_eq!(synth.said().is_empty(), quiet, "{heard}");
                let faces = faces(&updates);
                assert!(faces.iter().any(|f| f.mood == "listening"), "{heard}");
                let last = faces.last().unwrap();
                assert_ne!(last.mood, "thinking", "{heard}, quiet: {quiet}");
                assert!(!last.stoppable, "{heard}, quiet: {quiet}");
            }
        }
    }

    /// Understands each utterance as the next of its lines.
    struct Lines(std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<&'static str>>>);

    impl alwaysbot_audio::Transcriber for Lines {
        fn transcribe(&mut self, _: &[f32]) -> Result<String, alwaysbot_audio::AudioError> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_default()
                .to_string())
        }
    }

    /// Asks out loud with the wake word, then says `then` in the follow-up
    /// window without it; returns what reached the chat as the user's.
    async fn ask_then_say(then: &'static str, check: bool) -> Vec<String> {
        ask_then_say_waiting(then, check, Duration::from_millis(800)).await
    }

    async fn ask_then_say_waiting(then: &'static str, check: bool, wait: Duration) -> Vec<String> {
        ask_then_say_events(then, check, wait)
            .await
            .into_iter()
            .filter_map(|event| match event {
                ChatEvent::You { text } => Some(text),
                _ => None,
            })
            .collect()
    }

    async fn ask_then_say_events(
        then: &'static str,
        check: bool,
        wait: Duration,
    ) -> Vec<ChatEvent> {
        let mut bench = bench();
        bench.config.voice.silence_seconds = 0.2;
        bench.config.voice.check_follow_up = check;
        let lines = ["what's the weather tomorrow", then];
        let (link, microphone) = VoiceLink::from_parts(
            Box::new(MarkerWake),
            Box::new(Lines(std::sync::Arc::new(std::sync::Mutex::new(
                lines.into(),
            )))),
            Box::new(RecordingSynth::default()),
            Box::new(PausingPlayer(Duration::ZERO)),
            &bench.config,
        );
        let brain = Scripted(&["[happy] Sunny tomorrow in Lisbon, about 18 degrees."]);
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            for frame in spoken_request() {
                microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
            }
            tokio::time::sleep(Duration::from_millis(600)).await;
            // The follow-up window: speech, no wake word.
            let mut said = vec![vec![0.0; FRAME]; 4];
            said.extend(std::iter::repeat_n(vec![0.5; FRAME], 5));
            said.extend(std::iter::repeat_n(vec![0.0; FRAME], 5));
            for frame in said {
                microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            // Three seconds of quiet: nobody finishes a fragment.
            for _ in 0..31 {
                microphone
                    .send(VoiceInput::Frame(vec![0.0; FRAME]))
                    .ok()
                    .unwrap();
            }
            tokio::time::sleep(wait).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        chat(&updates)
    }

    /// A plain model at home, which may start early.
    #[derive(Default)]
    struct AtHome {
        started: std::sync::atomic::AtomicUsize,
        asked: std::sync::atomic::AtomicUsize,
    }

    #[async_trait::async_trait]
    impl Brain for AtHome {
        fn name(&self) -> &str {
            "at-home"
        }
        fn can_start_early(&self) -> bool {
            true
        }
        async fn start_early(
            &self,
            request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<alwaysbot_brain::Answer, BrainError> {
            self.started
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let answer = self.answer(request, sink).await;
            self.asked.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            answer
        }
        async fn reply(
            &self,
            _: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = sink.send("[happy] Why did the crab blush?".to_string());
            Ok("[happy] Why did the crab blush?".to_string())
        }
    }

    /// Says one request with the wake word at the pace of real talk;
    /// returns how often an answer was started early, how often the brain
    /// was asked the usual way, and what the bot said.
    async fn say_slowly(start_early: bool) -> (usize, usize, Vec<String>) {
        let mut bench = bench();
        bench.config.bot.follow_up = false;
        bench.config.voice.start_early = start_early;
        let (mut link, microphone, synth) = link(&bench, "tell me a joke", Duration::ZERO);
        link.set_recognize_ahead(true, false);
        let brain = AtHome::default();
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            let mut frames = spoken_request();
            frames.extend(std::iter::repeat_n(vec![0.0; FRAME], 8));
            for frame in frames {
                microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
            tokio::time::sleep(Duration::from_millis(600)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        let you = chat
            .iter()
            .filter(|e| matches!(e, ChatEvent::You { .. }))
            .count();
        assert_eq!(you, 1, "{chat:?}");
        assert_eq!(bench.memory.recent_turns(10).unwrap().len(), 2);
        let count =
            |n: &std::sync::atomic::AtomicUsize| n.load(std::sync::atomic::Ordering::SeqCst);
        (count(&brain.started), count(&brain.asked), synth.said())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_answer_begun_in_the_pause_is_said_once_the_user_is_done() {
        let (started, _, said) = say_slowly(true).await;
        assert_eq!(started, 1);
        assert_eq!(said, ["Why did the crab blush?"]);
        let (started, asked, said) = say_slowly(false).await;
        assert_eq!((started, asked), (0, 1));
        assert_eq!(said, ["Why did the crab blush?"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn being_told_it_was_not_meant_gets_a_word_of_sorry_not_an_argument() {
        let chat =
            ask_then_say_events("I was not talking to you", true, Duration::from_millis(800)).await;
        let said: Vec<&str> = chat
            .iter()
            .filter_map(|event| match event {
                ChatEvent::Bot { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            said,
            [
                "Sunny tomorrow in Lisbon, about 18 degrees.",
                "Sorry, I'll wait for my name."
            ],
            "{chat:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn talk_to_someone_else_after_a_reply_is_not_answered() {
        let heard = ask_then_say("Honey, where did you put my keys?", true).await;
        assert_eq!(heard, ["what's the weather tomorrow"]);
        // Turned off, the window takes whatever is said, as before.
        let heard = ask_then_say("Honey, where did you put my keys?", false).await;
        assert_eq!(
            heard,
            [
                "what's the weather tomorrow",
                "Honey, where did you put my keys?"
            ]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_start_of_a_sentence_heard_without_the_wake_word_is_not_answered() {
        // "And..." on its own, as overheard.
        let heard = ask_then_say("And...", true).await;
        assert_eq!(heard, ["what's the weather tomorrow"]);
        // A start that passed the check but was never finished.
        let wait = Duration::from_millis(800);
        let heard = ask_then_say_waiting("Can you...", true, wait).await;
        assert_eq!(heard, ["what's the weather tomorrow"]);
        // Turned off, it is answered as before.
        let heard = ask_then_say_waiting("Can you...", false, wait).await;
        assert_eq!(heard, ["what's the weather tomorrow", "Can you..."]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_follow_up_for_the_bot_is_still_answered() {
        let heard = ask_then_say("What about Saturday?", true).await;
        assert_eq!(
            heard,
            ["what's the weather tomorrow", "What about Saturday?"]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn after_offering_to_summarize_it_listens_and_a_yes_summarizes() {
        static REPLIES: [&str; 1] = ["[neutral] # Trip\n\n- tent"];
        let mut bench = bench();
        bench.config.bot.follow_up = false;
        bench.config.voice.silence_seconds = 0.2;
        let (link, microphone, synth) = link(&bench, " Yes, please. ", Duration::ZERO);
        let brain = Scripted(&REPLIES);
        let file = Handed::new(
            handed::Kind::File {
                name: "trip.md".to_string(),
            },
            "- tent",
        )
        .unwrap();
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            send.send(Command::Catch(file)).unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            // No wake word: the bot asked, so it listens.
            for frame in spoken_request().into_iter().skip(1) {
                microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
            }
            tokio::time::sleep(Duration::from_millis(1000)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        assert_eq!(
            synth.said().first().map(String::as_str),
            Some("Got it. Shall I summarize it?")
        );
        assert!(
            chat.contains(&ChatEvent::You {
                text: "Summarize trip.md".to_string()
            }),
            "{chat:?}"
        );
        assert!(chat
            .iter()
            .any(|e| matches!(e, ChatEvent::SheetText { text } if text.contains("tent"))));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn on_a_call_the_bot_neither_listens_nor_speaks_and_comes_back_after() {
        let mut bench = bench();
        bench.config.bot.follow_up = false;
        bench.config.voice.silence_seconds = 0.2;
        let (link, microphone, synth) = link(&bench, " good morning ", Duration::ZERO);
        let brain = Scripted(&["[happy] Typed hello. "]);
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            send.send(Command::Call(Some("zoom".to_string()))).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            // What is said on the call is not for the bot.
            for frame in spoken_request() {
                microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
            }
            send.send(Command::Talk).unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            // Typing still works, and the answer is only shown.
            send.send(Command::Send("hello".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
            send.send(Command::Call(None)).unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;

        let chat = chat(&updates);
        assert!(
            !chat
                .iter()
                .any(|e| matches!(e, ChatEvent::You { text } if text == "good morning")),
            "{chat:?}"
        );
        assert!(chat.contains(&ChatEvent::Bot {
            text: "Typed hello.".to_string()
        }));
        assert!(synth.said().is_empty(), "nothing said out loud on a call");
        let notes: Vec<&str> = chat
            .iter()
            .filter_map(|e| match e {
                ChatEvent::Note { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(notes[0].contains("on a call (zoom)"), "{notes:?}");
        assert!(notes
            .iter()
            .any(|n| n.starts_with("muted while you're on a call")));
        assert!(notes.contains(&"the call is over; I'm listening again"));

        let faces = faces(&updates);
        assert!(faces
            .iter()
            .any(|f| f.call.as_deref() == Some("zoom") && !f.voice.as_ref().unwrap().muted));
        assert!(!faces.iter().any(|f| f.mood == "listening"));
        assert_eq!(faces.last().unwrap().call, None);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn over_a_video_only_questions_asked_out_loud_are_answered_out_loud() {
        let mut bench = bench();
        bench.config.bot.follow_up = false;
        bench.config.voice.silence_seconds = 0.2;
        let (link, microphone, synth) = link(&bench, " how far is the moon ", Duration::ZERO);
        let brain = Scripted(&["[happy] Answer. "]);
        let video = Media {
            music: false,
            video: true,
        };
        let synth_seen = synth.clone();
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            send.send(Command::Media(video)).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Send("hello".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert!(synth_seen.said().is_empty(), "a typed answer is only shown");
            for frame in spoken_request() {
                microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
            }
            tokio::time::sleep(Duration::from_millis(1000)).await;
            send.send(Command::Media(Media::default())).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        assert_eq!(
            synth.said(),
            ["Answer."],
            "asked out loud, answered out loud"
        );
        let faces = faces(&updates);
        assert!(faces.iter().any(|f| f.watching_video && !f.dance_to_music));
        assert!(!faces.last().unwrap().watching_video);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn music_tells_the_pet_to_dance_unless_turned_off() {
        let music = Media {
            music: true,
            video: false,
        };
        let mut bench = bench();
        let updates = play_with(&bench, &Scripted(&[]), None, |send| async move {
            send.send(Command::Media(music)).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        assert!(faces(&updates).last().unwrap().dance_to_music);

        bench.config.bot.pet_music = false;
        let updates = play_with(&bench, &Scripted(&[]), None, |send| async move {
            send.send(Command::Media(music)).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        assert!(!faces(&updates).iter().any(|f| f.dance_to_music));
    }

    fn mic_updates(updates: &[Update]) -> (usize, Vec<mictest::Outcome>) {
        let levels = updates
            .iter()
            .filter(|u| matches!(u, Update::MicLevel(level) if level.level > 0.0))
            .count();
        let outcomes = updates
            .iter()
            .filter_map(|u| match u {
                Update::MicHeard(outcome) => Some(outcome.clone()),
                _ => None,
            })
            .collect();
        (levels, outcomes)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_microphone_test_runs_on_the_faces_own_stream() {
        let mut bench = bench();
        bench.config.voice.silence_seconds = 0.2;
        let (link, microphone, _synth) = link(&bench, " testing one two ", Duration::ZERO);
        let brain = Scripted(&["Never asked."]);
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            send.send(Command::MicTest(true)).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            // Even the wake word only moves the meter during the test.
            for frame in spoken_request() {
                microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let (levels, outcomes) = mic_updates(&updates);
        assert!(levels > 0);
        assert_eq!(
            outcomes,
            [mictest::Outcome::Heard {
                text: "testing one two".to_string()
            }]
        );
        assert!(chat(&updates).is_empty(), "nothing went to the brain");
        assert!(faces(&updates).iter().all(|f| f.mood != "listening"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_wake_word_can_be_taught_from_three_of_five_recordings() {
        let bench = bench();
        let (link, microphone, _synth) = link(&bench, "never recognized", Duration::ZERO);
        let brain = Scripted(&["Never asked."]);
        // Something like a voice: a tone that wavers, different each time.
        let said = |take: usize| -> Vec<Vec<f32>> {
            (0..8)
                .map(|n| {
                    (0..FRAME)
                        .map(|i| {
                            let t = (n * FRAME + i) as f32 / 16_000.0;
                            let pitch = 220.0 + 40.0 * (t * 3.0).sin() + take as f32 * 5.0;
                            0.3 * (t * pitch * std::f32::consts::TAU).sin()
                        })
                        .collect()
                })
                .collect()
        };
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            for take in 0..3 {
                send.send(Command::WakeRecord { first: take == 0 }).unwrap();
                tokio::time::sleep(Duration::from_millis(50)).await;
                microphone
                    .send(VoiceInput::Frame(vec![0.0; FRAME]))
                    .ok()
                    .unwrap();
                for frame in said(take) {
                    microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
                send.send(Command::MicTest(false)).unwrap();
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            send.send(Command::WakeFinish).unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let (_, outcomes) = mic_updates(&updates);
        let took: Vec<_> = outcomes
            .iter()
            .filter_map(|o| match o {
                mictest::Outcome::Took { taken, needed } => Some((*taken, *needed)),
                _ => None,
            })
            .collect();
        // Five are asked for; three is enough to finish early.
        assert_eq!(took, [(1, 5), (2, 5), (3, 5)], "{outcomes:?}");
        assert!(
            matches!(outcomes.last(), Some(mictest::Outcome::WakeSaved { phrase, .. }) if phrase.contains("hey")),
            "{outcomes:?}"
        );
        assert!(bench.paths.wake_model(&bench.config).exists());
        assert!(
            chat(&updates)
                .iter()
                .all(|event| !matches!(event, ChatEvent::You { .. })),
            "nothing went to the brain"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn stop_ends_the_microphone_test_with_what_was_said() {
        let bench = bench();
        let (link, microphone, _synth) = link(&bench, " what I said ", Duration::ZERO);
        let brain = Scripted(&["Never asked."]);
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            // Stopped before saying anything: says what to check.
            send.send(Command::MicTest(true)).unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            microphone
                .send(VoiceInput::Frame(vec![0.0; FRAME]))
                .ok()
                .unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::MicTest(false)).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            // Stopped while talking: what was said is recognized.
            send.send(Command::MicTest(true)).unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            microphone
                .send(VoiceInput::Frame(vec![0.0; FRAME]))
                .ok()
                .unwrap();
            microphone
                .send(VoiceInput::Frame(vec![0.3; FRAME]))
                .ok()
                .unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::MicTest(false)).unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            // After Stop the microphone serves the wake word again.
            for frame in spoken_request() {
                microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let (_, outcomes) = mic_updates(&updates);
        assert_eq!(outcomes.len(), 2, "{outcomes:?}");
        assert!(
            matches!(&outcomes[0], mictest::Outcome::Nothing { advice } if advice.contains("silence")),
            "{outcomes:?}"
        );
        assert_eq!(
            outcomes[1],
            mictest::Outcome::Heard {
                text: "what I said".to_string()
            }
        );
        let hearing = updates
            .iter()
            .any(|u| matches!(u, Update::MicLevel(level) if level.hearing));
        assert!(hearing, "the window is told the user is being heard");
        assert!(faces(&updates).iter().any(|f| f.mood == "listening"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn without_a_voice_the_test_opens_its_own_stream_even_without_whisper() {
        let bench = bench();
        let brain = Scripted(&["Never asked."]);
        let updates = play_with(&bench, &brain, None, |send| async move {
            send.send(Command::MicTest(true)).unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let (_, outcomes) = mic_updates(&updates);
        // There is no Whisper model in the test's home, and the meter
        // still runs: the test records, or says what is wrong with the
        // microphone (machines without one), but never asks for Whisper.
        assert!(outcomes.len() <= 1, "{outcomes:?}");
        assert!(
            !outcomes.iter().any(
                |o| matches!(o, mictest::Outcome::Failed { error } if error.contains("Whisper"))
            ),
            "{outcomes:?}"
        );
    }

    /// Understands each utterance as the next of the given texts.
    struct InTurn(std::sync::Mutex<std::collections::VecDeque<&'static str>>);

    impl alwaysbot_audio::Transcriber for InTurn {
        fn transcribe(&mut self, _: &[f32]) -> Result<String, alwaysbot_audio::AudioError> {
            let mut texts = self.0.lock().unwrap();
            Ok(texts.pop_front().unwrap_or_default().to_string())
        }
    }

    fn turn_link(
        bench: &Bench,
        texts: &[&'static str],
    ) -> (VoiceLink, UnboundedSender<VoiceInput>) {
        VoiceLink::from_parts(
            Box::new(MarkerWake),
            Box::new(InTurn(std::sync::Mutex::new(
                texts.iter().copied().collect(),
            ))),
            Box::new(RecordingSynth::default()),
            Box::new(PausingPlayer(Duration::ZERO)),
            &bench.config,
        )
    }

    fn you_said(updates: &[Update]) -> Vec<String> {
        chat(updates)
            .into_iter()
            .filter_map(|event| match event {
                ChatEvent::You { text } => Some(text),
                _ => None,
            })
            .collect()
    }

    /// Sends what the microphone hears.
    fn hear(microphone: &UnboundedSender<VoiceInput>, frames: Vec<Vec<f32>>) {
        for frame in frames {
            microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
        }
    }

    /// Speech without the wake word in front.
    fn no_wake_word() -> Vec<Vec<f32>> {
        spoken_request().into_iter().skip(1).collect()
    }

    fn quiet(seconds: f32) -> Vec<Vec<f32>> {
        let frames = (seconds * 10.0).round() as usize;
        vec![vec![0.0; FRAME]; frames]
    }

    /// What reaches the chat as said when the microphone hears `steps`:
    /// true is a request with the wake word, false speech without it.
    async fn heard_in_turns(texts: &[&'static str], steps: &[bool]) -> Vec<String> {
        let mut bench = bench();
        bench.config.voice.silence_seconds = 0.2;
        let (link, microphone) = turn_link(&bench, texts);
        let brain = Scripted(&["Sunny."]);
        let steps = steps.to_vec();
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            for woke in steps {
                hear(
                    &microphone,
                    if woke {
                        spoken_request()
                    } else {
                        no_wake_word()
                    },
                );
                tokio::time::sleep(Duration::from_millis(800)).await;
            }
            send.send(Command::Quit).unwrap();
        })
        .await;
        you_said(&updates)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn talk_without_the_name_cannot_keep_the_bot_going() {
        let heard = heard_in_turns(
            &[
                "What is the weather today?",
                "What about Saturday?",
                "And Sunday?",
                "And Monday?",
            ],
            &[true, false, false, false],
        )
        .await;
        // Two answers without the name, then it waits for the name.
        assert_eq!(
            heard,
            [
                "What is the weather today?",
                "What about Saturday?",
                "And Sunday?"
            ]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn after_overheard_talk_only_the_name_starts_listening() {
        let heard = heard_in_turns(
            &[
                "What is the weather today?",
                "Honey, where did you put my keys?",
                "What time is it in Tokyo?",
                "What about Saturday?",
            ],
            &[true, false, true, false],
        )
        .await;
        assert_eq!(
            heard,
            ["What is the weather today?", "What time is it in Tokyo?"]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sounds_written_down_as_words_never_reach_the_brain() {
        let heard =
            heard_in_turns(&["What is the weather today?", "*mumbles*"], &[true, false]).await;
        assert_eq!(heard, ["What is the weather today?"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn after_a_spoken_answer_the_user_goes_on_without_the_wake_word() {
        let mut bench = bench();
        bench.config.voice.silence_seconds = 0.2;
        let (link, microphone) = turn_link(
            &bench,
            &[
                "What is the weather today?",
                "And tomorrow?",
                "Thanks, that is all.",
            ],
        );
        let brain = Scripted(&["Sunny."]);
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            hear(&microphone, spoken_request());
            tokio::time::sleep(Duration::from_millis(800)).await;
            // The answer was said: no wake word needed to go on, twice.
            hear(&microphone, no_wake_word());
            tokio::time::sleep(Duration::from_millis(800)).await;
            hear(&microphone, no_wake_word());
            tokio::time::sleep(Duration::from_millis(800)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        assert_eq!(
            you_said(&updates),
            [
                "What is the weather today?",
                "And tomorrow?",
                "Thanks, that is all."
            ]
        );
        // Between the answer and the next question the face listens.
        let faces = faces(&updates);
        let talking = faces.iter().position(|f| f.talking).unwrap();
        assert!(faces[talking..]
            .iter()
            .any(|f| f.mood == "listening" && !f.talking));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn silence_in_the_follow_up_window_goes_back_to_the_wake_word() {
        let mut bench = bench();
        bench.config.voice.silence_seconds = 0.2;
        bench.config.voice.follow_up_seconds = 1.0;
        let (link, microphone) = turn_link(&bench, &["What is the weather today?", "Hello?"]);
        let brain = Scripted(&["Sunny."]);
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            hear(&microphone, spoken_request());
            tokio::time::sleep(Duration::from_millis(800)).await;
            // Nobody says anything for the window and a bit.
            hear(&microphone, quiet(1.6));
            tokio::time::sleep(Duration::from_millis(300)).await;
            // Talk on the radio, without the wake word: not for the bot.
            hear(&microphone, no_wake_word());
            tokio::time::sleep(Duration::from_millis(500)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        assert_eq!(you_said(&updates), ["What is the weather today?"]);
        let faces = faces(&updates);
        let listening = faces.iter().rposition(|f| f.mood == "listening").unwrap();
        assert!(listening < faces.len() - 1, "it stopped listening");
        assert!(faces.last().unwrap().mood != "listening");
        assert!(!chat(&updates)
            .iter()
            .any(|e| matches!(e, ChatEvent::Note { .. })));
    }

    /// Asks with `ask`, then says something without the wake word once the
    /// reply is over: what the bot took in.
    async fn said_after_the_reply<F>(configure: F, ask: Asking) -> Vec<String>
    where
        F: FnOnce(&mut Bench),
    {
        let mut bench = bench();
        bench.config.voice.silence_seconds = 0.2;
        configure(&mut bench);
        let (link, microphone) =
            turn_link(&bench, &["What is the weather today?", "And tomorrow?"]);
        let brain = Scripted(&["Sunny."]);
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            match ask {
                Asking::Typed => send
                    .send(Command::Send("What is the weather today?".to_string()))
                    .unwrap(),
                Asking::Aloud => hear(&microphone, spoken_request()),
                Asking::InDnd => {
                    send.send(Command::ToggleDnd).unwrap();
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    send.send(Command::Talk).unwrap();
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    hear(&microphone, no_wake_word());
                }
                Asking::ThenMute => {
                    hear(&microphone, spoken_request());
                    tokio::time::sleep(Duration::from_millis(150)).await;
                    send.send(Command::ToggleMute).unwrap();
                    tokio::time::sleep(Duration::from_millis(600)).await;
                    send.send(Command::ToggleMute).unwrap();
                }
            }
            tokio::time::sleep(Duration::from_millis(800)).await;
            hear(&microphone, no_wake_word());
            tokio::time::sleep(Duration::from_millis(600)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        you_said(&updates)
    }

    #[derive(Clone, Copy)]
    enum Asking {
        Typed,
        Aloud,
        InDnd,
        ThenMute,
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn no_follow_up_window_after_typing_muting_dnd_or_when_off() {
        let typed = said_after_the_reply(|_| {}, Asking::Typed).await;
        assert_eq!(typed, ["What is the weather today?"]);
        let dnd = said_after_the_reply(|_| {}, Asking::InDnd).await;
        assert_eq!(dnd, ["What is the weather today?"]);
        let muted = said_after_the_reply(|_| {}, Asking::ThenMute).await;
        assert_eq!(muted, ["What is the weather today?"]);
        let off =
            said_after_the_reply(|b| b.config.voice.follow_up_seconds = 0.0, Asking::Aloud).await;
        assert_eq!(off, ["What is the weather today?"]);
        let off = said_after_the_reply(|b| b.config.bot.follow_up = false, Asking::Aloud).await;
        assert_eq!(off, ["What is the weather today?"]);
        // The same, with the window on: answered.
        let on = said_after_the_reply(|_| {}, Asking::Aloud).await;
        assert_eq!(on, ["What is the weather today?", "And tomorrow?"]);
    }

    /// Hears German and says so, as Whisper does with a second language.
    struct HearsGerman;

    impl alwaysbot_audio::Transcriber for HearsGerman {
        fn transcribe(&mut self, _: &[f32]) -> Result<String, alwaysbot_audio::AudioError> {
            Ok("Wie wird das Wetter morgen?".to_string())
        }

        fn heard_language(&self) -> Option<String> {
            Some("de".to_string())
        }
    }

    /// Answers "Sonnig." and keeps what it was asked.
    struct Asked(std::sync::Mutex<Vec<String>>);

    #[async_trait::async_trait]
    impl Brain for Asked {
        fn name(&self) -> &str {
            "asked"
        }

        async fn reply(
            &self,
            request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            self.0.lock().unwrap().push(request.user.clone());
            let _ = sink.send("Sonnig.".to_string());
            Ok("Sonnig.".to_string())
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_brain_hears_which_language_was_spoken() {
        for second in ["de", ""] {
            let mut bench = bench();
            bench.config.voice.silence_seconds = 0.2;
            bench.config.voice.second_language = second.to_string();
            let (link, microphone) = VoiceLink::from_parts(
                Box::new(MarkerWake),
                Box::new(HearsGerman),
                Box::new(RecordingSynth::default()),
                Box::new(PausingPlayer(Duration::ZERO)),
                &bench.config,
            );
            let brain = Asked(std::sync::Mutex::new(Vec::new()));
            let updates = play_with(&bench, &brain, Some(link), |send| async move {
                hear(&microphone, spoken_request());
                tokio::time::sleep(Duration::from_millis(600)).await;
                send.send(Command::Quit).unwrap();
            })
            .await;
            // The chat and memory keep only what was said.
            assert_eq!(you_said(&updates), ["Wie wird das Wetter morgen?"]);
            let asked = brain.0.lock().unwrap();
            assert_eq!(asked.len(), 1);
            assert!(asked[0].contains("Wie wird das Wetter morgen?"));
            assert_eq!(
                asked[0].contains("(I said this in German. Answer in German.)"),
                second == "de",
                "{}",
                asked[0]
            );
            let stored = bench.memory.recent_turns(10).unwrap();
            assert!(!stored[0].text.contains("German"), "{:?}", stored[0]);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_thought_with_a_pause_is_answered_whole() {
        let mut bench = bench();
        bench.config.bot.follow_up = false;
        bench.config.voice.silence_seconds = 0.2;
        let (link, microphone) = turn_link(&bench, &["What is", "the weather tomorrow?"]);
        let brain = Scripted(&["Sunny."]);
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            for frame in spoken_request() {
                microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            // The rest of the thought, after a pause, without the wake word.
            for frame in spoken_request().into_iter().skip(1) {
                microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        assert_eq!(you_said(&updates), ["What is the weather tomorrow?"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_fragment_nobody_finishes_is_answered_as_it_is() {
        let mut bench = bench();
        bench.config.bot.follow_up = false;
        bench.config.voice.silence_seconds = 0.2;
        let (link, microphone) = turn_link(&bench, &["Tell me about the"]);
        let brain = Scripted(&["About what?"]);
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            for frame in spoken_request() {
                microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            // Three seconds of quiet.
            for _ in 0..31 {
                microphone
                    .send(VoiceInput::Frame(vec![0.0; FRAME]))
                    .ok()
                    .unwrap();
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        assert_eq!(you_said(&updates), ["Tell me about the"]);
        assert!(chat(&updates).contains(&ChatEvent::Bot {
            text: "About what?".to_string()
        }));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn push_to_talk_works_with_only_speech_recognition() {
        let mut bench = bench();
        bench.config.bot.follow_up = false;
        bench.config.voice.silence_seconds = 0.2;
        // No wake word and no voice: the bot hears on a key and answers in
        // text.
        let synth = RecordingSynth::default();
        let (mut link, microphone) = VoiceLink::from_parts(
            Box::new(alwaysbot_audio::NoWake),
            Box::new(FixedTranscriber("how far is the moon")),
            Box::new(synth.clone()),
            Box::new(PausingPlayer(Duration::ZERO)),
            &bench.config,
        );
        link.set_abilities(false, false);
        let brain = Scripted(&["Time for tea."]);
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            // The wake word means nothing to it.
            for frame in spoken_request() {
                microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            send.send(Command::Talk).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            for frame in spoken_request().into_iter().skip(1) {
                microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
            }
            tokio::time::sleep(Duration::from_millis(1000)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;

        let chat = chat(&updates);
        assert_eq!(
            chat[0],
            ChatEvent::You {
                text: "how far is the moon".to_string()
            }
        );
        assert!(chat.contains(&ChatEvent::Bot {
            text: "Time for tea.".to_string()
        }));
        assert!(synth.said().is_empty(), "{:?}", synth.said());
        let faces = faces(&updates);
        let voice = faces[0].voice.as_ref().unwrap();
        assert_eq!(voice.wake_phrase, None);
        assert!(!voice.voiced);
        assert_eq!(
            chat.iter()
                .filter(|event| matches!(event, ChatEvent::You { .. }))
                .count(),
            1,
            "{chat:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn slash_text_closes_the_voice_and_replies_are_only_typed() {
        let bench = bench();
        bench.config.save(&bench.paths.config()).unwrap();
        let (link, _microphone, synth) = link(&bench, "unused", Duration::ZERO);
        let brain = Scripted(&["[happy] Typed hello."]);
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            send.send(Command::Send("/text".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Send("hello".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            send.send(Command::Talk).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;

        // The brain never saw /text; it only answered "hello".
        assert_eq!(synth.said(), Vec::<String>::new(), "nothing is spoken");
        let chat = chat(&updates);
        assert!(chat.iter().any(|e| matches!(e,
            ChatEvent::Note { text } if text.starts_with("text-only chat is on"))));
        assert!(chat.iter().any(|e| *e
            == ChatEvent::Bot {
                text: "Typed hello.".to_string()
            }));
        assert!(chat.iter().any(|e| *e
            == ChatEvent::Note {
                text: TEXT_ONLY.to_string()
            }));
        let faces = faces(&updates);
        assert!(faces[0].voice.is_some() && !faces[0].text_only);
        let last = faces.last().unwrap();
        assert!(last.voice.is_none() && last.text_only);
        assert!(Config::load(&bench.paths.config()).unwrap().voice.text_only);
        assert_eq!(bench.memory.recent_turns(10).unwrap().len(), 2);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn text_only_from_the_settings_keeps_the_voice_closed() {
        let mut bench = bench();
        bench.config.voice.text_only = true;
        let (link, _microphone, _synth) = link(&bench, "unused", Duration::ZERO);
        let updates = play_with(&bench, &Scripted(&[]), Some(link), |send| async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let faces = faces(&updates);
        assert!(faces.iter().all(|f| f.voice.is_none() && f.text_only));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn turning_text_only_off_starts_again_for_the_voice() {
        let mut bench = bench();
        bench.config.voice.text_only = true;
        bench.config.save(&bench.paths.config()).unwrap();
        let updates = play(&bench, &Scripted(&[]), |send| async move {
            send.send(Command::TextOnly(Some(true))).unwrap();
            send.send(Command::TextOnly(None)).unwrap();
            // No quit: the engine ends by itself to bring the voice back.
            tokio::time::sleep(Duration::from_millis(300)).await;
        })
        .await;
        let chat = chat(&updates);
        assert!(chat.contains(&ChatEvent::Note {
            text: "text-only chat is on already".to_string()
        }));
        assert!(chat.iter().any(|e| matches!(e,
            ChatEvent::Note { text } if text.starts_with("text-only chat is off"))));
        assert_eq!(
            chat.last(),
            Some(&ChatEvent::Note {
                text: "reload".to_string()
            })
        );
        assert!(!Config::load(&bench.paths.config()).unwrap().voice.text_only);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn talking_over_the_bot_cuts_the_reply_short() {
        let bench = bench();
        // Each sentence takes a second to say, so the bot is still on the
        // first one when the user asks to talk.
        let (link, _microphone, synth) = link(&bench, "never mind", Duration::from_secs(1));
        let brain = Scripted(&["One. ", "Two. ", "Three."]);
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            send.send(Command::Send("count for me".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            send.send(Command::Talk).unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            send.send(Command::Cancel).unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;

        assert_eq!(synth.said(), ["One."]);
        let faces = faces(&updates);
        let talking = faces.iter().position(|f| f.talking).unwrap();
        let listening = faces.iter().position(|f| f.mood == "listening").unwrap();
        assert!(talking < listening);
        // The last command stopped the listening again.
        let last = faces.last().unwrap();
        assert!(!last.stoppable);
        assert_ne!(last.mood, "listening");
    }

    /// What the microphone hears when the user talks over the bot.
    fn talk_over(microphone: &UnboundedSender<VoiceInput>) {
        let frames = std::iter::repeat_n(vec![0.0; FRAME], 3)
            .chain(std::iter::repeat_n(vec![0.3; FRAME], 5));
        for frame in frames {
            microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
        }
    }

    /// Says one sentence, then takes its time with the rest.
    struct SlowSecond;

    #[async_trait::async_trait]
    impl Brain for SlowSecond {
        fn name(&self) -> &str {
            "slow"
        }

        async fn reply(
            &self,
            _request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            let _ = sink.send("One. ".to_string());
            // Long enough to talk over it on a slow, busy machine; the test
            // stops it long before.
            tokio::time::sleep(Duration::from_secs(15)).await;
            let _ = sink.send("Two.".to_string());
            Ok("One. Two.".to_string())
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn talking_over_a_spoken_reply_still_coming_stops_it() {
        let mut bench = bench();
        bench.config.bot.follow_up = false;
        bench.config.voice.silence_seconds = 0.2;
        let (link, microphone, synth) = link(&bench, "stop", Duration::from_secs(2));
        let seen = Seen::default();
        let watch = seen.clone();
        let saying = synth.clone();
        let updates = play_watching(&bench, &SlowSecond, Some(link), &seen, |send| async move {
            for frame in spoken_request() {
                microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
            }
            // Wait for the bot to say "One." while the brain is still on
            // "Two.", however slow this machine is, then talk over it until
            // it listens: on a busy machine the voice may not be playing
            // yet the first time.
            watch.wait_for(|f| f.talking).await;
            while saying.said().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            for _ in 0..50 {
                talk_over(&microphone);
                if watch
                    .waited_for(|f| f.mood == "listening", Duration::from_millis(400))
                    .await
                {
                    break;
                }
            }
            send.send(Command::Cancel).unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;

        assert_eq!(synth.said(), ["One."]);
        let faces = faces(&updates);
        let talking = faces.iter().position(|f| f.talking).unwrap();
        assert!(faces[talking..].iter().any(|f| f.mood == "listening"));
        assert!(chat(&updates).contains(&ChatEvent::Note {
            text: "interrupted".to_string()
        }));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn just_talking_over_the_bot_stops_it() {
        let bench = bench();
        let (link, microphone, synth) = link(&bench, "never mind", Duration::from_secs(1));
        let brain = Scripted(&["One. ", "Two. ", "Three."]);
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            send.send(Command::Send("count for me".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            // A quiet moment, then half a second of the user talking, no
            // wake word.
            talk_over(&microphone);
            tokio::time::sleep(Duration::from_millis(400)).await;
            send.send(Command::Cancel).unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;

        assert_eq!(synth.said(), ["One."]);
        let faces = faces(&updates);
        let talking = faces.iter().position(|f| f.talking).unwrap();
        let listening = faces.iter().position(|f| f.mood == "listening").unwrap();
        assert!(talking < listening);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn talking_over_can_be_turned_off() {
        let mut bench = bench();
        bench.config.voice.talk_over = false;
        let (link, microphone, synth) = link(&bench, "never mind", Duration::from_millis(300));
        let brain = Scripted(&["One. ", "Two. "]);
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            send.send(Command::Send("count for me".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
            for _ in 0..5 {
                microphone
                    .send(VoiceInput::Frame(vec![0.3; FRAME]))
                    .ok()
                    .unwrap();
            }
            tokio::time::sleep(Duration::from_millis(900)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;

        assert_eq!(synth.said(), ["One.", "Two."]);
        assert!(!faces(&updates).iter().any(|f| f.mood == "listening"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn asking_to_talk_drops_a_reply_that_is_still_coming() {
        let bench = bench();
        let (link, _microphone, synth) = link(&bench, "never mind", Duration::ZERO);
        let updates = play_with(&bench, &Stuck, Some(link), |send| async move {
            send.send(Command::Send("are you there?".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Talk).unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;

        assert!(chat(&updates).contains(&ChatEvent::Note {
            text: "interrupted".to_string()
        }));
        assert!(synth.said().is_empty());
        let last = faces(&updates).last().unwrap().clone();
        assert!(!last.busy);
        assert_eq!(last.mood, "listening");
        assert!(bench.memory.recent_turns(10).unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_reload_ends_the_run_so_it_can_start_over() {
        let bench = bench();
        let updates = play(&bench, &Stuck, |send| async move {
            send.send(Command::Reload).unwrap();
        })
        .await;
        assert_eq!(
            updates.last(),
            Some(&Update::Chat(ChatEvent::Note {
                text: "reload".to_string()
            }))
        );
    }

    #[tokio::test]
    async fn a_stuck_reply_can_be_stopped_and_only_one_runs_at_a_time() {
        let bench = bench();
        let updates = play(&bench, &Stuck, |send| async move {
            send.send(Command::Send("first".to_string())).unwrap();
            send.send(Command::Send("second".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
            send.send(Command::Cancel).unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;

        assert_eq!(
            chat(&updates),
            [
                ChatEvent::You {
                    text: "first".to_string()
                },
                ChatEvent::Note {
                    text: "stopped".to_string()
                },
                ChatEvent::Answered {
                    by: "cloud · stuck".to_string(),
                    away: true
                },
                ChatEvent::Done,
            ]
        );
        assert!(!faces(&updates).last().unwrap().busy);
        assert!(bench.memory.recent_turns(10).unwrap().is_empty());
    }

    /// The pet's touch commands: putting it away turns do-not-disturb on
    /// and pulling it out turns it off; a poke with nothing to open
    /// leaves no line in the chat, however often it comes.
    #[tokio::test]
    async fn touch_commands_set_do_not_disturb_and_a_poke_writes_nothing() {
        let bench = bench();
        let updates = play(&bench, &Stuck, |send| async move {
            send.send(Command::Poke).unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
            send.send(Command::Dnd(true)).unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
            send.send(Command::Poke).unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
            send.send(Command::Dnd(false)).unwrap();
            // While a reply is being worked out.
            send.send(Command::Send("hello".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
            send.send(Command::Poke).unwrap();
            send.send(Command::Poke).unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let notes: Vec<String> = chat(&updates)
            .into_iter()
            .filter_map(|event| match event {
                ChatEvent::Note { text } => Some(text),
                _ => None,
            })
            .collect();
        assert!(notes.is_empty(), "{notes:?}");
        let faces = faces(&updates);
        assert!(faces.iter().any(|f| f.dnd.is_some()));
        assert!(faces.last().unwrap().dnd.is_none());
        assert!(!dnd::DndSwitch::load(&bench.paths.dnd()).on);
    }

    #[tokio::test]
    async fn a_missing_wake_word_is_said_once_when_the_page_asks() {
        let bench = bench();
        let hint = crate::voicehint::wanted(
            &bench.paths,
            &bench.config,
            crate::voicehint::Voice::On { hands_free: false },
        );
        let text = hint.clone().unwrap().text;
        let (send, mut commands) = unbounded_channel();
        let mut updates = Vec::new();
        let mut told = crate::voicenews::Told::default();
        let mut desk = crate::agent_calls::Desk::default();
        let engine = run(
            &bench.paths,
            &bench.config,
            Mind {
                brain: &Stuck,
                gate: None,
            },
            &bench.memory,
            None,
            hint,
            &mut told,
            &mut desk,
            &mut commands,
            |update| updates.push(update),
        );
        let script = async move {
            send.send(Command::Refresh).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            send.send(Command::Refresh).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        tokio::join!(engine, script);
        let chat = chat(&updates);
        let shown: Vec<_> = chat
            .iter()
            .filter(|event| matches!(event, ChatEvent::Shown { .. }))
            .collect();
        assert_eq!(shown, vec![&ChatEvent::Shown { text }]);
        assert!(done_follows_shown(&chat));
        // Never again, also after a restart.
        assert_eq!(
            crate::voicehint::wanted(
                &bench.paths,
                &bench.config,
                crate::voicehint::Voice::On { hands_free: false },
            ),
            None
        );
    }

    fn done_follows_shown(chat: &[ChatEvent]) -> bool {
        chat.iter()
            .position(|event| matches!(event, ChatEvent::Shown { .. }))
            .is_some_and(|at| chat.get(at + 1) == Some(&ChatEvent::Done))
    }

    #[tokio::test]
    async fn do_not_disturb_toggles_and_the_face_sleeps() {
        let bench = bench();
        let updates = play(&bench, &Stuck, |send| async move {
            send.send(Command::ToggleDnd).unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
            send.send(Command::Composing(true)).unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
            send.send(Command::Refresh).unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;

        let faces = faces(&updates);
        let asleep = faces.iter().find(|f| f.mood == "asleep").unwrap();
        assert_eq!(asleep.dnd.as_deref(), Some("until you turn it off"));
        // Writing a message gets its attention even then.
        assert!(faces.iter().any(|f| f.mood == "listening"));
        // The refresh sends the same face once more.
        let n = faces.len();
        assert_eq!(faces[n - 1], faces[n - 2]);
        assert!(dnd::DndSwitch::load(&bench.paths.dnd()).on);
    }

    /// A runtime with one tool call waiting until it is answered, and a
    /// brain that replies once it was.
    #[derive(Default)]
    struct Desk {
        decided: std::sync::Mutex<Vec<(String, bool)>>,
    }

    impl Desk {
        fn decisions(&self) -> Vec<(String, bool)> {
            self.decided.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl Gatekeeper for Desk {
        async fn held(&self) -> Result<Vec<Held>, String> {
            if !self.decided.lock().unwrap().is_empty() {
                return Ok(Vec::new());
            }
            Ok(vec![Held {
                id: "h-1".to_string(),
                tool: "set_light".to_string(),
                arguments: vec![("state".to_string(), "on".to_string())],
                after_private: false,
            }])
        }

        async fn decide(&self, id: &str, allow: bool) -> Result<(), String> {
            self.decided.lock().unwrap().push((id.to_string(), allow));
            Ok(())
        }
    }

    /// A brain that answers only after the desk had its answer.
    struct Waits<'a>(&'a Desk);

    #[async_trait::async_trait]
    impl Brain for Waits<'_> {
        fn name(&self) -> &str {
            "waits"
        }

        async fn reply(
            &self,
            _request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            loop {
                if let Some((_, allow)) = self.0.decisions().first() {
                    let text = if *allow {
                        "The light is on."
                    } else {
                        "Fine, I won't."
                    };
                    let _ = sink.send(text.to_string());
                    return Ok(text.to_string());
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    }

    fn asked(updates: &[Update]) -> Option<String> {
        chat(updates).into_iter().find_map(|event| match event {
            ChatEvent::Ask { id, text, to, .. } => {
                assert_eq!(id, "h-1");
                assert_eq!(to, "this computer");
                Some(text)
            }
            _ => None,
        })
    }

    #[tokio::test]
    async fn a_held_tool_call_is_put_to_the_user_and_the_button_answers() {
        let bench = bench();
        let desk = Desk::default();
        let updates = play_gated(
            &bench,
            &Waits(&desk),
            Some(&desk),
            None,
            |send| async move {
                send.send(Command::Send("light on".to_string())).unwrap();
                tokio::time::sleep(Duration::from_millis(1500)).await;
                send.send(Command::Answer {
                    id: "h-1".to_string(),
                    allow: true,
                    always: false,
                })
                .unwrap();
                tokio::time::sleep(Duration::from_millis(300)).await;
                send.send(Command::Quit).unwrap();
            },
        )
        .await;

        assert_eq!(
            asked(&updates).unwrap(),
            "Pixel wants to use set_light with:\n  state: on\nAllow it?"
        );
        assert_eq!(desk.decisions(), [("h-1".to_string(), true)]);
        let chat = chat(&updates);
        assert!(chat.contains(&ChatEvent::Asked {
            id: "h-1".to_string()
        }));
        assert!(chat.contains(&ChatEvent::Bot {
            text: "The light is on.".to_string()
        }));
    }

    #[tokio::test]
    async fn always_is_kept_and_the_tool_is_not_asked_about_again() {
        let bench = bench();
        let desk = Desk::default();
        let updates = play_gated(
            &bench,
            &Waits(&desk),
            Some(&desk),
            None,
            |send| async move {
                send.send(Command::Send("light on".to_string())).unwrap();
                tokio::time::sleep(Duration::from_millis(1500)).await;
                send.send(Command::Send("yes, always".to_string())).unwrap();
                tokio::time::sleep(Duration::from_millis(300)).await;
                send.send(Command::Quit).unwrap();
            },
        )
        .await;
        assert!(asked(&updates).is_some());
        assert_eq!(desk.decisions(), [("h-1".to_string(), true)]);
        assert_eq!(
            Standing::load(&bench.paths.standing_answers()).get("set_light"),
            Some(true)
        );

        // Next time it runs without a question.
        let desk = Desk::default();
        let updates = play_gated(
            &bench,
            &Waits(&desk),
            Some(&desk),
            None,
            |send| async move {
                send.send(Command::Send("light on".to_string())).unwrap();
                tokio::time::sleep(Duration::from_millis(1500)).await;
                send.send(Command::Quit).unwrap();
            },
        )
        .await;
        assert!(asked(&updates).is_none());
        assert_eq!(desk.decisions(), [("h-1".to_string(), true)]);
        assert!(chat(&updates).contains(&ChatEvent::Note {
            text: "Pixel used set_light (you said always)".to_string()
        }));
    }

    #[tokio::test]
    async fn a_request_for_the_canvas_opens_a_sheet_with_its_title() {
        let mut bench = bench();
        // Also with the Info Sheet turned off: they asked for this one.
        bench.config.bot.info_sheet = false;
        let updates = play(
            &bench,
            &Scripted(&["[happy] ", "- [ ] Tent\n", "- [ ] Stove"]),
            |send| async move {
                let ask = "plan a camping trip on the canvas";
                send.send(Command::Send(ask.to_string())).unwrap();
                tokio::time::sleep(Duration::from_millis(500)).await;
                send.send(Command::Quit).unwrap();
            },
        )
        .await;
        let chat = chat(&updates);
        assert!(chat.contains(&ChatEvent::Sheet {
            title: "Plan a camping trip".to_string()
        }));
        let on_it: String = chat
            .iter()
            .filter_map(|event| match event {
                ChatEvent::SheetText { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(on_it, "- [ ] Tent\n- [ ] Stove");
        assert!(updates.iter().any(|update| matches!(
            update,
            Update::Canvas(alwaysbot_core::canvas::ask::Ask::Write { .. })
        )));
    }

    #[tokio::test]
    async fn nothing_is_said_to_be_on_the_canvas_when_no_answer_came() {
        struct Down;
        #[async_trait::async_trait]
        impl Brain for Down {
            fn name(&self) -> &str {
                "down"
            }

            fn reach(&self) -> alwaysbot_core::reach::Reach {
                alwaysbot_core::reach::Reach::ThisComputer
            }

            async fn reply(
                &self,
                _request: &BrainRequest,
                _sink: &UnboundedSender<String>,
            ) -> Result<String, BrainError> {
                Err(BrainError::Unavailable {
                    brain: "down".to_string(),
                    reason: "nothing is listening".to_string(),
                })
            }
        }
        let updates = play(&bench(), &Down, |send| async move {
            send.send(Command::Send("compare tents on the canvas".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        assert!(
            !chat.iter().any(|e| matches!(e, ChatEvent::Bot { .. })),
            "{chat:?}"
        );
        assert!(chat.iter().any(
            |e| matches!(e, ChatEvent::Failed { text } if text.contains("nothing is listening"))
        ));
    }

    #[tokio::test]
    async fn opening_the_canvas_asks_no_brain() {
        use alwaysbot_core::canvas::ask::Ask;
        let updates = play(&bench(), &Stuck, |send| async move {
            send.send(Command::Send("/canvas".to_string())).unwrap();
            send.send(Command::Send("tidy the canvas".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        for ask in [Ask::Open, Ask::Tidy] {
            assert!(updates
                .iter()
                .any(|update| matches!(update, Update::Canvas(asked) if *asked == ask)));
        }
    }

    #[tokio::test]
    async fn a_typed_no_is_an_answer_and_not_a_new_message() {
        let bench = bench();
        let desk = Desk::default();
        let updates = play_gated(
            &bench,
            &Waits(&desk),
            Some(&desk),
            None,
            |send| async move {
                send.send(Command::Send("light on".to_string())).unwrap();
                tokio::time::sleep(Duration::from_millis(1500)).await;
                send.send(Command::Send("hmm".to_string())).unwrap();
                send.send(Command::Send("no, don't".to_string())).unwrap();
                tokio::time::sleep(Duration::from_millis(300)).await;
                send.send(Command::Quit).unwrap();
            },
        )
        .await;

        assert!(asked(&updates).is_some());
        assert_eq!(desk.decisions(), [("h-1".to_string(), false)]);
        let chat = chat(&updates);
        assert!(chat.contains(&ChatEvent::Note {
            text: "answer yes or no first".to_string()
        }));
        assert!(chat.contains(&ChatEvent::Bot {
            text: "Fine, I won't.".to_string()
        }));
    }

    #[tokio::test]
    async fn no_answer_in_time_is_no() {
        let mut bench = bench();
        bench.config.brain.symbiont.ask_seconds = 1;
        let desk = Desk::default();
        let updates = play_gated(
            &bench,
            &Waits(&desk),
            Some(&desk),
            None,
            |send| async move {
                send.send(Command::Send("light on".to_string())).unwrap();
                tokio::time::sleep(Duration::from_millis(2800)).await;
                send.send(Command::Quit).unwrap();
            },
        )
        .await;

        assert!(asked(&updates).is_some());
        assert_eq!(desk.decisions(), [("h-1".to_string(), false)]);
        assert!(chat(&updates).contains(&ChatEvent::Note {
            text: "no answer, so set_light was not used".to_string()
        }));
    }

    #[tokio::test]
    async fn locked_permissions_turn_held_calls_down_without_asking() {
        let bench = bench();
        permissions::apply(&bench.paths.symbiont(), Preset::Locked).unwrap();
        let desk = Desk::default();
        let updates = play_gated(
            &bench,
            &Waits(&desk),
            Some(&desk),
            None,
            |send| async move {
                send.send(Command::Send("light on".to_string())).unwrap();
                tokio::time::sleep(Duration::from_millis(1500)).await;
                send.send(Command::Quit).unwrap();
            },
        )
        .await;

        assert!(asked(&updates).is_none());
        assert_eq!(desk.decisions(), [("h-1".to_string(), false)]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_question_is_asked_out_loud_and_a_spoken_yes_answers_it() {
        let mut bench = bench();
        bench.config.bot.follow_up = false;
        bench.config.voice.silence_seconds = 0.2;
        let (link, microphone, synth) = link(&bench, " Yes, go ahead. ", Duration::ZERO);
        let desk = Desk::default();
        let updates = play_gated(
            &bench,
            &Waits(&desk),
            Some(&desk),
            Some(link),
            |send| async move {
                send.send(Command::Send("light on".to_string())).unwrap();
                tokio::time::sleep(Duration::from_millis(1500)).await;
                // The microphone opened by itself once the question was said.
                for frame in spoken_request()
                    .into_iter()
                    .skip_while(|frame| frame.iter().any(|s| *s > 1.5))
                {
                    microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
                }
                tokio::time::sleep(Duration::from_millis(1500)).await;
                send.send(Command::Quit).unwrap();
            },
        )
        .await;

        assert!(asked(&updates).is_some());
        assert_eq!(synth.said()[0], "May I use set light? Say yes or no.");
        assert_eq!(desk.decisions(), [("h-1".to_string(), true)]);
        assert!(chat(&updates).contains(&ChatEvent::You {
            text: "Yes, go ahead.".to_string()
        }));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_spoken_always_allows_one_call_and_talk_allows_none() {
        for (words, decisions) in [
            (" Yes, always. ", vec![("h-1".to_string(), true)]),
            (" Okay, he always says that. ", Vec::new()),
        ] {
            let mut bench = bench();
            bench.config.bot.follow_up = false;
            bench.config.voice.silence_seconds = 0.2;
            let (link, microphone, _synth) = link(&bench, words, Duration::ZERO);
            let desk = Desk::default();
            let answered = std::sync::Mutex::new(Vec::new());
            let (seen, desk_now) = (&answered, &desk);
            let updates = play_gated(
                &bench,
                &Waits(&desk),
                Some(&desk),
                Some(link),
                |send| async move {
                    send.send(Command::Send("light on".to_string())).unwrap();
                    tokio::time::sleep(Duration::from_millis(1500)).await;
                    for frame in spoken_request()
                        .into_iter()
                        .skip_while(|frame| frame.iter().any(|s| *s > 1.5))
                    {
                        microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
                    }
                    tokio::time::sleep(Duration::from_millis(1500)).await;
                    // Before quitting, which turns a waiting call down.
                    *seen.lock().unwrap() = desk_now.decisions();
                    send.send(Command::Quit).unwrap();
                },
            )
            .await;
            assert!(asked(&updates).is_some());
            assert!(
                chat(&updates).contains(&ChatEvent::You {
                    text: words.trim().to_string()
                }),
                "{words}"
            );
            assert_eq!(*answered.lock().unwrap(), decisions, "{words}");
            let standing = Standing::load(&bench.paths.standing_answers());
            assert_eq!(standing.get("set_light"), None, "{words}");
        }
    }

    // --- Calls from coding agents

    use crate::agent_calls::Incoming;
    use alwaysbot_core::agent_calls::{Call, Caller, How, Settled, Want};

    fn agent_bench() -> Bench {
        let mut bench = bench();
        bench.config.agent_calls.enabled = true;
        bench.config.save(&bench.paths.config()).unwrap();
        bench
    }

    fn agent_call(want: Want) -> (Command, std::sync::mpsc::Receiver<Settled>) {
        let from = Caller {
            name: "Codex".to_string(),
            folder: Some("website".to_string()),
        };
        let (incoming, settled) = Incoming::new(Call { from, want });
        (Command::AgentCall(incoming), settled)
    }

    fn agent_say(text: &str) -> (Command, std::sync::mpsc::Receiver<Settled>) {
        agent_call(Want::Say {
            text: text.to_string(),
        })
    }

    fn agent_ask(choices: &[&str]) -> (Command, std::sync::mpsc::Receiver<Settled>) {
        agent_call(Want::Ask {
            question: "Where should it go?".to_string(),
            choices: choices.iter().map(|c| c.to_string()).collect(),
        })
    }

    /// Waits for how a call ended, for at most ten seconds.
    async fn agent_end(settled: &std::sync::mpsc::Receiver<Settled>) -> Settled {
        for _ in 0..500 {
            match settled.try_recv() {
                Ok(how) => return how,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    tokio::time::sleep(Duration::from_millis(20)).await
                }
                Err(e) => panic!("the call was dropped: {e}"),
            }
        }
        panic!("the call was never settled");
    }

    /// Waits past the quiet moment the bot wants before it takes a call.
    async fn until_taken() {
        tokio::time::sleep(Duration::from_millis(2600)).await;
    }

    fn agent_question(updates: &[Update]) -> Option<String> {
        chat(updates).iter().find_map(|event| match event {
            ChatEvent::Question { id, .. } => Some(id.clone()),
            _ => None,
        })
    }

    /// The id the next call will not have, but the last one has: calls are
    /// numbered across tests, so it is read from the command.
    fn agent_id(command: &Command) -> String {
        match command {
            Command::AgentCall(incoming) => incoming.id().to_string(),
            _ => unreachable!("only for calls"),
        }
    }

    #[tokio::test]
    async fn agents_are_turned_away_until_the_user_lets_them() {
        let bench = bench();
        let updates = play(&bench, &Scripted(&["Hi."]), |send| async move {
            let (call, settled) = agent_say("Done");
            send.send(call).unwrap();
            let Settled::Unavailable { why } = agent_end(&settled).await else {
                panic!("it was let in");
            };
            assert!(why.contains("alwaysbot mcp calls on"), "{why}");
            send.send(Command::Quit).unwrap();
        })
        .await;
        assert!(said_by_bot(&chat(&updates)).is_empty());
    }

    #[tokio::test]
    async fn an_agents_line_and_card_are_shown_with_its_name() {
        let bench = agent_bench();
        let updates = play(&bench, &Scripted(&["Hi."]), |send| async move {
            let (line, said) = agent_say("The tests pass.");
            let (card, shown) = agent_call(Want::Card {
                icon: "check".to_string(),
                big: "42 pass".to_string(),
                small: "2 skipped".to_string(),
            });
            send.send(line).unwrap();
            send.send(card).unwrap();
            let without_voice = Settled::Shown { spoken: false };
            assert_eq!(agent_end(&said).await, without_voice);
            assert_eq!(agent_end(&shown).await, without_voice);
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        assert_eq!(said_by_bot(&chat), ["Codex: The tests pass."]);
        assert!(chat.iter().any(|event| matches!(
            event,
            ChatEvent::Card(card) if card.big == "42 pass" && card.small == "Codex: 2 skipped"
        )));
        // It is no part of the conversation.
        assert!(bench.memory.recent_turns(10).unwrap().is_empty());
        let log = activity::recent(&bench.paths, 10);
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].entry.target.as_deref(), Some("Codex (website)"));
        assert!(!format!("{log:?}").contains("42 pass"));
    }

    #[tokio::test]
    async fn only_the_questions_own_buttons_answer_an_agent() {
        let bench = agent_bench();
        let updates = play(&bench, &Scripted(&["Good."]), |send| async move {
            let (ask, settled) = agent_ask(&["Yes", "No"]);
            let id = agent_id(&ask);
            send.send(ask).unwrap();
            until_taken().await;
            // A "yes" typed in the chat is for the bot.
            send.send(Command::Send("yes".to_string())).unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            assert!(settled.try_recv().is_err());
            send.send(Command::AnswerAgent {
                id,
                text: Some("No".to_string()),
            })
            .unwrap();
            assert_eq!(
                agent_end(&settled).await,
                Settled::Answered {
                    answer: "No".to_string(),
                    how: How::Clicked
                }
            );
            send.send(Command::Quit).unwrap();
        })
        .await;
        let id = agent_question(&updates).expect("the question");
        let chat = chat(&updates);
        assert!(chat.contains(&ChatEvent::Asked { id }));
        assert_eq!(said_by_bot(&chat), ["Good."]);
        assert!(faces(&updates).iter().any(|face| face.asking));
        assert!(!faces(&updates).last().unwrap().asking);
    }

    #[tokio::test]
    async fn own_words_and_not_now_reach_the_agent_too() {
        let bench = agent_bench();
        play(&bench, &Scripted(&["Hi."]), |send| async move {
            for (text, wanted) in [
                (
                    Some(" the blue one "),
                    Settled::Answered {
                        answer: "the blue one".to_string(),
                        how: How::Typed,
                    },
                ),
                (None, Settled::Dismissed),
            ] {
                let (ask, settled) = agent_ask(&[]);
                let id = agent_id(&ask);
                send.send(ask).unwrap();
                until_taken().await;
                send.send(Command::AnswerAgent {
                    id,
                    text: text.map(str::to_string),
                })
                .unwrap();
                assert_eq!(agent_end(&settled).await, wanted);
            }
            send.send(Command::Quit).unwrap();
        })
        .await;
    }

    #[tokio::test]
    async fn with_ask_first_the_user_is_asked_before_a_line_and_always_stands() {
        let bench = agent_bench();
        permissions::apply(&bench.paths.symbiont(), Preset::Ask).unwrap();
        let updates = play(&bench, &Scripted(&["Hi."]), |send| async move {
            let (line, settled) = agent_say("One");
            let id = agent_id(&line);
            send.send(line).unwrap();
            until_taken().await;
            assert!(settled.try_recv().is_err());
            send.send(Command::Answer {
                id,
                allow: true,
                always: true,
            })
            .unwrap();
            assert_eq!(agent_end(&settled).await, Settled::Shown { spoken: false });
            let (line, settled) = agent_say("Two");
            send.send(line).unwrap();
            assert_eq!(agent_end(&settled).await, Settled::Shown { spoken: false });
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        let asks = chat.iter().filter(|event| {
            matches!(event, ChatEvent::Ask { title: Some(title), details, .. }
                if title == "May Codex say something?" && details == &["text: One"])
        });
        assert_eq!(asks.count(), 1);
        assert_eq!(said_by_bot(&chat), ["Codex: One", "Codex: Two"]);
    }

    #[tokio::test]
    async fn in_do_not_disturb_agents_wait_in_envelopes() {
        let bench = agent_bench();
        dnd::DndSwitch::on(None).save(&bench.paths.dnd()).unwrap();
        let updates = play(&bench, &Scripted(&["Hi."]), |send| async move {
            let (line, kept) = agent_say("Done");
            let (ask, settled) = agent_ask(&["Staging"]);
            let (line_id, ask_id) = (agent_id(&line), agent_id(&ask));
            send.send(line).unwrap();
            send.send(ask).unwrap();
            assert_eq!(agent_end(&kept).await, Settled::Kept);
            tokio::time::sleep(Duration::from_millis(400)).await;
            assert!(settled.try_recv().is_err());
            send.send(Command::Open(line_id)).unwrap();
            send.send(Command::Open(ask_id.clone())).unwrap();
            send.send(Command::AnswerAgent {
                id: ask_id,
                text: Some("Staging".to_string()),
            })
            .unwrap();
            assert!(matches!(
                agent_end(&settled).await,
                Settled::Answered { .. }
            ));
            send.send(Command::Quit).unwrap();
        })
        .await;
        let chat = chat(&updates);
        let envelopes: Vec<(&str, bool)> = chat
            .iter()
            .filter_map(|event| match event {
                ChatEvent::Envelope { label, quiet, .. } => Some((label.as_str(), *quiet)),
                _ => None,
            })
            .collect();
        assert_eq!(envelopes, [("From Codex", true), ("Codex asks", true)]);
        assert_eq!(said_by_bot(&chat), ["Codex: Done"]);
    }

    #[tokio::test]
    async fn a_question_nobody_answers_becomes_an_envelope_and_a_withdrawn_one_goes() {
        let mut bench = agent_bench();
        bench.config.brain.symbiont.ask_seconds = 1;
        let updates = play(&bench, &Scripted(&["Hi."]), |send| async move {
            let (ask, settled) = agent_ask(&[]);
            let Command::AgentCall(incoming) = &ask else {
                unreachable!()
            };
            let incoming = incoming.clone();
            send.send(ask).unwrap();
            until_taken().await;
            tokio::time::sleep(Duration::from_millis(1500)).await;
            assert!(settled.try_recv().is_err(), "it is still open");
            incoming.withdraw();
            tokio::time::sleep(Duration::from_millis(400)).await;
            send.send(Command::Quit).unwrap();
        })
        .await;
        let id = agent_question(&updates).unwrap();
        let chat = chat(&updates);
        let at = |wanted: &dyn Fn(&ChatEvent) -> bool| chat.iter().position(wanted).unwrap();
        let away = at(&|e| *e == ChatEvent::Asked { id: id.clone() });
        let carried = at(&|e| matches!(e, ChatEvent::Envelope { id: i, .. } if *i == id));
        let gone = at(&|e| matches!(e, ChatEvent::Opened { id: i, .. } if *i == id));
        assert!(away < carried && carried < gone);
    }

    #[tokio::test]
    async fn the_brain_that_is_answering_cannot_call_the_bot() {
        let mut bench = agent_bench();
        bench.config.brain.kind = alwaysbot_core::config::BrainKind::Codex;
        play(&bench, &Stuck, |send| async move {
            send.send(Command::Send("hello".to_string())).unwrap();
            let (line, settled) = agent_say("Done");
            send.send(line).unwrap();
            assert!(matches!(
                agent_end(&settled).await,
                Settled::Unavailable { .. }
            ));
            send.send(Command::Quit).unwrap();
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_agents_question_is_read_out_and_a_spoken_choice_answers_it() {
        let mut bench = agent_bench();
        bench.config.voice.silence_seconds = 0.2;
        let (link, microphone, synth) = link(&bench, "the first one", Duration::ZERO);
        let updates = play_with(&bench, &Scripted(&["Hi."]), Some(link), |send| async move {
            let (ask, settled) = agent_ask(&["Staging", "Live"]);
            send.send(ask).unwrap();
            until_taken().await;
            for frame in no_wake_word() {
                microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
            }
            assert_eq!(
                agent_end(&settled).await,
                Settled::Answered {
                    answer: "Staging".to_string(),
                    how: How::Spoken
                }
            );
            send.send(Command::Quit).unwrap();
        })
        .await;
        assert_eq!(synth.said(), ["Codex asks: Where should it go?"]);
        assert_eq!(you_said(&updates), ["the first one"]);
        assert!(
            said_by_bot(&chat(&updates)).is_empty(),
            "the brain stayed out"
        );
    }
}
