//! Everything the window shows, worked out away from the window: commands
//! come in, face and chat updates go out. It knows nothing about the
//! toolkit, so tests drive it with channels.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use alwaysbot_brain::converse::{summarise_session, take_turn, TurnError};
use alwaysbot_brain::Brain;
use alwaysbot_core::dnd;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::presence::{Activity, Presence, TICKS_PER_SECOND};
use alwaysbot_core::reply::ReplyEvent;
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
    /// Stop waiting for the reply.
    Cancel,
    ToggleDnd,
    /// The user clicked or pressed a key.
    Touch,
    /// Whether there is text in the message box.
    Composing(bool),
    /// Send the face again; the window just opened.
    Refresh,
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

/// Runs until [`Command::Quit`] or until every sender is gone, then saves a
/// summary of the chat and reports [`Update::Stopped`].
pub async fn run(
    paths: &Paths,
    config: &Config,
    brain: &dyn Brain,
    memory: &Memory,
    mut commands: UnboundedReceiver<Command>,
    mut emit: impl FnMut(Update),
) {
    let name = config.bot.name.clone();
    let session = Uuid::new_v4().to_string();
    let session = session.as_str();
    let mut presence = Presence::new();
    let mut dnd = dnd_reason(paths, config);
    presence.set_dnd(dnd.is_some());

    let (events_in, mut events) = unbounded_channel::<ReplyEvent>();
    let mut turn: Option<Turn<'_>> = None;
    let mut ticker = tokio::time::interval(TICK);
    let mut exchanges = 0;
    let mut shown: Option<FaceView> = None;

    loop {
        let view = FaceView {
            name: name.clone(),
            mood: presence.mood().as_str(),
            talking: presence.talking(),
            trick: presence.trick().map(|(trick, _)| trick.as_str()),
            doing: presence.doing(),
            dnd: dnd.clone(),
            busy: presence.activity() != Activity::Idle,
        };
        if shown.as_ref() != Some(&view) {
            emit(Update::Face(view.clone()));
            shown = Some(view);
        }

        tokio::select! {
            _ = ticker.tick() => {
                presence.tick();
                if presence.ticks().is_multiple_of(DND_REFRESH_TICKS) {
                    dnd = dnd_reason(paths, config);
                    presence.set_dnd(dnd.is_some());
                }
            }
            Some(event) = events.recv() => {
                presence.on_reply(&event);
                if let Some(line) = chat_line(&name, &event) {
                    emit(Update::Chat(line));
                }
            }
            result = finished(&mut turn) => {
                turn = None;
                // Show whatever the reply still had in flight first.
                while let Ok(event) = events.try_recv() {
                    presence.on_reply(&event);
                    if let Some(line) = chat_line(&name, &event) {
                        emit(Update::Chat(line));
                    }
                }
                presence.finished(result.is_ok());
                match result {
                    Ok(()) => exchanges += 1,
                    Err(e) => emit(Update::Chat(ChatEvent::Note {
                        text: format!("{name} could not answer: {e}"),
                    })),
                }
                emit(Update::Chat(ChatEvent::Done));
            }
            command = commands.recv() => match command {
                None | Some(Command::Quit) => break,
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
                }
                Some(Command::Cancel) => {
                    if turn.take().is_some() {
                        while events.try_recv().is_ok() {}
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
                    presence.touch();
                    presence.set_composing(false);
                    presence.asked();
                    emit(Update::Chat(ChatEvent::You { text: text.clone() }));
                    let sink = events_in.clone();
                    turn = Some(Box::pin(async move {
                        take_turn(brain, memory, config, session, &text, |event| {
                            let _ = sink.send(event.clone());
                        })
                        .await
                        .map(|_| ())
                    }));
                }
            }
        }
    }

    drop(turn);
    if let Err(e) = summarise_session(brain, memory, config, session, exchanges).await {
        eprintln!("The session summary could not be saved: {e}");
    }
    emit(Update::Stopped);
}

/// Opens the memory, builds the brain and runs the engine on this thread.
pub fn run_blocking(
    paths: Paths,
    config: Config,
    commands: UnboundedReceiver<Command>,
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
    let brain = alwaysbot_brain::build(&config.brain);
    runtime.block_on(run(
        &paths,
        &config,
        brain.as_ref(),
        &memory,
        commands,
        emit,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let (send, commands) = unbounded_channel();
        let mut updates = Vec::new();
        let engine = run(
            &bench.paths,
            &bench.config,
            brain,
            &bench.memory,
            commands,
            |update| updates.push(update),
        );
        tokio::join!(engine, script(send));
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
