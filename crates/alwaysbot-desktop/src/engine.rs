//! Everything the window shows, worked out away from the window: commands
//! come in, face and chat updates go out. It knows nothing about the
//! toolkit, so tests drive it with channels.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use alwaysbot_audio::{VoiceInput, VoiceLink};
use alwaysbot_brain::converse::{summarise_session, take_turn, TurnError};
use alwaysbot_brain::Brain;
use alwaysbot_core::dnd;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::presence::{Activity, Presence, TICKS_PER_SECOND};
use alwaysbot_core::reply::ReplyEvent;
use alwaysbot_core::state::State;
use alwaysbot_core::{Config, Memory};
use serde::Serialize;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};
use uuid::Uuid;

const TICK: Duration = Duration::from_millis(1000 / TICKS_PER_SECOND);
/// How often do-not-disturb is read again, so a change made elsewhere shows.
const DND_REFRESH_TICKS: u64 = 3 * TICKS_PER_SECOND;

/// Something the user did in the window or the tray.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Send(String),
    /// Stop waiting for the reply, or stop talking and listening.
    Cancel,
    /// Listen now, without the wake word. Interrupts the bot if it talks.
    Talk,
    /// Turn the microphone and the bot's voice off, or on again.
    ToggleMute,
    ToggleDnd,
    /// The user clicked or pressed a key.
    Touch,
    /// Whether there is text in the message box.
    Composing(bool),
    /// Send the face again; the window just opened.
    Refresh,
    /// The configuration changed; start over with the new one.
    Reload,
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
    /// One word for the caption, such as "thinking".
    pub doing: &'static str,
    /// Why do-not-disturb is on, when it is.
    pub dnd: Option<String>,
    /// A reply is on its way; no new message can be sent.
    pub busy: bool,
    /// There is something to stop: a reply, speech or listening.
    pub stoppable: bool,
    /// The voice side, when the bot can hear and speak.
    pub voice: Option<VoiceFace>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VoiceFace {
    /// The microphone and the bot's voice are off.
    pub muted: bool,
    /// What to say to wake the bot.
    pub wake_phrase: String,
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
    /// Something that happened, such as a remembered fact.
    Note {
        text: String,
    },
    /// The reply is complete.
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    Face(FaceView),
    Chat(ChatEvent),
    /// The engine has saved what it had to and is gone.
    Stopped,
}

type Turn<'a> = Pin<Box<dyn Future<Output = Result<(), TurnError>> + 'a>>;

/// Waits for the running reply, or forever when there is none.
async fn finished(turn: &mut Option<Turn<'_>>) -> Result<(), TurnError> {
    match turn {
        Some(turn) => turn.as_mut().await,
        None => std::future::pending().await,
    }
}

type Hearing = tokio::task::JoinHandle<Result<String, alwaysbot_audio::AudioError>>;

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
        ReplyEvent::Remember(fact) => note(format!("remembered: {fact}")),
        ReplyEvent::Forget(what) => note(format!("forgot: {what}")),
        ReplyEvent::Trick(trick) => note(format!("{name} does a {trick}")),
    }
}

const NO_VOICE: &str = "voice is not set up; `alwaysbot doctor` says what is missing";

/// Shows a piece of the reply and, with a voice, says it.
fn deliver(
    name: &str,
    presence: &mut Presence,
    voice: &mut Option<VoiceLink>,
    event: &ReplyEvent,
    emit: &mut impl FnMut(Update),
) {
    presence.on_reply(event);
    if let (Some(link), ReplyEvent::Sentence(sentence)) = (voice, event) {
        link.say(sentence);
    }
    if let Some(line) = chat_line(name, event) {
        emit(Update::Chat(line));
    }
}

/// Why the engine came to an end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Quit,
    /// It should start again with the configuration as it is now.
    Reload,
}

/// Runs until [`Command::Quit`], [`Command::Reload`] or until every sender
/// is gone, then saves a summary of the chat.
pub async fn run(
    paths: &Paths,
    config: &Config,
    brain: &dyn Brain,
    memory: &Memory,
    mut voice: Option<VoiceLink>,
    commands: &mut UnboundedReceiver<Command>,
    mut emit: impl FnMut(Update),
) -> Ended {
    let name = config.bot.name.clone();
    let session = Uuid::new_v4().to_string();
    let session = session.as_str();
    let mut presence = Presence::new();
    let mut dnd = dnd_reason(paths, config);
    presence.set_dnd(dnd.is_some());
    if let Some(link) = voice.as_mut() {
        link.set_dnd(dnd.is_some());
    }
    let wake_phrase = config.bot.wake_phrase();

    let (events_in, mut events) = unbounded_channel::<ReplyEvent>();
    let mut turn: Option<Turn<'_>> = None;
    // Whether the running reply answers something said out loud.
    let mut spoken_turn = false;
    let mut hearing: Option<Hearing> = None;
    let ask = |text: String| -> Turn<'_> {
        let sink = events_in.clone();
        Box::pin(async move {
            take_turn(brain, memory, config, session, &text, |event| {
                let _ = sink.send(event.clone());
            })
            .await
            .map(|_| ())
        })
    };
    let mut ticker = tokio::time::interval(TICK);
    let mut exchanges = 0;
    let mut shown: Option<FaceView> = None;
    let mut ended = Ended::Quit;

    loop {
        let voice_view = voice.as_ref().map(VoiceLink::view);
        presence.set_voice(voice_view);
        let voice_busy = voice_view
            .is_some_and(|v| v.speaking || matches!(v.state, State::Listening | State::Speaking));
        let view = FaceView {
            name: name.clone(),
            mood: presence.mood().as_str(),
            talking: presence.talking(),
            trick: presence.trick().map(|(trick, _)| trick.as_str()),
            doing: presence.doing(),
            dnd: dnd.clone(),
            busy: presence.activity() != Activity::Idle,
            stoppable: turn.is_some() || voice_busy,
            voice: voice_view.map(|v| VoiceFace {
                muted: v.muted,
                wake_phrase: wake_phrase.clone(),
            }),
        };
        if shown.as_ref() != Some(&view) {
            emit(Update::Face(view.clone()));
            shown = Some(view);
        }

        // The user spoke up or asked to talk while a reply was on its way:
        // that reply is dropped, whatever it was going to say.
        if voice.as_ref().is_some_and(VoiceLink::listening) && (turn.is_some() || hearing.is_some())
        {
            if let Some(hearing) = hearing.take() {
                hearing.abort();
            }
            if turn.take().is_some() {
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
                if presence.ticks().is_multiple_of(DND_REFRESH_TICKS) {
                    dnd = dnd_reason(paths, config);
                    presence.set_dnd(dnd.is_some());
                    if let Some(link) = voice.as_mut() {
                        link.set_dnd(dnd.is_some());
                    }
                }
            }
            Some(event) = events.recv() => {
                deliver(&name, &mut presence, &mut voice, &event, &mut emit);
            }
            result = finished(&mut turn) => {
                turn = None;
                // Show whatever the reply still had in flight first.
                while let Ok(event) = events.try_recv() {
                    deliver(&name, &mut presence, &mut voice, &event, &mut emit);
                }
                if let Some(link) = voice.as_mut() {
                    link.reply_done(result.is_ok(), spoken_turn);
                }
                spoken_turn = false;
                presence.finished(result.is_ok());
                match result {
                    Ok(()) => exchanges += 1,
                    Err(e) => emit(Update::Chat(ChatEvent::Note {
                        text: format!("{name} could not answer: {e}"),
                    })),
                }
                emit(Update::Chat(ChatEvent::Done));
            }
            input = voice_input(&mut voice) => {
                let Some(link) = voice.as_mut() else { continue };
                if let Some(samples) = link.feed(input) {
                    if turn.is_some() || hearing.is_some() {
                        // One reply at a time, however the question arrives.
                        link.not_understood();
                    } else {
                        hearing = Some(link.transcribe(samples));
                    }
                }
            }
            heard = understood(&mut hearing) => {
                hearing = None;
                let Some(link) = voice.as_mut() else { continue };
                match heard {
                    Ok(text) if !text.trim().is_empty() && turn.is_none() && link.thinking() => {
                        let text = text.trim().to_string();
                        presence.asked();
                        emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                        turn = Some(ask(text));
                        spoken_turn = true;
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
            command = commands.recv() => match command {
                None | Some(Command::Quit) => break,
                Some(Command::Reload) => {
                    ended = Ended::Reload;
                    break;
                }
                Some(Command::Refresh) => shown = None,
                Some(Command::Touch) => presence.touch(),
                Some(Command::Composing(on)) => {
                    presence.touch();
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
                Some(Command::Talk) => match voice.as_mut() {
                    Some(link) => {
                        presence.touch();
                        link.push_to_talk();
                    }
                    None => emit(Update::Chat(ChatEvent::Note { text: NO_VOICE.to_string() })),
                },
                Some(Command::ToggleMute) => match voice.as_mut() {
                    Some(link) => {
                        link.toggle_mute();
                    }
                    None => emit(Update::Chat(ChatEvent::Note { text: NO_VOICE.to_string() })),
                },
                Some(Command::Cancel) => {
                    if turn.is_none() {
                        // Nothing to wait for; stop talking or listening.
                        if let Some(link) = voice.as_mut() {
                            link.hush();
                        }
                    }
                    if turn.take().is_some() {
                        while events.try_recv().is_ok() {}
                        if let Some(link) = voice.as_mut() {
                            link.reply_done(false, spoken_turn);
                        }
                        spoken_turn = false;
                        presence.cancelled();
                        emit(Update::Chat(ChatEvent::Note { text: "stopped".to_string() }));
                        emit(Update::Chat(ChatEvent::Done));
                    }
                }
                Some(Command::Send(text)) => {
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
                    presence.asked();
                    emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                    turn = Some(ask(text));
                }
            }
        }
    }

    drop(turn);
    if let Err(e) = summarise_session(brain, memory, config, session, exchanges).await {
        eprintln!("The session summary could not be saved: {e}");
    }
    ended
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

    loop {
        let brain = alwaysbot_brain::build(&config.brain);
        // Voice joins in by itself once everything it needs is in place.
        let voice = if with_voice && VoiceLink::ready(&paths, &config) {
            match VoiceLink::open(&paths, &config) {
                Ok(link) => {
                    for note in link.notes() {
                        emit(Update::Chat(ChatEvent::Note { text: note.clone() }));
                    }
                    Some(link)
                }
                Err(e) => {
                    emit(Update::Chat(ChatEvent::Note {
                        text: format!("voice is off for now: {e}"),
                    }));
                    None
                }
            }
        } else {
            None
        };
        let ended = runtime.block_on(run(
            &paths,
            &config,
            brain.as_ref(),
            &memory,
            voice,
            &mut commands,
            &mut emit,
        ));
        if ended == Ended::Quit {
            break;
        }
        match Config::load(&paths.config()) {
            Ok(fresh) => {
                config = fresh;
                emit(Update::Chat(ChatEvent::Note {
                    text: "settings saved".to_string(),
                }));
            }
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
    use alwaysbot_audio::testing::{
        spoken_request, FixedTranscriber, MarkerWake, PausingPlayer, RecordingSynth, FRAME,
    };
    use alwaysbot_brain::{BrainError, BrainRequest};
    use tokio::sync::mpsc::UnboundedSender;

    /// A brain that streams a fixed reply in small pieces.
    struct Scripted(&'static [&'static str]);

    #[async_trait::async_trait]
    impl Brain for Scripted {
        fn name(&self) -> &str {
            "scripted"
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
        let (send, mut commands) = unbounded_channel();
        let mut updates = Vec::new();
        let engine = run(
            &bench.paths,
            &bench.config,
            brain,
            &bench.memory,
            voice,
            &mut commands,
            |update| updates.push(update),
        );
        let (ended, ()) = tokio::join!(engine, script(send));
        updates.push(match ended {
            Ended::Quit => Update::Stopped,
            Ended::Reload => Update::Chat(ChatEvent::Note {
                text: "reload".to_string(),
            }),
        });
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
        assert_eq!(voice.wake_phrase, "hey pixel");
        assert!(!voice.muted);
        assert!(faces.iter().any(|f| f.mood == "listening" && f.stoppable));
        assert!(faces.iter().any(|f| f.mood == "thinking"));
        assert!(faces.last().unwrap().voice.as_ref().unwrap().muted);
        assert_eq!(bench.memory.recent_turns(10).unwrap().len(), 2);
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

    #[tokio::test(flavor = "multi_thread")]
    async fn just_talking_over_the_bot_stops_it() {
        let bench = bench();
        let (link, microphone, synth) = link(&bench, "never mind", Duration::from_secs(1));
        let brain = Scripted(&["One. ", "Two. ", "Three."]);
        let updates = play_with(&bench, &brain, Some(link), |send| async move {
            send.send(Command::Send("count for me".to_string()))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            // Half a second of the user talking, no wake word.
            for _ in 0..5 {
                microphone
                    .send(VoiceInput::Frame(vec![0.3; FRAME]))
                    .ok()
                    .unwrap();
            }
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
                ChatEvent::Done,
            ]
        );
        assert!(!faces(&updates).last().unwrap().busy);
        assert!(bench.memory.recent_turns(10).unwrap().is_empty());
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
}
