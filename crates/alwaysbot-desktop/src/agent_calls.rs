//! Calls from coding agents, on the bot's side: [`listen`] takes them from
//! `alwaysbot mcp serve` (`alwaysbot_core::agent_calls` holds the words and
//! rules) and hands each to the engine, whose [`Desk`] shows one at a time
//! once the bot is free, asks first where the permissions say so, and
//! sends the answer back.
//!
//! Only two things answer a question: the question's own buttons or box,
//! and what is said right after the bot read the question out. Anything
//! else typed or said is for the bot, so a "yes" meant for it never
//! answers an agent.

use std::collections::VecDeque;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use alwaysbot_audio::VoiceLink;
use alwaysbot_core::activity::{self, AllowedBy, Entry, Kind};
use alwaysbot_core::agent_calls::{
    self, Allowed, Call, Caller, How, Line, Settled, Want, MAX_ANSWER, OPEN_SECONDS,
};
use alwaysbot_core::approval::{self, Said, Standing};
use alwaysbot_core::paths::Paths;
use alwaysbot_core::presence::{Presence, TICKS_PER_SECOND};
use alwaysbot_core::reply::ReplyEvent;
use alwaysbot_core::{control_channel, Config};

use crate::engine::{local_reply, ChatEvent, Command, Update};

/// How often a waiting caller hears that its call is still open, which is
/// also how the app notices that the caller has gone.
const BEAT: Duration = Duration::from_secs(1);
/// Most calls that wait for the bot to be free.
const MAX_QUEUE: usize = 8;
/// Most calls carried as envelopes.
const MAX_KEPT: usize = 10;
/// How long a card or line has the bubble to itself.
const READ_SECONDS: u64 = 4;
/// Most cards and lines shown in a minute.
const MAX_A_MINUTE: usize = 12;

/// The caller's end of a call.
#[derive(Debug)]
struct Reply {
    answer: Mutex<Option<Sender<Settled>>>,
    gone: AtomicBool,
}

/// A call on its way to the engine. Dropping it unanswered tells the
/// caller so.
#[derive(Debug, Clone)]
pub struct Incoming {
    id: String,
    call: Call,
    reply: Arc<Reply>,
}

impl PartialEq for Incoming {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Incoming {}

impl Incoming {
    pub fn new(call: Call) -> (Incoming, std::sync::mpsc::Receiver<Settled>) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let (answer, settled) = channel();
        let incoming = Incoming {
            id: format!("agent-{}", NEXT.fetch_add(1, Ordering::Relaxed)),
            call,
            reply: Arc::new(Reply {
                answer: Mutex::new(Some(answer)),
                gone: AtomicBool::new(false),
            }),
        };
        (incoming, settled)
    }

    #[cfg(test)]
    pub fn id(&self) -> &str {
        &self.id
    }

    #[cfg(test)]
    pub fn withdraw(&self) {
        self.reply.gone.store(true, Ordering::Relaxed);
    }

    fn settle(&self, how: Settled) {
        if let Some(answer) = self.reply.answer.lock().ok().and_then(|mut a| a.take()) {
            let _ = answer.send(how);
        }
    }

    fn gone(&self) -> bool {
        self.reply.gone.load(Ordering::Relaxed)
    }
}

/// Takes calls for as long as the app runs and hands them to `tell`.
pub fn listen(
    paths: &Paths,
    tell: impl Fn(Command) + Send + Sync + 'static,
) -> std::io::Result<()> {
    control_channel::serve_calls(&agent_calls::socket_path(paths), move |line, out| {
        let Ok(call) = serde_json::from_str::<Call>(line) else {
            // From another version of `alwaysbot mcp serve`.
            let why = "AlwaysBot did not understand the call; are both parts the same version?";
            let _ = send(
                out,
                &Line::Settled(Settled::Unavailable { why: why.into() }),
            );
            return;
        };
        let (incoming, settled) = Incoming::new(call);
        // The answer's sender stays with the engine alone, so an engine that
        // is gone shows here as a closed channel.
        let reply = Arc::downgrade(&incoming.reply);
        tell(Command::AgentCall(incoming));
        loop {
            let line = match settled.recv_timeout(BEAT) {
                Ok(how) => Line::Settled(how),
                Err(RecvTimeoutError::Timeout) => Line::Waiting,
                Err(RecvTimeoutError::Disconnected) => Line::Settled(Settled::Unavailable {
                    why: "AlwaysBot is closing".into(),
                }),
            };
            if send(out, &line).is_err() {
                if let Some(reply) = reply.upgrade() {
                    reply.gone.store(true, Ordering::Relaxed);
                }
                return;
            }
            if matches!(line, Line::Settled(_)) {
                return;
            }
        }
    })
}

fn send(out: &mut dyn Write, line: &Line) -> std::io::Result<()> {
    let mut text = serde_json::to_string(line).map_err(std::io::Error::other)?;
    text.push('\n');
    out.write_all(text.as_bytes())?;
    out.flush()
}

/// What the bot is up to, as far as calls care.
pub struct Scene<'a> {
    pub paths: &'a Paths,
    pub now: u64,
    /// Nothing else is going on: no reply, no recording, no question.
    pub free: bool,
    /// Do not disturb or a call: nothing new is held up.
    pub hold: bool,
    /// Nothing may make a sound.
    pub quiet: bool,
    /// Music or a video plays: its voices could answer for the user, so
    /// the microphone stays shut after a question.
    pub media: bool,
    /// The bot listens, speaks or works out what it heard.
    pub voice_busy: bool,
    /// How long a question is held up before it becomes an envelope.
    pub ask_ticks: u64,
}

/// A call held up in front of the user.
#[derive(Debug)]
struct Held {
    call: Incoming,
    /// The permission to go ahead is asked for, not the agent's question.
    permission: bool,
    until: u64,
    /// The next thing heard is the answer.
    listening: bool,
}

/// A call carried as an envelope.
#[derive(Debug)]
struct Kept {
    call: Incoming,
    /// What let it go ahead, for the activity log once it is shown; `None`
    /// when it was shown before.
    allowed_by: Option<AllowedBy>,
    /// When a question lapses, by the engine's clock.
    expires: u64,
}

/// What came of something heard while a call was held up.
#[derive(Debug, PartialEq, Eq)]
pub enum Heard {
    /// It was for the bot.
    NotMine,
    /// It answered the call.
    Taken,
    /// It should have been an answer, but is none.
    Unclear,
}

/// The calls the engine has in hand. It outlives a restart of the engine
/// (a settings save), and so do the questions on it.
#[derive(Debug, Default)]
pub struct Desk {
    queue: VecDeque<Incoming>,
    held: Option<Held>,
    kept: Vec<Kept>,
    /// When the latest cards and lines were shown.
    shown: VecDeque<u64>,
    /// Nothing new before this tick, so the last one can be read.
    next_at: u64,
}

impl Desk {
    /// Whether the bot holds up a question now.
    pub fn asking(&self) -> bool {
        self.held.is_some()
    }

    /// The engine started over: its clock is back at zero and nobody
    /// listens any more. `was` is the old clock's last tick.
    pub fn restarted(&mut self, was: u64) {
        if let Some(held) = self.held.as_mut() {
            held.until = held.until.saturating_sub(was);
            held.listening = false;
        }
        for kept in &mut self.kept {
            kept.expires = kept.expires.saturating_sub(was);
        }
        self.shown.clear();
        self.next_at = 0;
    }

    /// A new call: turned away at once, or in line. `answering` is the
    /// brain whose reply is running, if any.
    pub fn arrive(
        &mut self,
        mut incoming: Incoming,
        answering: Option<alwaysbot_core::config::BrainKind>,
        paths: &Paths,
        config: &Config,
    ) {
        let no = |why: &str| Settled::Unavailable { why: why.into() };
        // Read afresh: `alwaysbot mcp calls` may have changed it.
        let on = Config::load(&paths.config())
            .map_or(config.agent_calls.enabled, |c| c.agent_calls.enabled);
        if !on {
            incoming.settle(no(
                "calls from coding agents are turned off. The user can turn them on in \
                 AlwaysBot's settings, under Privacy, or with `alwaysbot mcp calls on`",
            ));
            return;
        }
        incoming.call.from = incoming.call.from.clone().checked(&config.bot.name);
        incoming.call.want = match incoming.call.want.clone().checked() {
            Ok(want) => want,
            Err(why) => {
                incoming.settle(Settled::Unavailable { why });
                return;
            }
        };
        if answering.is_some_and(|kind| incoming.call.from.is_brain(kind)) {
            // Most likely the bot's own brain, which would wait for itself.
            incoming.settle(no(
                "AlwaysBot is answering the user right now. If you are answering for it, put \
                 what you want to say in your reply; otherwise try again in a moment",
            ));
        } else if self.queue.len() >= MAX_QUEUE {
            incoming.settle(no("too many calls are waiting already"));
        } else {
            self.queue.push_back(incoming);
        }
    }

    /// Moves the calls along; run on every tick of the engine.
    pub fn tick(
        &mut self,
        scene: &Scene<'_>,
        name: &str,
        presence: &mut Presence,
        voice: &mut Option<VoiceLink>,
        emit: &mut impl FnMut(Update),
    ) {
        self.queue.retain(|call| !call.gone());
        self.kept.retain(|kept| {
            let over = is_question(&kept.call) && scene.now >= kept.expires;
            if over {
                kept.call.settle(Settled::Expired);
            }
            let stays = !over && !(is_question(&kept.call) && kept.call.gone());
            if !stays {
                emit(opened(&kept.call));
            }
            stays
        });
        if let Some(held) = self.held.as_mut() {
            if held.listening && !scene.voice_busy {
                // Nothing was said.
                held.listening = false;
            }
        }
        if let Some(held) = self.held.take_if(|held| held.call.gone()) {
            close(&held, voice, emit);
            emit(note(format!(
                "{} took its question back",
                held.call.call.from.label()
            )));
        }
        if let Some(held) = self.held.take_if(|held| scene.now >= held.until) {
            close(&held, voice, emit);
            if held.permission {
                self.turn_down(scene.paths, &held.call, AllowedBy::NoAnswer);
                held.call.settle(Settled::Refused {
                    why: "the user did not answer whether you may".into(),
                });
            } else {
                // Still open, out of the way.
                self.keep(held.call, None, scene.now, true, emit);
            }
        }
        if self.held.is_none() && scene.free && scene.now >= self.next_at {
            if let Some(call) = self.queue.pop_front() {
                self.start(call, scene, name, presence, voice, emit);
            }
        }
    }

    fn start(
        &mut self,
        incoming: Incoming,
        scene: &Scene<'_>,
        name: &str,
        presence: &mut Presence,
        voice: &mut Option<VoiceLink>,
        emit: &mut impl FnMut(Update),
    ) {
        match agent_calls::allowed(scene.paths, &incoming.call.want) {
            Allowed::No { standing, why } => {
                let by = if standing {
                    AllowedBy::StandingNever
                } else {
                    AllowedBy::Preset("locked".into())
                };
                self.turn_down(scene.paths, &incoming, by);
                incoming.settle(Settled::Refused { why: why.into() });
            }
            Allowed::Ask if scene.hold => incoming.settle(Settled::Unavailable {
                why: "the user is busy (do not disturb or a call) and would have to be asked \
                      first"
                    .into(),
            }),
            Allowed::Ask => {
                self.hold_up(incoming, true, scene, name, presence, voice, emit);
            }
            Allowed::Yes { standing, preset } => {
                let by = if standing {
                    AllowedBy::StandingAlways
                } else {
                    AllowedBy::Preset(preset)
                };
                self.go_ahead(incoming, by, scene, name, presence, voice, emit);
            }
        }
    }

    /// Does what an allowed call wants.
    #[allow(clippy::too_many_arguments)]
    fn go_ahead(
        &mut self,
        incoming: Incoming,
        by: AllowedBy,
        scene: &Scene<'_>,
        name: &str,
        presence: &mut Presence,
        voice: &mut Option<VoiceLink>,
        emit: &mut impl FnMut(Update),
    ) {
        let question = is_question(&incoming);
        if !question {
            self.shown
                .retain(|at| scene.now.saturating_sub(*at) < 60 * TICKS_PER_SECOND);
            if self.shown.len() >= MAX_A_MINUTE {
                incoming.settle(Settled::Unavailable {
                    why: "too many cards and lines in the last minute; send fewer".into(),
                });
                return;
            }
            self.shown.push_back(scene.now);
        }
        if scene.hold {
            self.keep(incoming, Some(by), scene.now, true, emit);
        } else if question {
            log(scene.paths, &incoming, by);
            self.hold_up(incoming, false, scene, name, presence, voice, emit);
        } else {
            log(scene.paths, &incoming, by);
            self.next_at = scene.now + READ_SECONDS * TICKS_PER_SECOND;
            let spoken = show(&incoming.call, scene.quiet, name, presence, voice, emit);
            incoming.settle(Settled::Shown { spoken });
        }
    }

    /// Carries a call as an envelope until the user opens it.
    fn keep(
        &mut self,
        incoming: Incoming,
        allowed_by: Option<AllowedBy>,
        now: u64,
        quiet: bool,
        emit: &mut impl FnMut(Update),
    ) {
        if self.kept.len() >= MAX_KEPT {
            incoming.settle(Settled::Unavailable {
                why: "the user is busy and has several messages from agents waiting already".into(),
            });
            return;
        }
        if !is_question(&incoming) {
            incoming.settle(Settled::Kept);
        }
        let kept = Kept {
            call: incoming,
            allowed_by,
            expires: now + OPEN_SECONDS * TICKS_PER_SECOND,
        };
        emit(envelope(&kept.call, quiet));
        self.kept.push(kept);
    }

    /// Holds up a question: the agent's own, or whether it may go ahead.
    #[allow(clippy::too_many_arguments)]
    fn hold_up(
        &mut self,
        incoming: Incoming,
        permission: bool,
        scene: &Scene<'_>,
        name: &str,
        presence: &mut Presence,
        voice: &mut Option<VoiceLink>,
        emit: &mut impl FnMut(Update),
    ) {
        let from = &incoming.call.from;
        let (event, spoken) = match &incoming.call.want {
            Want::Ask { question, choices } => (
                ChatEvent::Question {
                    id: incoming.id.clone(),
                    from: from.label(),
                    text: question.clone(),
                    choices: choices.clone(),
                },
                format!("{} asks: {question}", from.name),
            ),
            want => {
                let (title, details) = match want {
                    Want::Say { text } => ("say something", vec![format!("text: {text}")]),
                    Want::Card { big, small, .. } => (
                        "show you a card",
                        vec![format!("value: {big}"), format!("line: {small}")],
                    ),
                    Want::Ask { .. } => unreachable!("matched above"),
                };
                (
                    ChatEvent::Ask {
                        id: incoming.id.clone(),
                        text: format!(
                            "{} wants {name} to {title}:\n  {}\nAllow it?",
                            from.label(),
                            details.join("\n  ")
                        ),
                        tool: want.standing_key().unwrap_or_default().to_string(),
                        to: "this computer".to_string(),
                        title: Some(format!("May {} {title}?", from.name)),
                        line: Some(match &from.folder {
                            Some(folder) => format!("a coding agent, working in {folder}"),
                            None => "a coding agent".to_string(),
                        }),
                        offer: None,
                        details,
                    },
                    // Only what AlwaysBot says itself, as for its tools.
                    format!("May {} {title}? Say yes or no.", from.name),
                )
            }
        };
        emit(Update::Chat(event));
        presence.touch();
        let mut listening = false;
        if let Some(link) = voice.as_mut().filter(|link| link.may_ask() && !scene.quiet) {
            if scene.media {
                link.say(&spoken);
                link.reply_done(true, false);
            } else {
                link.ask(&spoken);
                listening = true;
            }
        }
        self.held = Some(Held {
            call: incoming,
            permission,
            until: scene.now + scene.ask_ticks,
            listening,
        });
    }

    /// The user pressed a button of the question or typed in its box:
    /// `answer` is a choice or their own words, `None` puts it away.
    /// Returns whether there was such a question.
    pub fn answered(
        &mut self,
        id: &str,
        answer: Option<&str>,
        voice: &mut Option<VoiceLink>,
        emit: &mut impl FnMut(Update),
    ) -> bool {
        let Some(held) = self
            .held
            .take_if(|held| !held.permission && held.call.id == id)
        else {
            return false;
        };
        close(&held, voice, emit);
        let answer: String = answer.unwrap_or_default().trim().to_string();
        if answer.is_empty() {
            held.call.settle(Settled::Dismissed);
            return true;
        }
        let how = match &held.call.call.want {
            Want::Ask { choices, .. } if choices.contains(&answer) => How::Clicked,
            _ => How::Typed,
        };
        give(&held.call, &answer, how, emit);
        true
    }

    /// The user answered whether the agent may.
    #[allow(clippy::too_many_arguments)]
    pub fn permitted(
        &mut self,
        id: &str,
        said: Said,
        scene: &Scene<'_>,
        name: &str,
        presence: &mut Presence,
        voice: &mut Option<VoiceLink>,
        emit: &mut impl FnMut(Update),
    ) -> bool {
        let Some(held) = self
            .held
            .take_if(|held| held.permission && held.call.id == id)
        else {
            return false;
        };
        close(&held, voice, emit);
        if let Some(key) = held.call.call.want.standing_key().filter(|_| said.stands()) {
            let path = scene.paths.standing_answers();
            let mut standing = Standing::load(&path);
            standing.set(key, said.allows());
            emit(note(match standing.save(&path) {
                Ok(()) => {
                    format!(
                    "{key} are {} without asking from now on; the settings window can change that",
                    if said.allows() { "shown" } else { "turned down" }
                )
                }
                Err(e) => format!("could not keep that answer for next time: {e}"),
            }));
        }
        let by = activity::said_by(said);
        if said.allows() {
            self.go_ahead(held.call, by, scene, name, presence, voice, emit);
        } else {
            self.turn_down(scene.paths, &held.call, by);
            held.call.settle(Settled::Refused {
                why: "the user said no".into(),
            });
        }
        true
    }

    /// Something was heard. Only what is said right after the question
    /// was read out answers it.
    #[allow(clippy::too_many_arguments)]
    pub fn heard(
        &mut self,
        text: &str,
        scene: &Scene<'_>,
        name: &str,
        presence: &mut Presence,
        voice: &mut Option<VoiceLink>,
        emit: &mut impl FnMut(Update),
    ) -> Heard {
        let Some(held) = self.held.as_mut().filter(|held| held.listening) else {
            return Heard::NotMine;
        };
        held.listening = false;
        let text = text.trim();
        let id = held.call.id.clone();
        let unclear = |voice: &mut Option<VoiceLink>, emit: &mut dyn FnMut(Update)| {
            if let Some(link) = voice.as_mut() {
                link.not_understood();
            }
            emit(note(
                "that was not one of the answers; use the buttons".into(),
            ));
            Heard::Unclear
        };
        if !text.is_empty() {
            emit(Update::Chat(ChatEvent::You { text: text.into() }));
        }
        if held.permission {
            let Some(said) = approval::heard_said(text) else {
                return unclear(voice, emit);
            };
            // Nothing comes back from the brain: the talk ends here.
            if let Some(link) = voice.as_mut() {
                link.hush();
            }
            self.permitted(&id, said, scene, name, presence, voice, emit);
            return Heard::Taken;
        }
        let Want::Ask { choices, .. } = &held.call.call.want else {
            return Heard::NotMine;
        };
        let answer = if choices.is_empty() {
            Some(text.to_string()).filter(|text| !text.is_empty())
        } else {
            agent_calls::spoken_choice(text, choices).map(|at| choices[at].clone())
        };
        let Some(answer) = answer else {
            return unclear(voice, emit);
        };
        if let Some(held) = self.held.take() {
            if let Some(link) = voice.as_mut() {
                link.hush();
            }
            close(&held, voice, emit);
            give(&held.call, &answer, How::Spoken, emit);
        }
        Heard::Taken
    }

    /// Opens the envelope with this id, or the newest without one. Returns
    /// whether there was one.
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        &mut self,
        id: Option<&str>,
        scene: &Scene<'_>,
        name: &str,
        presence: &mut Presence,
        voice: &mut Option<VoiceLink>,
        emit: &mut impl FnMut(Update),
    ) -> bool {
        let at = match id {
            Some(id) => self.kept.iter().position(|kept| kept.call.id == id),
            None => self.kept.len().checked_sub(1),
        };
        let Some(at) = at else {
            return false;
        };
        if is_question(&self.kept[at].call) && self.held.is_some() {
            // One question at a time; this one stays in its envelope.
            return true;
        }
        let kept = self.kept.remove(at);
        emit(opened(&kept.call));
        if let Some(by) = kept.allowed_by {
            log(scene.paths, &kept.call, by);
        }
        if is_question(&kept.call) {
            // The user is here and looking: no need to read it out.
            let scene = Scene {
                quiet: true,
                ..*scene
            };
            self.hold_up(kept.call, false, &scene, name, presence, voice, emit);
        } else {
            show(&kept.call.call, scene.quiet, name, presence, voice, emit);
        }
        true
    }

    /// Shows everything again to a page that just opened.
    pub fn refresh(&self, emit: &mut impl FnMut(Update)) {
        for kept in &self.kept {
            emit(envelope(&kept.call, true));
        }
    }

    fn turn_down(&self, paths: &Paths, incoming: &Incoming, by: AllowedBy) {
        activity::record(
            paths,
            Entry::new(Kind::Permission, format!("turned down {}", deed(incoming)))
                .target(incoming.call.from.label())
                .allowed_by(by),
        );
    }
}

fn note(text: String) -> Update {
    Update::Chat(ChatEvent::Note { text })
}

fn is_question(incoming: &Incoming) -> bool {
    matches!(incoming.call.want, Want::Ask { .. })
}

/// What a call does, for the activity log: never its words.
fn deed(incoming: &Incoming) -> &'static str {
    match incoming.call.want {
        Want::Card { .. } => "a card from a coding agent",
        Want::Say { .. } => "a line from a coding agent",
        Want::Ask { .. } => "a question from a coding agent",
    }
}

fn log(paths: &Paths, incoming: &Incoming, by: AllowedBy) {
    activity::record(
        paths,
        Entry::new(Kind::Tool, format!("showed {}", deed(incoming)))
            .target(incoming.call.from.label())
            .allowed_by(by),
    );
}

/// The question goes away, and nobody listens for its answer.
fn close(held: &Held, voice: &mut Option<VoiceLink>, emit: &mut impl FnMut(Update)) {
    emit(Update::Chat(ChatEvent::Asked {
        id: held.call.id.clone(),
    }));
    if let Some(link) = voice.as_mut().filter(|_| held.listening) {
        link.stop_asking();
        if link.listening() {
            link.hush();
        }
    }
}

/// Sends the user's answer to the agent and says so in the chat.
fn give(incoming: &Incoming, answer: &str, how: How, emit: &mut impl FnMut(Update)) {
    let answer: String = answer.chars().take(MAX_ANSWER).collect();
    emit(note(format!(
        "you told {}: {answer}",
        incoming.call.from.label()
    )));
    incoming.settle(Settled::Answered { answer, how });
}

fn envelope(incoming: &Incoming, quiet: bool) -> Update {
    let from: &Caller = &incoming.call.from;
    Update::Chat(ChatEvent::Envelope {
        id: incoming.id.clone(),
        what: "agent".to_string(),
        label: match incoming.call.want {
            Want::Ask { .. } => format!("{} asks", from.name),
            _ => format!("From {}", from.name),
        },
        small: match &from.folder {
            Some(folder) => format!("working in {folder}"),
            None => "a coding agent".to_string(),
        },
        quiet,
        bring: false,
    })
}

fn opened(incoming: &Incoming) -> Update {
    Update::Chat(ChatEvent::Opened {
        id: incoming.id.clone(),
        what: "agent".to_string(),
    })
}

/// Shows a card or a line, and says the line unless it must be quiet.
/// Returns whether it was said.
fn show(
    call: &Call,
    quiet: bool,
    name: &str,
    presence: &mut Presence,
    voice: &mut Option<VoiceLink>,
    emit: &mut impl FnMut(Update),
) -> bool {
    let event = match (&call.want, call.want.card(&call.from)) {
        (_, Some(card)) => ReplyEvent::Card(card),
        (Want::Say { text }, _) => ReplyEvent::Sentence(format!("{}: {text}", call.from.name)),
        _ => return false,
    };
    let aloud = matches!(event, ReplyEvent::Sentence(_))
        && !quiet
        && voice.as_ref().is_some_and(VoiceLink::voiced);
    let mut silent = None;
    let voice = if aloud { voice } else { &mut silent };
    local_reply(name, presence, voice, &[event], emit);
    aloud
}
