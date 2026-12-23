//! Questions about the calendar asked in chat, answered on this computer
//! from the calendar the morning brief reads (`alwaysbot_core::agenda`).
//! The engine runs [`start`] beside its other work and says the answer;
//! no brain sees the calendar.

use std::future::Future;
use std::pin::Pin;

use alwaysbot_brain::brief::Live;
use alwaysbot_brain::watch::{calendar_days, Days};
use alwaysbot_core::activity::{self, AllowedBy, Entry, Kind};
use alwaysbot_core::agenda::{self, Ask};
use alwaysbot_core::paths::Paths;
use alwaysbot_core::reply::ReplyEvent;
use alwaysbot_core::Config;
use chrono::Local;

/// The answer on its way.
pub type Answering<'a> = Pin<Box<dyn Future<Output = Vec<ReplyEvent>> + 'a>>;

/// Whether `text` asks what is on the calendar.
pub fn wanted(text: &str) -> Option<Ask> {
    agenda::understand(text)
}

/// Reads today's and tomorrow's events. Each source read goes in the
/// activity log.
pub async fn read(paths: &Paths, config: &Config) -> Result<Days, String> {
    let mut called = Vec::new();
    let read = calendar_days(
        config,
        &Live::new(&paths.home),
        Local::now().date_naive(),
        &mut called,
    )
    .await;
    for source in &called {
        let entry = if source.tool.is_empty() {
            Entry::new(
                Kind::Brief,
                format!("read your calendar from {}", source.how),
            )
        } else {
            Entry::new(
                Kind::Brief,
                format!(
                    "read your calendar through a program on this computer ({})",
                    source.how
                ),
            )
            .target(source.tool.clone())
        };
        activity::record(
            paths,
            entry.allowed_by(AllowedBy::YouAsked).reach(source.reach),
        );
    }
    read
}

/// Reads the calendar and answers `ask`.
pub fn start(paths: &Paths, config: &Config, ask: Ask) -> Answering<'static> {
    let paths = paths.clone();
    let config = config.with_live_changes(&paths.config()).into_owned();
    Box::pin(async move {
        let now = Local::now();
        match read(&paths, &config).await {
            Ok(Days::Known { today, tomorrow }) => {
                agenda::answer(ask, &today, &tomorrow, now.time(), &|t| {
                    alwaysbot_core::hours::time(&t)
                })
            }
            Ok(Days::Text(text)) => vec![
                ReplyEvent::Sentence("Here is what your calendar tool says.".to_string()),
                ReplyEvent::Shown(text),
            ],
            Err(why) if why.starts_with("I don't know your calendar") => {
                vec![ReplyEvent::Sentence(why)]
            }
            Err(why) => vec![ReplyEvent::Sentence(format!(
                "I couldn't read your calendar: {}.",
                why.trim_end_matches('.')
            ))],
        }
    })
}
