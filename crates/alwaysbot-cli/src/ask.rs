//! Asking first in the terminal: while a reply is on its way, tool calls
//! that Symbiont holds are put to the user here, by `alwaysbot chat` and the
//! terminal face alike, with the same rules as the desktop window.
//!
//! A standing "always" or "never" is used without asking, locked
//! permissions turn the call down, and otherwise the question is shown with
//! the keys that answer it (`y`, `a`, `n`, `N`). No answer within
//! `brain.symbiont.ask_seconds` counts as no. [`Asker`] keeps the state and
//! knows nothing about the terminal, so it is tested on its own.

use std::collections::HashSet;
use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::time::{Duration, Instant};

use alwaysbot_brain::Gatekeeper;
use alwaysbot_core::approval::{self, FirstStep, Held, Said, Standing};
use alwaysbot_core::permissions::{self, Preset};
use alwaysbot_core::Config;

use crate::paths::Paths;
use crate::typed::Lines;

/// How often held calls are looked for while a reply is on its way. Every
/// look is a request symbi 3.0.0 logs, so not more often than this.
pub const POLL: Duration = Duration::from_secs(2);

/// What the rules need to know, read once when the front end starts.
#[derive(Debug, Clone)]
pub struct Rules {
    pub bot: String,
    /// Whether the permissions preset asks; locked turns everything down.
    pub asks: bool,
    /// The standing answers file.
    pub standing: PathBuf,
    /// The Symbiont project, for where a tool reaches.
    pub project: PathBuf,
    /// How long a question waits before it counts as no.
    pub wait: Duration,
    /// How often held calls are looked for.
    pub poll: Duration,
}

impl Rules {
    pub fn new(paths: &Paths, config: &Config) -> Self {
        let project = paths.symbiont();
        // A policy that is not one of the presets is treated like "ask".
        let asks = permissions::current(&project).is_none_or(Preset::asks);
        Self {
            bot: config.bot.name.clone(),
            asks,
            standing: paths.standing_answers(),
            project,
            wait: Duration::from_secs(config.brain.symbiont.ask_seconds),
            poll: POLL,
        }
    }
}

/// An answer to pass to the runtime, with a note for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settled {
    pub id: String,
    pub allow: bool,
    pub notes: Vec<String>,
}

/// What to do about calls that were found waiting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// Show this question and wait for a key.
    Ask(String),
    /// Answer without asking.
    Settle(Settled),
}

/// A question with more lines than this may not fit the screen.
const LONG_QUESTION: usize = 10;

/// The question being asked, and the calls already dealt with.
#[derive(Debug)]
pub struct Asker {
    rules: Rules,
    answered: HashSet<String>,
    asking: Option<(Held, Instant)>,
}

impl Asker {
    pub fn new(rules: Rules) -> Self {
        Self {
            rules,
            answered: HashSet::new(),
            asking: None,
        }
    }

    /// Whether a question waits for its answer.
    pub fn asking(&self) -> bool {
        self.asking.is_some()
    }

    /// How often held calls are looked for.
    pub fn poll(&self) -> Duration {
        self.rules.poll
    }

    /// The keys that answer the question being asked.
    pub fn keys(&self) -> &'static str {
        self.asking
            .as_ref()
            .map_or(approval::KEYS_HINT, |(held, _)| approval::keys_hint(held))
    }

    /// When the question counts as no.
    pub fn deadline(&self) -> Option<Instant> {
        self.asking.as_ref().map(|(_, until)| *until)
    }

    /// Takes the calls waiting now. At most one is dealt with at a time,
    /// and none is asked about twice.
    pub fn found(&mut self, held: Vec<Held>, now: Instant) -> Option<Found> {
        if self.asking.is_some() {
            return None;
        }
        let held = held
            .into_iter()
            .find(|held| !self.answered.contains(&held.id))?;
        self.answered.insert(held.id.clone());
        let standing = Standing::load(&self.rules.standing).get(&held.tool);
        match approval::first_step(&self.rules.bot, &held, self.rules.asks, standing) {
            FirstStep::Settle { allow, note } => Some(Found::Settle(Settled {
                id: held.id,
                allow,
                notes: vec![note],
            })),
            FirstStep::Ask => {
                let question = approval::question(&self.rules.bot, &held);
                let above = if question.lines().count() > LONG_QUESTION || question.len() > 800 {
                    " It is long: scroll up to read all of it first."
                } else {
                    ""
                };
                let question = format!(
                    "{question} It reaches {}.{above} [{}]",
                    approval::destination(&self.rules.project, &held.tool),
                    approval::keys_hint(&held)
                );
                self.asking = Some((held, now + self.rules.wait));
                Some(Found::Ask(question))
            }
        }
    }

    /// The user's answer to the question being asked. An "always" or
    /// "never" is kept for the tool.
    pub fn answer(&mut self, said: Said) -> Option<Settled> {
        let (held, _) = self.asking.take()?;
        let said = approval::counted(&held, said);
        let mut notes = Vec::new();
        notes.extend(approval::keep(&self.rules.standing, &held, said));
        Some(Settled {
            id: held.id,
            allow: said.allows(),
            notes,
        })
    }

    /// No answer in time is no.
    pub fn expired(&mut self, now: Instant) -> Option<Settled> {
        if self.deadline().is_none_or(|until| now < until) {
            return None;
        }
        let (held, _) = self.asking.take()?;
        Some(Settled {
            notes: vec![format!(
                "no answer, so {} was not used",
                approval::spoken_tool(&held.tool)
            )],
            id: held.id,
            allow: false,
        })
    }

    /// Lets the question go without an answer: the reply ended or was
    /// stopped. Returns the call, so it can be turned down.
    pub fn drop_question(&mut self) -> Option<Held> {
        self.asking.take().map(|(held, _)| held)
    }
}

/// Passes an answer to the runtime and says how it went.
pub async fn decide(gate: &dyn Gatekeeper, settled: &Settled) -> String {
    match (settled.allow, gate.decide(&settled.id, settled.allow).await) {
        (true, Ok(())) => "allowed".to_string(),
        (false, Ok(())) => "turned down".to_string(),
        (_, Err(e)) => alwaysbot_brain::approvals::late_answer(&e),
    }
}

/// Runs `turn` to its end while putting held tool calls to the user, for
/// `alwaysbot chat`: `answers` gives typed lines, `show` prints a line.
/// Without a gate (a brain without tools) the turn simply runs.
pub async fn while_running<T>(
    turn: impl Future<Output = T>,
    gate: Option<&dyn Gatekeeper>,
    asker: &mut Asker,
    answers: &mut impl Lines,
    mut show: impl FnMut(&str),
) -> T {
    let mut turn = pin!(turn);
    let Some(gate) = gate else {
        return turn.await;
    };
    let mut trouble_shown = false;
    let mut pause = asker.poll();
    loop {
        let found = tokio::select! {
            result = &mut turn => return result,
            found = async {
                tokio::time::sleep(pause).await;
                gate.held().await
            } => found,
        };
        pause = asker.poll();
        let held = match found {
            Ok(held) => held,
            Err(e) => {
                if !trouble_shown {
                    trouble_shown = true;
                    show(&format!("tools that ask first will be turned down: {e}"));
                }
                // Look again less often while the runtime API is unhappy.
                pause = 5 * asker.poll();
                continue;
            }
        };
        let settled = match asker.found(held, Instant::now()) {
            None => continue,
            Some(Found::Settle(settled)) => settled,
            Some(Found::Ask(question)) => {
                show(&question);
                loop {
                    let until = asker.deadline().unwrap_or_else(Instant::now);
                    let line = tokio::select! {
                        result = &mut turn => {
                            asker.drop_question();
                            return result;
                        }
                        _ = tokio::time::sleep_until(until.into()) => {
                            break asker.expired(Instant::now());
                        }
                        line = answers.next_line("") => line,
                    };
                    match line {
                        // The input closed: nobody is there to say yes.
                        None => break asker.answer(Said::No),
                        Some(line) => match approval::typed_said(&line) {
                            Some(said) => break asker.answer(said),
                            None => show(&format!("Answer with {}.", asker.keys())),
                        },
                    }
                }
                .expect("a question was being asked")
            }
        };
        for note in &settled.notes {
            show(note);
        }
        show(&decide(gate, &settled).await);
    }
}

#[cfg(test)]
pub mod testing {
    //! A stand-in for Symbiont's approval queue.

    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    pub struct Queue {
        pub waiting: Mutex<Vec<Held>>,
        pub decided: Mutex<Vec<(String, bool)>>,
    }

    impl Queue {
        pub fn holding(tool: &str) -> Self {
            let queue = Queue::default();
            queue.waiting.lock().unwrap().push(Held {
                id: "call-1".to_string(),
                tool: tool.to_string(),
                arguments: vec![("room".to_string(), "kitchen".to_string())],
                after_private: false,
            });
            queue
        }
    }

    #[async_trait::async_trait]
    impl Gatekeeper for Queue {
        async fn held(&self) -> Result<Vec<Held>, String> {
            Ok(self.waiting.lock().unwrap().clone())
        }

        async fn decide(&self, id: &str, allow: bool) -> Result<(), String> {
            self.waiting.lock().unwrap().retain(|held| held.id != id);
            self.decided.lock().unwrap().push((id.to_string(), allow));
            Ok(())
        }
    }

    pub fn rules(dir: &std::path::Path, asks: bool) -> Rules {
        Rules {
            bot: "Pixel".to_string(),
            asks,
            standing: dir.join("standing-answers.json"),
            project: dir.join("symbiont"),
            wait: Duration::from_millis(1500),
            poll: Duration::from_millis(20),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{rules, Queue};
    use futures_util::StreamExt;

    use super::*;
    use crate::typed::Piped;

    fn call(id: &str) -> Held {
        Held {
            id: id.to_string(),
            tool: "set_light".to_string(),
            arguments: Vec::new(),
            after_private: false,
        }
    }

    #[test]
    fn asks_once_and_keeps_always() {
        let dir = tempfile::tempdir().unwrap();
        let mut asker = Asker::new(rules(dir.path(), true));
        let now = Instant::now();
        let Some(Found::Ask(question)) = asker.found(vec![call("a")], now) else {
            panic!("should ask");
        };
        assert!(question.contains("set_light") && question.contains("N never"));
        // Not asked twice, and nothing else while asking.
        assert_eq!(asker.found(vec![call("a"), call("b")], now), None);
        let settled = asker.answer(Said::Always).unwrap();
        assert!(settled.allow && settled.notes[0].contains("without asking"));
        // The next call for the same tool is allowed without asking.
        let Some(Found::Settle(settled)) = asker.found(vec![call("a"), call("b")], now) else {
            panic!("should settle");
        };
        assert_eq!((settled.id.as_str(), settled.allow), ("b", true));
    }

    #[test]
    fn no_answer_in_time_is_no() {
        let dir = tempfile::tempdir().unwrap();
        let mut asker = Asker::new(rules(dir.path(), true));
        let now = Instant::now();
        asker.found(vec![call("a")], now);
        assert_eq!(asker.expired(now + Duration::from_millis(1499)), None);
        let settled = asker.expired(now + Duration::from_millis(1500)).unwrap();
        assert!(!settled.allow);
        assert!(!asker.asking());
    }

    #[test]
    fn locked_permissions_never_ask() {
        let dir = tempfile::tempdir().unwrap();
        let mut asker = Asker::new(rules(dir.path(), false));
        let found = asker.found(vec![call("a")], Instant::now());
        assert!(matches!(
            found,
            Some(Found::Settle(Settled { allow: false, .. }))
        ));
    }

    async fn run_with(lines: &[&str], asks: bool) -> (Vec<(String, bool)>, Vec<String>) {
        let dir = tempfile::tempdir().unwrap();
        let queue = Queue::holding("set_light");
        let mut asker = Asker::new(rules(dir.path(), asks));
        let lines: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        // Lines arrive a little after the question, as typed.
        let mut answers = Piped(Box::pin(futures_util::stream::iter(lines).then(
            |line| async move {
                tokio::time::sleep(Duration::from_millis(100)).await;
                line
            },
        )));
        let mut shown = Vec::new();
        let turn = async {
            // The reply waits until its tool call was answered.
            while !queue.waiting.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            "done"
        };
        let result = while_running(turn, Some(&queue), &mut asker, &mut answers, |line| {
            shown.push(line.to_string())
        })
        .await;
        assert_eq!(result, "done");
        let decided = queue.decided.lock().unwrap().clone();
        (decided, shown)
    }

    #[tokio::test]
    async fn the_chat_asks_and_takes_a_key() {
        let (decided, shown) = run_with(&["what?", "y"], true).await;
        assert_eq!(decided, [("call-1".to_string(), true)]);
        assert!(
            shown[0].contains("Pixel wants to use set_light"),
            "{shown:?}"
        );
        assert!(shown[1].starts_with("Answer with"), "{shown:?}");
        assert_eq!(shown.last().unwrap(), "allowed");
    }

    #[tokio::test]
    async fn the_chat_takes_never_and_closed_input_as_no() {
        let (decided, shown) = run_with(&["N"], true).await;
        assert_eq!(decided, [("call-1".to_string(), false)]);
        assert!(shown
            .iter()
            .any(|l| l.contains("turned down without asking")));
        let (decided, _) = run_with(&[], true).await;
        assert_eq!(decided, [("call-1".to_string(), false)]);
    }

    #[tokio::test]
    async fn the_chat_counts_silence_as_no() {
        let dir = tempfile::tempdir().unwrap();
        let queue = Queue::holding("set_light");
        let mut asker = Asker::new(rules(dir.path(), true));
        let mut answers = Piped(futures_util::stream::pending::<String>());
        let turn = async {
            while !queue.waiting.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let mut shown = Vec::new();
        while_running(turn, Some(&queue), &mut asker, &mut answers, |line| {
            shown.push(line.to_string())
        })
        .await;
        assert_eq!(
            queue.decided.lock().unwrap().as_slice(),
            [("call-1".to_string(), false)]
        );
        assert!(shown.iter().any(|l| l.contains("no answer")), "{shown:?}");
    }
}
