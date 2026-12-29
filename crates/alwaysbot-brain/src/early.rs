//! Starting while the user is still talking. The moment the bot listens,
//! the model is loaded and handed everything a message carries except the
//! user's words ([`Brain::get_ready`]). At every short pause it starts on
//! an answer to what was said so far ([`HeadStart`]). Nothing of that
//! answer is shown, said or stored until the user has stopped for good and
//! the whole message turns out to be the one it was started for, word for
//! word; otherwise it is thrown away and the message is asked as usual.
//!
//! Only a plain model on this computer or the user's own server starts
//! early ([`Brain::can_start_early`]). A brain with tools could act on half
//! a sentence, and one in the cloud would be paid for answers nobody hears.

use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Instant;

use alwaysbot_core::config::Config;
use alwaysbot_core::memory::Memory;
use alwaysbot_core::reach::Reach;
use alwaysbot_core::{chores, clock, commands, languages, reminders, timing, unfinished};
use async_trait::async_trait;
use chrono::Local;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use crate::converse::request_for;
use crate::{Answer, Brain, BrainError, BrainRequest};

type Running<'a> = Pin<Box<dyn Future<Output = Result<Answer, BrainError>> + Send + 'a>>;

/// An answer begun before the user was done talking.
pub struct HeadStart<'a> {
    request: BrainRequest,
    run: Running<'a>,
    chunks: UnboundedReceiver<String>,
    done: Option<Result<Answer, BrainError>>,
    began: Instant,
}

impl<'a> HeadStart<'a> {
    /// Starts on `sent`, what the user said so far as the brain gets it;
    /// `said` is their words alone; `canvas` is whether it is open. `None` when this brain does not start
    /// early, or the words get their answer without a brain.
    pub fn begin(
        brain: &'a dyn Brain,
        memory: &Memory,
        config: &Config,
        sent: &str,
        said: &str,
        canvas: bool,
    ) -> Option<Self> {
        if !brain.can_start_early() || answered_here(said, config) {
            return None;
        }
        let request = request_for(memory, config, sent, said, canvas).ok()?;
        let (sink, chunks) = unbounded_channel();
        let asked = request.clone();
        Some(Self {
            request,
            run: Box::pin(async move { brain.start_early(&asked, &sink).await }),
            chunks,
            done: None,
            began: Instant::now(),
        })
    }

    /// Works on the answer; returns once it is complete.
    async fn work(&mut self) {
        if self.done.is_none() {
            self.done = Some(self.run.as_mut().await);
        }
    }

    /// Passes on what is there already and the rest as it comes. `None`
    /// when it failed before its first word, so asking again is safe.
    async fn hand_over(
        mut self,
        sink: &UnboundedSender<String>,
    ) -> Option<Result<Answer, BrainError>> {
        let mut passed = false;
        let result = match self.done.take() {
            Some(result) => result,
            None => loop {
                tokio::select! {
                    biased;
                    Some(chunk) = self.chunks.recv() => {
                        passed = true;
                        let _ = sink.send(chunk);
                    }
                    result = self.run.as_mut() => break result,
                }
            },
        };
        while let Ok(chunk) = self.chunks.try_recv() {
            passed = true;
            let _ = sink.send(chunk);
        }
        (passed || result.is_ok()).then_some(result)
    }
}

/// Whether `said` is answered without any brain, so starting one on it
/// would be for nothing.
fn answered_here(said: &str, config: &Config) -> bool {
    let now = Local::now();
    commands::parse(said).is_some()
        || commands::asked_for(said, &config.bot.name).is_some()
        || clock::asked(said, &config.bot.name).is_some()
        || reminders::understand(said, now).is_some()
        || chores::understand(said, now).is_some()
}

/// What the microphone side knows right now.
#[derive(Debug, Clone, Default)]
pub struct Heard<'t> {
    /// A recording runs that the user asked for (wake word or talk key).
    /// Talk picked up any other way may be meant for someone else, so
    /// nothing starts on it.
    pub listening: bool,
    /// The user has not said more since the pause `said` came from.
    pub pausing: bool,
    /// What was said up to a short pause, once per pause.
    pub said: Option<String>,
    /// The language it was said in, when recognition tells.
    pub language: Option<String>,
    /// What came before, when this goes on after an unfinished part.
    pub before: Option<&'t str>,
    /// The canvas is open, which the brain is told with the message.
    pub canvas: bool,
}

/// Follows a recording and keeps the head start that fits it.
#[derive(Default)]
pub struct Early<'a> {
    start: Option<HeadStart<'a>>,
    /// The model was made ready for the recording running now.
    ready: bool,
}

impl<'a> Early<'a> {
    /// Takes in what the microphone side knows; cheap when nothing
    /// changed. `config` is read only when a request is made. Says whether
    /// the model was just made ready.
    pub fn hear(
        &mut self,
        brain: &'a dyn Brain,
        memory: &Memory,
        config: impl Fn() -> Config,
        heard: Heard<'_>,
    ) -> bool {
        if !heard.listening || !brain.can_start_early() {
            *self = Self::default();
            return false;
        }
        let mut made_ready = false;
        if !std::mem::replace(&mut self.ready, true) {
            let work = request_for(memory, &config(), "", "", heard.canvas)
                .ok()
                .and_then(|request| brain.get_ready(&request));
            if let Some(work) = work {
                // On its own, never canceled: a server that is loading the
                // model for a request that goes away may stop loading it.
                tokio::spawn(work);
                made_ready = true;
            }
        }
        if self.start.is_some() && !heard.pausing {
            // The user went on: that answer is for half a sentence.
            self.start = None;
        }
        if let Some(said) = heard.said.filter(|_| self.start.is_none()) {
            let said = match heard.before {
                Some(before) => unfinished::joined(before, &said),
                None => said.trim().to_string(),
            };
            // More is about to come; an answer to this would be wasted.
            if !said.is_empty() && !unfinished::sounds_unfinished(&said) {
                let config = config();
                let language = heard.language.as_deref();
                let sent = languages::for_brain(said.clone(), language, &config.voice);
                self.start = HeadStart::begin(brain, memory, &config, &sent, &said, heard.canvas);
            }
        }
        made_ready
    }

    /// Works on the head start, forever: for a `select!` branch.
    pub async fn work(&mut self) -> std::convert::Infallible {
        if let Some(start) = self.start.as_mut() {
            start.work().await;
        }
        std::future::pending().await
    }

    /// The head start for the message now complete; what is not used is
    /// thrown away.
    pub fn take(&mut self) -> Option<HeadStart<'a>> {
        std::mem::take(self).start
    }
}

/// A brain that answers with a head start when it was for the very same
/// request, else as usual.
pub struct WithHeadStart<'a> {
    brain: &'a dyn Brain,
    start: Mutex<Option<HeadStart<'a>>>,
}

impl<'a> WithHeadStart<'a> {
    pub fn new(brain: &'a dyn Brain, start: Option<HeadStart<'a>>) -> Self {
        Self {
            brain,
            start: Mutex::new(start),
        }
    }
}

#[async_trait]
impl Brain for WithHeadStart<'_> {
    fn name(&self) -> &str {
        self.brain.name()
    }

    fn reach(&self) -> Reach {
        self.brain.reach()
    }

    fn may_use_tools(&self) -> bool {
        self.brain.may_use_tools()
    }

    async fn reply(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<String, BrainError> {
        self.answer(request, sink).await.map(|answer| answer.text)
    }

    async fn answer(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<Answer, BrainError> {
        let start = self.start.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(start) = start {
            // The whole request, not only the words: a fact, a note or the
            // clock may have changed since.
            if start.request == *request {
                timing::mark(&format!(
                    "the answer was begun {} ms ago, while you paused",
                    start.began.elapsed().as_millis()
                ));
                if let Some(answer) = start.hand_over(sink).await {
                    return answer;
                }
                timing::mark("the early answer failed; asking again");
            } else {
                timing::mark("the early answer was for other words; asking again");
            }
        }
        self.brain.answer(request, sink).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::converse::take_turn;
    use alwaysbot_core::reply::ReplyEvent;
    use futures_util::future::BoxFuture;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    /// Answers "Early." when started early and "Usual." when asked.
    #[derive(Default)]
    struct Model {
        early: bool,
        fails: bool,
        ready: Arc<AtomicUsize>,
        started: Mutex<Vec<BrainRequest>>,
        asked: AtomicUsize,
    }

    fn model() -> Model {
        Model {
            early: true,
            ..Default::default()
        }
    }

    #[async_trait]
    impl Brain for Model {
        fn name(&self) -> &str {
            "model"
        }
        fn reach(&self) -> Reach {
            Reach::ThisComputer
        }
        fn can_start_early(&self) -> bool {
            self.early
        }
        fn get_ready(&self, _: &BrainRequest) -> Option<BoxFuture<'static, ()>> {
            let ready = Arc::clone(&self.ready);
            Some(Box::pin(async move {
                ready.fetch_add(1, Ordering::SeqCst);
            }))
        }
        async fn start_early(
            &self,
            request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<Answer, BrainError> {
            self.started.lock().unwrap().push(request.clone());
            if self.fails {
                return Err(BrainError::failed("model", "no"));
            }
            let _ = sink.send("[happy] Early. ".to_string());
            tokio::time::sleep(Duration::from_millis(30)).await;
            let _ = sink.send("And whole.".to_string());
            self.answered("[happy] Early. And whole.")
        }
        async fn reply(
            &self,
            _: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            let _ = sink.send("[happy] Usual.".to_string());
            Ok("[happy] Usual.".to_string())
        }
    }

    impl Model {
        fn answered(&self, text: &str) -> Result<Answer, BrainError> {
            Ok(Answer {
                text: text.to_string(),
                origin: crate::Origin {
                    brain: "model".to_string(),
                    reach: Reach::ThisComputer,
                    question_only: false,
                    asides: Vec::new(),
                    looked_up: false,
                    tools_ran: None,
                    page: None,
                },
            })
        }
        fn starts(&self) -> usize {
            self.started.lock().unwrap().len()
        }
    }

    fn paused(said: &str) -> Heard<'static> {
        Heard {
            listening: true,
            pausing: true,
            said: Some(said.to_string()),
            ..Default::default()
        }
    }

    async fn a_moment(early: &mut Early<'_>) {
        let _ = tokio::time::timeout(Duration::from_millis(5), early.work()).await;
    }

    /// The whole message `text`, answered with what `early` has.
    async fn finish<'a>(
        early: &mut Early<'a>,
        brain: &'a Model,
        memory: &Memory,
        text: &str,
    ) -> String {
        let brain = WithHeadStart::new(brain, early.take());
        let outcome = take_turn(&brain, memory, &Config::default(), "s", text, |_| {})
            .await
            .unwrap();
        let said: Vec<_> = outcome
            .events
            .iter()
            .filter_map(|event| match event {
                ReplyEvent::Sentence(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        said.join(" ")
    }

    #[tokio::test]
    async fn the_answer_begun_in_the_pause_is_used_whole() {
        let (brain, memory) = (model(), Memory::in_memory().unwrap());
        let mut early = Early::default();
        let text = "Why is the sky blue?";
        assert!(early.hear(&brain, &memory, Config::default, paused(text)));
        a_moment(&mut early).await;
        assert_eq!(brain.starts(), 1);
        assert_eq!(
            memory.recent_turns(9).unwrap().len(),
            0,
            "nothing stored yet"
        );
        let said = finish(&mut early, &brain, &memory, text).await;
        // A minute that ends right in between makes it ask again.
        if brain.asked.load(Ordering::SeqCst) == 0 {
            assert_eq!(said, "Early. And whole.");
        }
        assert_eq!(memory.recent_turns(9).unwrap().len(), 2);
    }

    #[tokio::test]
    async fn it_fits_the_request_sent_with_the_canvas_open() {
        use crate::converse::{take_turn_full, Extras};
        let (brain, memory) = (model(), Memory::in_memory().unwrap());
        let text = "Why is the sky blue?";
        let mut early = Early::default();
        let heard = Heard {
            canvas: true,
            ..paused(text)
        };
        early.hear(&brain, &memory, Config::default, heard);
        a_moment(&mut early).await;
        let extras = Extras {
            canvas: true,
            ..Extras::default()
        };
        let (config, start) = (Config::default(), early.take());
        let whole = WithHeadStart::new(&brain, start);
        let turn = take_turn_full(
            &whole,
            &memory,
            &config,
            "s",
            text,
            text,
            None,
            extras,
            |_| {},
        );
        turn.await.unwrap();
        let started = brain.started.lock().unwrap()[0].clone();
        assert!(started.user.contains("canvas"), "{}", started.user);
        // A minute that ends right in between makes it ask again.
        let now = Local::now().format("%H:%M").to_string();
        if started.user.contains(&now) {
            assert_eq!(brain.asked.load(Ordering::SeqCst), 0);
        }
    }

    #[tokio::test]
    async fn going_on_talking_throws_it_away() {
        let (brain, memory) = (model(), Memory::in_memory().unwrap());
        let mut early = Early::default();
        early.hear(&brain, &memory, Config::default, paused("Tell me a joke."));
        a_moment(&mut early).await;
        let talking = Heard {
            listening: true,
            ..Default::default()
        };
        early.hear(&brain, &memory, Config::default, talking);
        let said = finish(&mut early, &brain, &memory, "Tell me a joke. No, a story.").await;
        assert_eq!(said, "Usual.");
        // Made ready once for the recording, not at every pause.
        tokio::task::yield_now().await;
        assert_eq!(brain.ready.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn an_answer_to_other_words_is_never_used() {
        let (brain, memory) = (model(), Memory::in_memory().unwrap());
        let mut early = Early::default();
        early.hear(&brain, &memory, Config::default, paused("Turn it up."));
        a_moment(&mut early).await;
        let said = finish(&mut early, &brain, &memory, "Turn it off.").await;
        assert_eq!(said, "Usual.");
        // Nor when a fact was learned in between.
        early.hear(&brain, &memory, Config::default, paused("Turn it up."));
        a_moment(&mut early).await;
        memory.remember("the user likes it loud").unwrap();
        let said = finish(&mut early, &brain, &memory, "Turn it up.").await;
        assert_eq!(said, "Usual.");
    }

    #[tokio::test]
    async fn a_failed_early_answer_is_asked_again() {
        let mut brain = model();
        brain.fails = true;
        let memory = Memory::in_memory().unwrap();
        let mut early = Early::default();
        early.hear(&brain, &memory, Config::default, paused("Hello there."));
        a_moment(&mut early).await;
        let said = finish(&mut early, &brain, &memory, "Hello there.").await;
        assert_eq!(said, "Usual.");
    }

    #[tokio::test]
    async fn nothing_starts_when_it_should_not() {
        let memory = Memory::in_memory().unwrap();
        let brain = model();
        let mut early = Early::default();
        // Half a sentence, and what is answered without a brain.
        for text in [
            "What is the",
            "/help",
            "What time is it?",
            "Remind me in 5 minutes to stretch.",
        ] {
            early.hear(&brain, &memory, Config::default, paused(text));
            a_moment(&mut early).await;
            assert_eq!(brain.starts(), 0, "{text}");
        }
        // Talk the user did not ask it to listen to.
        let mut overheard = paused("Did you feed the cat?");
        overheard.listening = false;
        early.hear(&brain, &memory, Config::default, overheard);
        a_moment(&mut early).await;
        assert_eq!(brain.starts(), 0);

        // A brain that may use tools.
        let agent = Model::default();
        let mut early = Early::default();
        assert!(!early.hear(&agent, &memory, Config::default, paused("Delete my files.")));
        a_moment(&mut early).await;
        assert_eq!(agent.starts(), 0);
        assert_eq!(agent.ready.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn the_rest_of_an_unfinished_part_is_joined_to_it() {
        let (brain, memory) = (model(), Memory::in_memory().unwrap());
        let mut early = Early::default();
        let mut heard = paused("the moon made of?");
        heard.before = Some("What is");
        early.hear(&brain, &memory, Config::default, heard);
        a_moment(&mut early).await;
        let started = brain.started.lock().unwrap();
        assert!(started[0].user.ends_with("What is the moon made of?"));
    }

    #[test]
    fn only_plain_models_at_home_start_early() {
        use alwaysbot_core::config::{BrainConfig, BrainKind};
        let mut config = BrainConfig {
            kind: BrainKind::Direct,
            fallback: None,
            ..Default::default()
        };
        assert!(crate::build(&config).can_start_early());
        // A fallback in the cloud does not change where the start runs.
        config.fallback = Some(BrainKind::ClaudeCode);
        assert!(crate::build(&config).can_start_early());
        config.fallback = None;
        let home = std::mem::replace(&mut config.direct.model, "glm-5:cloud".to_string());
        assert!(!crate::build(&config).can_start_early());
        config.direct.model = home;
        config.direct.base_url = "https://api.openai.com/v1".to_string();
        assert!(!crate::build(&config).can_start_early());
        for kind in [BrainKind::Symbiont, BrainKind::ClaudeCode, BrainKind::Codex] {
            config.kind = kind;
            assert!(!crate::build(&config).can_start_early(), "{kind:?}");
        }
    }
}
