//! One conversational turn, shared by every front end: build the request from
//! memory, stream the brain's reply through the parser, and store the result.

use alwaysbot_core::activity::{self, AllowedBy, Entry};
use alwaysbot_core::clock;
use alwaysbot_core::commands::{self, Command};
use alwaysbot_core::config::{BrainConfig, BrainKind, Config};
use alwaysbot_core::eggs::{day_notes, local_reply, EggContext};
use alwaysbot_core::endpoints::DirectTarget;
use alwaysbot_core::forgetting::{self, Target};
use alwaysbot_core::hours::{self, Hours};
use alwaysbot_core::journal::{self, Kind, Recall};
use alwaysbot_core::languages;
use alwaysbot_core::lookup;
use alwaysbot_core::memory::{Asked, Memory, MemoryError, Role, Turn};
use alwaysbot_core::notes;
use alwaysbot_core::prompt::{system_prompt, turn_context};
use alwaysbot_core::reply::{stored_text, ReplyEvent, ReplyParser};
use alwaysbot_core::told;
use chrono::{DateTime, Local, Timelike};
use tokio::sync::mpsc::unbounded_channel;

use crate::lookups::PrivatePrompt;
use crate::{Brain, BrainError, BrainRequest, Origin};

mod weather;

/// How many titles of recently changed notes the brain is shown.
const RECENT_NOTES_IN_PROMPT: usize = 5;

/// What a turn produced.
#[derive(Debug, Clone)]
pub struct TurnOutcome {
    /// Every mood, sentence, fact and trick, in order.
    pub events: Vec<ReplyEvent>,
    /// The brain that answered and where it runs; `None` when the bot
    /// answered by itself (a chat command, the time or an easter egg).
    pub origin: Option<Origin>,
}

/// The longest fact `/remember` keeps: every request carries facts, so a
/// whole page belongs in a note.
const LONGEST_FACT: usize = 500;

/// Told to a brain that gets only the question.
pub(crate) const QUESTION_ONLY_NOTE: &str =
    "This message was sent to a service outside the user's own \
     computers, so you were given only the question: not what you remember about the user, \
     their notes, where they are or your earlier conversation. If the question needs those, \
     say in one short sentence that you cannot see them right now.";

#[derive(Debug, thiserror::Error)]
pub enum TurnError {
    #[error(transparent)]
    Brain(#[from] BrainError),
    #[error(transparent)]
    Memory(#[from] MemoryError),
}

/// Asks the brain to answer `user_text`.
///
/// `on_event` receives each mood, sentence and remembered fact as soon as the
/// stream produces it, so a front end can speak while the brain still writes.
/// The exchange is stored only when the brain succeeds.
///
/// The request also carries a version with nothing private in it (see
/// [`BrainRequest::question_only`]), which a fallback in the cloud gets in
/// place of the whole request.
///
/// A chat command such as `/clear` (see [`commands`]) is handled here and
/// never reaches the brain; it is not stored either.
pub async fn take_turn(
    brain: &dyn Brain,
    memory: &Memory,
    config: &Config,
    session: &str,
    user_text: &str,
    on_event: impl FnMut(&ReplyEvent),
) -> Result<TurnOutcome, TurnError> {
    take_turn_as(
        brain, memory, config, session, user_text, user_text, on_event,
    )
    .await
}

/// [`take_turn`] for a message whose history entry differs from what the
/// brain is sent, such as a file handed to the bot: the brain gets the
/// file's text, the history keeps `stored_as` ("Summarize notes.md").
pub async fn take_turn_as(
    brain: &dyn Brain,
    memory: &Memory,
    config: &Config,
    session: &str,
    user_text: &str,
    stored_as: &str,
    on_event: impl FnMut(&ReplyEvent),
) -> Result<TurnOutcome, TurnError> {
    take_turn_with(
        brain, memory, config, session, user_text, stored_as, None, on_event,
    )
    .await
}

/// [`take_turn_as`] whose whole reply goes on the Info Sheet under
/// `sheet`, such as a summary of a file, when the Info Sheet is on. The
/// bot says one line; the sheet gets the reply as it is, Markdown and all.
#[allow(clippy::too_many_arguments)]
pub async fn take_turn_with(
    brain: &dyn Brain,
    memory: &Memory,
    config: &Config,
    session: &str,
    user_text: &str,
    stored_as: &str,
    sheet: Option<&str>,
    on_event: impl FnMut(&ReplyEvent),
) -> Result<TurnOutcome, TurnError> {
    take_turn_full(
        brain,
        memory,
        config,
        session,
        user_text,
        stored_as,
        sheet,
        Extras::default(),
        on_event,
    )
    .await
}

/// What a turn carries besides words.
#[derive(Debug, Clone, Default)]
pub struct Extras {
    /// Pictures for the brain to look at (see [`BrainRequest::images`]).
    pub images: Vec<crate::Image>,
    /// The model for a request with pictures (`screenshot.vision_model`).
    pub vision_model: Option<String>,
    /// The message carries something the user agreed to show this brain
    /// only, such as their clipboard or a screenshot: it has no
    /// question-only version, so it never goes on to a fallback in the
    /// cloud.
    pub only_this_brain: bool,
    /// The canvas is open: a long answer lands there, and the brain is
    /// told what makes a good sheet.
    pub canvas: bool,
}

/// [`take_turn_with`] with [`Extras`].
#[allow(clippy::too_many_arguments)]
pub async fn take_turn_full(
    brain: &dyn Brain,
    memory: &Memory,
    config: &Config,
    session: &str,
    user_text: &str,
    stored_as: &str,
    sheet: Option<&str>,
    extras: Extras,
    mut on_event: impl FnMut(&ReplyEvent),
) -> Result<TurnOutcome, TurnError> {
    alwaysbot_core::timing::begin_unless_running("message goes to the bot");
    let now = Local::now();
    let hours_now = (hours::for_config(config), (now.hour(), now.minute()));
    let eggs = egg_context(config, &now);
    let mut parser = ReplyParser::with_sheet(config.bot.info_sheet);
    let mut events = Vec::new();
    let private = memory.private()?;
    // Nothing is saved in a private conversation, so a fact the brain asks
    // to keep is not shown as remembered.
    let mut on_event = |event: &ReplyEvent| {
        if !(private && matches!(event, ReplyEvent::Remember(_))) {
            on_event(event);
        }
    };

    let mut command =
        commands::parse(user_text).or_else(|| commands::asked_for(user_text, &config.bot.name));
    // `/retry` and `/search` are questions for the brain after all: the
    // last message once more, and the words asking for the web.
    let mut again: Option<Asked> = None;
    let mut cannot_search = None;
    match &command {
        Some(Command::Retry) => again = memory.asked(),
        Some(Command::Search(Some(what))) => match no_web(&config.brain) {
            Some(why) => cannot_search = Some(why),
            None => {
                again = Some(Asked {
                    text: format!("Search the web for {}", what.trim()),
                    answered: false,
                })
            }
        },
        _ => {}
    }
    let retrying = again.is_some() && command == Some(Command::Retry);
    let (user_text, stored_as) = match &again {
        Some(asked) => {
            command = None;
            (asked.text.as_str(), asked.text.as_str())
        }
        None => (user_text, stored_as),
    };
    // The exchange the new answer replaces, if there was an answer.
    let replaces = retrying && again.as_ref().is_some_and(|asked| asked.answered);
    if retrying {
        let event = ReplyEvent::Note(format!(
            "trying again: {}",
            alwaysbot_core::card::plain(user_text, 60)
        ));
        on_event(&event);
        events.push(event);
    }
    if let Some(command) = command {
        let cleared = match command {
            Command::Activity => memory.folder().map_or(0, |folder| {
                let today = activity::start_of_today();
                activity::read_in(folder)
                    .iter()
                    .filter(|record| record.at >= today)
                    .count()
            }),
            Command::Known => known_count(memory)?,
            Command::Clear => {
                // Links pasted before the clear may no longer be opened.
                if let Ok(paths) = alwaysbot_core::paths::Paths::discover() {
                    alwaysbot_core::links::forget_user_links(&paths);
                    alwaysbot_core::pictures::clear(&paths.home);
                    alwaysbot_core::jobs::clear(&paths.home);
                    // A kept Claude Code conversation starts over too; the
                    // old one stays in Claude Code's own list.
                    alwaysbot_core::agent_session::drop(&paths);
                }
                memory.clear_conversation()?
            }
            Command::Private => {
                let on = !memory.private()?;
                memory.set_private(on)?;
                usize::from(on)
            }
            _ => 0,
        };
        let mut note = None;
        // Lines under the answer: shown, never said.
        let mut under: Vec<ReplyEvent> = Vec::new();
        let reply = match &command {
            Command::Brain(_) | Command::Name(_) => {
                match alwaysbot_core::paths::Paths::discover() {
                    Ok(paths) => {
                        let change = crate::switching::change(&paths, &command).await;
                        under = change.map(|change| change.events).unwrap_or_default();
                        String::new()
                    }
                    Err(e) => format!("[sad] I couldn't find AlwaysBot's folder: {e}."),
                }
            }
            Command::Doctor => match crate::checkup::run(config.voice.text_only).await {
                Ok(checkup) => {
                    under = checkup.lines.into_iter().map(ReplyEvent::Shown).collect();
                    checkup.said
                }
                Err(why) => format!("[sad] {why}"),
            },
            Command::Copy => match last_answer(memory)? {
                Some(answer) => match crate::copy::to_clipboard(&answer).await {
                    Ok(()) => "[happy] Copied.".to_string(),
                    Err(why) => format!("[sad] I couldn't copy that. {why}"),
                },
                None => commands::reply(&command, 0),
            },
            Command::Search(_) if cannot_search.is_some() => {
                cannot_search.unwrap_or_default().to_string()
            }
            Command::Remember(Some(fact)) if !fact.trim().is_empty() => {
                let (line, kept) = remember(memory, config, fact, eggs.today)?;
                under.extend(kept.map(ReplyEvent::Remember));
                line.to_string()
            }
            Command::Version => {
                under.push(ReplyEvent::Shown(
                    alwaysbot_core::build_info::ID.to_string(),
                ));
                commands::reply(&command, 0)
            }
            Command::Move(name) => commands::move_reply(
                name.as_deref(),
                &config.bot.moves,
                &config.bot.move_lines,
                eggs.entropy,
            ),
            Command::Forget(Some(what)) if !what.trim().is_empty() => {
                let report = forgetting::forget(
                    memory,
                    &config.memory.vaults,
                    Target::Described(what),
                    true,
                )?;
                note = Some(report.describe());
                if report.is_empty() {
                    "[neutral] I had nothing saved about that.".to_string()
                } else {
                    activity::record_for(
                        memory,
                        Entry::new(activity::Kind::Memory, "forgot something you asked me to")
                            .allowed_by(AllowedBy::YouAsked),
                    );
                    "[neutral] Done, it's forgotten.".to_string()
                }
            }
            Command::Character(wanted) => match alwaysbot_core::paths::Paths::discover() {
                Ok(paths) => {
                    let (line, chosen) = commands::character(&paths, wanted.as_deref());
                    if chosen.is_some() {
                        note =
                            Some("the pet in the desktop app shows the new character".to_string());
                    }
                    line
                }
                Err(e) => format!("[sad] I couldn't find AlwaysBot's folder: {e}."),
            },
            _ => commands::reply(&command, cleared),
        };
        let said = parser.push(&reply).into_iter().chain(parser.finish());
        for event in said.chain(under) {
            on_event(&event);
            events.push(event);
        }
        if let Some(text) = note {
            let event = ReplyEvent::Note(text);
            on_event(&event);
            events.push(event);
        }
        return Ok(TurnOutcome {
            events,
            origin: None,
        });
    }
    let mut origin = None;
    // Said once the answer comes: before that it may still fail.
    let mut here = None;
    let began = chrono::Utc::now().timestamp();
    if let Some(title) = sheet.filter(|_| config.bot.info_sheet) {
        let place = if extras.canvas {
            "canvas"
        } else {
            "Info Sheet"
        };
        here = Some(ReplyEvent::Sentence(format!("Here it is, on the {place}.")));
        let open = parser.open_sheet(title);
        on_event(&open);
        events.push(open);
    }

    // The note excerpts the brain was given, for the source lines.
    let mut given: Vec<notes::Excerpt> = Vec::new();
    let egg = config
        .bot
        .easter_eggs
        .then(|| local_reply(user_text, &eggs))
        .flatten();
    // Just the user's own words, with nothing handed over beside them.
    let plain = !extras.only_this_brain
        && user_text == stored_as
        && extras.images.is_empty()
        && sheet.is_none();
    // What `/retry` can send again: the user's words, also when a line
    // asking for the answer in another language followed them, but not a
    // file or a picture handed over with them.
    let repeatable = plain
        || (!extras.only_this_brain
            && extras.images.is_empty()
            && sheet.is_none()
            && languages::is_for_brain(user_text, stored_as));
    // What the user plainly asked to keep, in their own words: a tag that
    // dropped most of it is saved as they said it (`told::fuller`).
    let asked_facts = if plain {
        told::asked(user_text, &config.bot.name).facts
    } else {
        Vec::new()
    };
    let fuller = |event: ReplyEvent| match event {
        ReplyEvent::Remember(fact) => {
            ReplyEvent::Remember(told::fuller(&fact, &asked_facts).unwrap_or(fact))
        }
        event => event,
    };
    memory.set_asked(repeatable.then(|| Asked {
        text: stored_as.to_string(),
        answered: replaces,
    }));
    // The time and the date come straight from the clock: a model can have
    // both in front of it and still say it cannot see them.
    let told = plain
        .then(|| clock::asked(user_text, &config.bot.name))
        .flatten()
        .map(|ask| clock::answer(ask, &now, hours::for_config(config)));
    let weather = if plain && !private && told.is_none() {
        weather::answer(config, memory, session, user_text).await?
    } else {
        None
    };
    if let Some(text) = weather {
        // A place name returned by the service is plain text, never markup.
        let event = ReplyEvent::Sentence(text);
        on_event(&event);
        events.push(event);
    } else if let Some(reply) = told.or(egg) {
        // The bot answers this one itself; no brain is asked.
        for event in parser.push(&reply) {
            on_event(&event);
            events.push(event);
        }
    } else {
        // The page reader may open links the user sent; only the addresses
        // are kept, for a few hours, and nothing in a private conversation.
        if !private {
            if let Ok(paths) = alwaysbot_core::paths::Paths::discover() {
                alwaysbot_core::links::note_user_links(&paths, user_text);
            }
        }
        let composed = compose(
            memory,
            config,
            user_text,
            stored_as,
            &extras,
            replaces,
            &eggs,
            &now,
            alwaysbot_core::timing::mark,
        )?;
        let request = composed.request;
        given = composed.given;
        if !given.is_empty() {
            let titles: Vec<&str> = given.iter().map(|e| e.title.as_str()).collect();
            activity::record_for(
                memory,
                Entry::new(
                    activity::Kind::Read,
                    format!("read {} matching note(s) for the brain", titles.len()),
                )
                .target(titles.join(", "))
                .allowed_by(AllowedBy::Setting("a connected notes folder".to_string()))
                .reach(brain.reach()),
            );
        }
        // With notes or a handed file in the prompt, no lookup on the web
        // runs without a question.
        let own_words = user_text == stored_as || languages::is_for_brain(user_text, stored_as);
        let _private =
            (extras.only_this_brain || !given.is_empty() || !own_words).then(PrivatePrompt::new);
        alwaysbot_core::timing::mark(&format!(
            "prompt ready ({} characters of instructions, {} earlier messages); asking the brain",
            request.system.chars().count(),
            request.history.len()
        ));

        let (sink, mut chunks) = unbounded_channel::<String>();
        let reply = async {
            let result = brain.answer(&request, &sink).await;
            drop(sink);
            result
        };
        // A weather card waits for the end of the reply: only then is it
        // known whether a tool looked the value up.
        let mut held_cards = Vec::new();
        let consume = async {
            let mut first = true;
            while let Some(chunk) = chunks.recv().await {
                if std::mem::take(&mut first) {
                    alwaysbot_core::timing::mark("first words from the brain");
                }
                for event in parser.push(&chunk) {
                    if matches!(event, ReplyEvent::Sentence(_)) {
                        alwaysbot_core::timing::first_sentence();
                    }
                    if matches!(&event, ReplyEvent::Card(card) if card.needs_a_lookup()) {
                        held_cards.push(event);
                        continue;
                    }
                    if let Some(line) = here.take_if(|_| on_sheet(&event)) {
                        on_event(&line);
                        events.push(line);
                    }
                    let event = fuller(timed(event, hours_now));
                    on_event(&event);
                    events.push(event);
                }
            }
        };
        let (result, ()) = tokio::join!(reply, consume);
        alwaysbot_core::timing::mark("the brain finished its reply");
        let answered = result?.origin;
        for event in held_cards {
            let event = timed(
                checked_card(event, answered.tools_ran.as_deref()),
                hours_now,
            );
            on_event(&event);
            events.push(event);
        }
        if answered.left_this_computer() {
            record_sent(memory, &answered);
        }
        origin = Some(answered);
    }

    let tools_ran = origin.as_ref().and_then(|origin| origin.tools_ran.clone());
    for event in parser.finish() {
        if let Some(line) = here.take_if(|_| on_sheet(&event)) {
            on_event(&line);
            events.push(line);
        }
        let event = fuller(timed(checked_card(event, tools_ran.as_deref()), hours_now));
        on_event(&event);
        events.push(event);
    }
    // Links to the notes the answer came from: shown, never said.
    let said: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            ReplyEvent::Sentence(text) | ReplyEvent::Shown(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    let sources = notes::sources::source_lines(&given, parser.cited(), &said);
    for line in sources {
        let event = ReplyEvent::Shown(line);
        on_event(&event);
        events.push(event);
    }

    if replaces {
        memory.drop_last_exchange(stored_as)?;
    }

    // A model can promise to remember and leave out the tag that saves it.
    if plain && origin.is_some() {
        for fact in missed_facts(memory, &config.bot.name, user_text, &events, private)? {
            let event = ReplyEvent::Remember(fact);
            on_event(&event);
            events.push(event);
        }
    }

    let source = memory.add_turn(session, Role::User, stored_as)?;
    memory.add_turn(session, Role::Bot, &stored_text(&events))?;
    if let Some(asked) = memory.asked() {
        memory.set_asked(Some(Asked {
            answered: true,
            ..asked
        }));
    }
    let writable = || config.memory.vaults.iter().filter(|vault| vault.write);
    let mut notes_after = Vec::new();
    for event in &events {
        match event {
            ReplyEvent::Remember(_) if private => {
                let note = "not saved: this conversation is private".to_string();
                if !notes_after.contains(&note) {
                    notes_after.push(note);
                }
            }
            ReplyEvent::Remember(fact) => {
                if memory.remember_from(fact, source)? {
                    for vault in writable() {
                        // The vault is a mirror; a failed write must not
                        // lose the reply.
                        let _ = notes::write_fact(vault, fact, eggs.today);
                    }
                }
            }
            ReplyEvent::Forget(what) => {
                // Runs after this exchange was stored, so the request to
                // forget, which repeats the thing, goes too. The note says
                // what was really removed, whatever the brain claimed.
                let report = forgetting::forget(
                    memory,
                    &config.memory.vaults,
                    Target::Described(what),
                    true,
                )?;
                if !report.is_empty() {
                    activity::record_for(
                        memory,
                        Entry::new(activity::Kind::Memory, "forgot something you asked me to")
                            .allowed_by(AllowedBy::YouAsked),
                    );
                }
                notes_after.push(report.describe());
            }
            ReplyEvent::Mood(_)
            | ReplyEvent::Sentence(_)
            | ReplyEvent::Trick(_)
            | ReplyEvent::Card(_)
            | ReplyEvent::Remind { .. }
            | ReplyEvent::Sheet(_)
            | ReplyEvent::SheetText(_)
            | ReplyEvent::Move(_)
            | ReplyEvent::Shown(_)
            | ReplyEvent::Note(_) => {}
        }
    }
    if broken_promise(memory, &events, began) {
        notes_after.push(
            "nothing runs in the background, so I can't come back to this by myself; ask me \
             again, or ask for a reminder"
                .to_string(),
        );
    } else if let Some(note) = made_up_watch(memory, &events, began) {
        notes_after.push(note);
    }
    if private {
        // Nothing was kept, so nothing is handed back as remembered either:
        // the note above says so instead.
        events.retain(|event| !matches!(event, ReplyEvent::Remember(_)));
    }
    for text in notes_after {
        let event = ReplyEvent::Note(text);
        on_event(&event);
        events.push(event);
    }
    Ok(TurnOutcome { events, origin })
}

/// Whether this puts words on a sheet.
fn on_sheet(event: &ReplyEvent) -> bool {
    matches!(event, ReplyEvent::SheetText(text) if !text.trim().is_empty())
}

/// Whether the reply says it will come back by itself and nothing is there
/// to make that true: no reminder in it, and no job that runs or began
/// with it.
fn broken_promise(memory: &Memory, events: &[ReplyEvent], began: i64) -> bool {
    use alwaysbot_core::jobs;
    let reminds = |event: &ReplyEvent| matches!(event, ReplyEvent::Remind { .. });
    if events.iter().any(reminds) || !jobs::promises_to_return(&stored_text(events)) {
        return false;
    }
    let working = memory.folder().is_some_and(|home| {
        jobs::all(home)
            .iter()
            .any(|job| job.ended.is_none() || job.started >= began)
    });
    !working
}

/// What to say when the reply claims that something is looked at again and
/// again, and no watch of AlwaysBot's own does it.
fn made_up_watch(memory: &Memory, events: &[ReplyEvent], began: i64) -> Option<String> {
    use alwaysbot_core::canvas::item::monitor;
    use alwaysbot_core::{jobs, watches};
    let said = stored_text(events);
    let reminds = |event: &ReplyEvent| matches!(event, ReplyEvent::Remind { .. });
    if !jobs::claims_to_watch(&said) || events.iter().any(reminds) {
        return None;
    }
    let address = monitor::address(&said).map(|check| check.called());
    if let Some(home) = memory.folder() {
        let saved = watches::Watches::load(&home.join(watches::FILE));
        if address
            .as_deref()
            .is_some_and(|name| saved.looks_after(name))
        {
            return None;
        }
        let agent = jobs::all(home)
            .iter()
            .any(|job| job.ended.is_none() || job.started >= began);
        if agent {
            let how = match &address {
                Some(name) => format!("say \u{201c}monitor {name}\u{201d}"),
                None => "say \u{201c}monitor\u{201d} and an address".to_string(),
            };
            return Some(format!(
                "that runs inside the coding agent and ends when the agent does; for a check \
                 that goes on, {how}"
            ));
        }
    }
    Some(match address {
        Some(name) => format!(
            "nothing checks this in the background yet; say \u{201c}monitor {name}\u{201d} and I \
             really will"
        ),
        None => "nothing runs in the background, so I'm not checking this by myself; ask me \
                 again, or ask for a reminder"
            .to_string(),
    })
}

/// Facts the user asked to keep, or the reply promised to, that the brain
/// did not tag with `[remember: …]` (see [`told`]). A brain that tagged
/// anything is trusted to have tagged what matters. Facts already saved are
/// left out. In a private conversation only a plain request counts, so its
/// "not saved" note answers a request and nothing else.
fn missed_facts(
    memory: &Memory,
    bot_name: &str,
    user_text: &str,
    events: &[ReplyEvent],
    private: bool,
) -> Result<Vec<String>, MemoryError> {
    let handled = |event: &ReplyEvent| {
        matches!(
            event,
            ReplyEvent::Remember(_) | ReplyEvent::Forget(_) | ReplyEvent::Remind { .. }
        )
    };
    if events.iter().any(handled) {
        return Ok(Vec::new());
    }
    let asked = told::asked(user_text, bot_name);
    let mut facts = asked.facts;
    if asked.earlier {
        let before = memory.recent_turns(1)?;
        let before = before.iter().find(|turn| turn.role == Role::User);
        facts.extend(before.and_then(|turn| told::earlier(&turn.text, bot_name)));
    }
    if facts.is_empty() && !private && told::promised(&stored_text(events)) {
        facts.extend(told::statement(user_text, bot_name));
    }
    let known = memory.facts(usize::MAX)?;
    facts.retain(|fact| {
        let fact = fact.to_lowercase();
        !known.iter().any(|known| known.text.to_lowercase() == fact)
    });
    Ok(facts)
}

/// Saves the fact `/remember` names, the way one the brain asks to keep
/// is saved. Returns the answer and the fact, when it is a new one.
fn remember(
    memory: &Memory,
    config: &Config,
    fact: &str,
    today: chrono::NaiveDate,
) -> Result<(&'static str, Option<String>), MemoryError> {
    let fact = fact.split_whitespace().collect::<Vec<_>>().join(" ");
    let fact = match fact.get(..5) {
        Some(lead) if lead.eq_ignore_ascii_case("that ") => fact[5..].to_string(),
        _ => fact,
    };
    if memory.private()? {
        return Ok((
            "[neutral] This conversation is private, so I'm not saving anything. /private \
             ends it.",
            None,
        ));
    }
    if fact.chars().count() > LONGEST_FACT {
        return Ok((
            "[neutral] That's too long to keep in mind. Say \"take a note:\" and the words, \
             and I'll save it in your notes.",
            None,
        ));
    }
    if !memory.remember_from(&fact, None)? {
        return Ok(("[happy] I knew that already.", None));
    }
    for vault in config.memory.vaults.iter().filter(|vault| vault.write) {
        // The vault is a mirror; a failed write must not lose the fact.
        let _ = notes::write_fact(vault, &fact, today);
    }
    Ok(("[happy] Got it, I'll remember that.", Some(fact)))
}

/// The bot's newest answer in the conversation, for `/copy`.
fn last_answer(memory: &Memory) -> Result<Option<String>, MemoryError> {
    Ok(memory
        .recent_turns(1)?
        .into_iter()
        .rev()
        .find(|turn| turn.role == Role::Bot && !turn.text.trim().is_empty())
        .map(|turn| turn.text))
}

/// Why the brain in use cannot look anything up on the web, for `/search`;
/// `None` when it can. Sending the question anyway would get an answer
/// from the model's training that reads like a search.
fn no_web(brain: &BrainConfig) -> Option<&'static str> {
    match brain.kind {
        BrainKind::Direct if !matches!(brain.direct_target(), DirectTarget::Agent(_)) => Some(
            "[neutral] What answers you now is a plain model that can't search the web. A \
             coding agent can, and so can Symbiont with a search tool; /brain switches.",
        ),
        BrainKind::Symbiont => {
            let has_search = alwaysbot_core::paths::Paths::discover().is_ok_and(|paths| {
                paths
                    .symbiont()
                    .join("tools")
                    .join(format!("{}.clad.toml", alwaysbot_core::web::SEARCH_TOOL))
                    .exists()
            });
            (!has_search).then_some(
                "[neutral] I have no search tool yet. `alwaysbot search use` in a terminal \
                 adds one.",
            )
        }
        _ => None,
    }
}

/// A request and the note excerpts in it.
struct Composed {
    request: BrainRequest,
    given: Vec<notes::Excerpt>,
}

/// Puts the request for `user_text` together from what is remembered. It
/// only reads: nothing is stored, logged or sent. `mark` gets the timing
/// lines.
#[allow(clippy::too_many_arguments)]
fn compose(
    memory: &Memory,
    config: &Config,
    user_text: &str,
    stored_as: &str,
    extras: &Extras,
    replaces: bool,
    eggs: &EggContext<'_>,
    now: &DateTime<Local>,
    mark: fn(&str),
) -> Result<Composed, MemoryError> {
    let private = memory.private()?;
    let mut recent = memory.recent_turns(
        config
            .memory
            .history_turns
            .saturating_add(usize::from(replaces)),
    )?;
    if replaces {
        // The answer being replaced is not shown to the brain, which
        // would only repeat it.
        if Memory::ends_with_exchange(&recent, stored_as) {
            recent.truncate(recent.len() - 2);
        }
        let fits = config.memory.history_turns.saturating_mul(2);
        recent.drain(..recent.len().saturating_sub(fits));
    }
    let history = stamped(recent, now, hours::for_config(config));
    // Every request carries the pinned and newest facts; once there
    // are more than fit, the rest are looked up for this message.
    let chosen = lookup::choose_facts(
        &memory.facts(usize::MAX)?,
        user_text,
        config.memory.max_facts,
    );
    let facts = chosen.standing.clone();
    let entries = memory.latest_summaries(journal::LOOKBACK)?;
    let recall = journal::recall(&entries, now.to_utc());
    // The bot introduces itself only when it has truly never talked
    // with this user: nothing said, kept or summarized, the conversation
    // never cleared, and not a private one (a private conversation
    // leaves nothing behind, so it would greet every time).
    let first_conversation = !private
        && history.is_empty()
        && entries.is_empty()
        && facts.is_empty()
        && memory.turn_count()? == 0
        && memory.cleared_at()?.is_none();
    // The clock comes first: every brain knows the time without a tool.
    let mut day = vec![clock::now_note(
        now,
        clock::zone_name().as_deref(),
        hours::for_config(config),
    )];
    day.extend(clock::place_note(&config.bot.location));
    day.push(alwaysbot_core::units::note(
        alwaysbot_core::units::for_config(config),
    ));
    // While the history does not reach back past a clear, the brain is
    // told about it, so "was it cleared?" gets a true answer.
    let full = config.memory.history_turns.saturating_mul(2);
    if let Some(at) = memory.cleared_at()?.filter(|_| history.len() < full) {
        day.push(commands::cleared_note(&at.with_timezone(&Local), now));
    }
    if private {
        day.push(commands::PRIVATE_NOTE.to_string());
    }
    if extras.canvas {
        day.push(alwaysbot_core::canvas::compose::PROMPT_NOTE.to_string());
    }
    let reminders = alwaysbot_core::paths::Paths::discover()
        .map(|paths| alwaysbot_core::reminders::Reminders::load(&paths.reminders()))
        .unwrap_or_default();
    day.push(alwaysbot_core::reminders::prompt_note(
        &reminders,
        now.with_timezone(&Local),
    ));
    day.extend(alwaysbot_core::playing::note());
    day.extend(day_notes(eggs, first_conversation));
    let vaults = &config.memory.vaults;
    let found = (!vaults.is_empty()).then(|| {
        // A handed file is looked up by its short line, not its whole
        // text: that would pull in unrelated notes and crowd the
        // model's context.
        // Tests keep out of the user's own search index.
        let index = notes::default_index().filter(|_| !cfg!(test));
        notes::look_up_in(
            index.as_deref(),
            vaults,
            stored_as,
            config.memory.note_excerpts,
            config.memory.note_excerpt_chars,
            RECENT_NOTES_IN_PROMPT,
        )
    });
    if found.is_some() {
        mark("notes searched");
    }
    let (shelf, excerpts) = match &found {
        Some(found) => (Some(&found.shelf), found.excerpts.as_slice()),
        None => (None, &[][..]),
    };
    let given = excerpts.to_vec();
    // The time of this message sits right next to it, so the brain
    // does not take the time from an earlier answer in the history.
    let user = format!(
        "{} {user_text}",
        clock::sent_mark(now, now, hours::for_config(config))
    );
    // What changes every message (the clock, matching notes) goes with
    // the message, so everything before it stays the same and a model
    // server can reuse its work on it (`prompt::turn_context`).
    // A message that reaches back to an earlier conversation gets the
    // best matching exchanges older than the history sent anyway.
    let past = if lookup::reaches_back(user_text) {
        let found = lookup::past_exchanges(
            memory,
            user_text,
            config.memory.history_turns.saturating_mul(2),
            lookup::PAST_EXCHANGES,
        )?;
        mark("earlier conversations searched");
        found
    } else {
        Vec::new()
    };
    let mut context = turn_context(&day, shelf, excerpts);
    context.push_str(&lookup::context(&chosen.related, &past));
    let sent = format!(
        "{CONTEXT_HEAD}{context}\n\n{MESSAGE_HEAD}\n{user}",
        context = context.trim_end()
    );
    let request = BrainRequest {
        system: {
            let mut system = system_prompt(&config.bot, &facts, &recall, &[], None, &[]);
            if chosen.more {
                system.push_str(lookup::MORE_FACTS);
            }
            system
        },
        history,
        user: sent,
        question_only: (!extras.only_this_brain)
            .then(|| Box::new(question_only(config, now, user))),
        self_report: true,
        images: extras.images.clone(),
        vision_model: extras.vision_model.clone(),
    };
    Ok(Composed { request, given })
}

/// The request a message would make right now, for starting on it before
/// the user is done talking ([`crate::early`]), with the canvas open or not.
/// It leaves no trace.
pub(crate) fn request_for(
    memory: &Memory,
    config: &Config,
    user_text: &str,
    stored_as: &str,
    canvas: bool,
) -> Result<BrainRequest, MemoryError> {
    let now = Local::now();
    compose(
        memory,
        config,
        user_text,
        stored_as,
        &Extras {
            canvas,
            ..Extras::default()
        },
        false,
        &egg_context(config, &now),
        &now,
        |_| {},
    )
    .map(|composed| composed.request)
}

fn egg_context<'a>(config: &'a Config, now: &DateTime<Local>) -> EggContext<'a> {
    EggContext {
        bot_name: &config.bot.name,
        born: config.bot.born,
        today: now.date_naive(),
        hour: now.hour(),
        entropy: u64::from(now.timestamp_subsec_nanos()),
    }
}

/// A card with its clock times written the user's way (`hours::Hours`), so
/// a time card never switches between 15:40 and 3:40 PM with the model's
/// wording. Other events pass as they are.
fn timed(event: ReplyEvent, (hours, now): (Hours, (u32, u32))) -> ReplyEvent {
    match event {
        ReplyEvent::Card(card) => ReplyEvent::Card(card.in_hours(hours, now)),
        other => other,
    }
}

/// A card as it may be shown: a weather value that no tool looked up this
/// turn is replaced by a "not available" card, so a model's guess never
/// passes for a lookup. Other events pass as they are.
fn checked_card(event: ReplyEvent, tools_ran: Option<&[String]>) -> ReplyEvent {
    match event {
        ReplyEvent::Card(card) if !card.backed_by(tools_ran) => {
            ReplyEvent::Card(alwaysbot_core::card::Card::not_available(card.icon))
        }
        other => other,
    }
}

/// Notes in the activity log that a message went to a brain off this
/// computer: which brain, where, and whether it got just the question. The
/// message itself is never logged.
fn record_sent(memory: &Memory, origin: &Origin) {
    let (what, why) = if origin.question_only {
        (
            "sent just your question (no memory, notes or history)",
            "the cloud fallback".to_string(),
        )
    } else {
        (
            "sent your message with its context",
            format!("brain = {}", origin.brain),
        )
    };
    activity::record_for(
        memory,
        Entry::new(activity::Kind::Sent, what)
            .brain(origin.brain.clone())
            .reach(origin.reach)
            .allowed_by(AllowedBy::Setting(why)),
    );
}

/// How many things are remembered about the user, for `/known` where no
/// window can show them.
fn known_count(memory: &Memory) -> Result<usize, MemoryError> {
    Ok(memory.facts(usize::MAX)?.len() + memory.stored_summaries()?.len())
}

/// The request without anything private: who the bot is, the time and the
/// question. No memory, summaries, notes, history or location.
/// What the newest message starts with, before this turn's context.
const CONTEXT_HEAD: &str =
    "Context added by AlwaysBot for this message (the user did not write this):";
/// What comes between the context and the user's own words.
const MESSAGE_HEAD: &str = "The user's message:";

fn question_only(config: &Config, now: &DateTime<Local>, user: String) -> BrainRequest {
    let bot = alwaysbot_core::config::BotConfig {
        location: String::new(),
        ..config.bot.clone()
    };
    // The units, but not the place they were worked out from.
    let day = [
        clock::now_note(
            now,
            clock::zone_name().as_deref(),
            hours::for_config(config),
        ),
        alwaysbot_core::units::note(alwaysbot_core::units::for_config(config)),
    ];
    let mut system = system_prompt(&bot, &[], &Recall::default(), &day, None, &[]);
    system.push_str("\n\n");
    system.push_str(QUESTION_ONLY_NOTE);
    BrainRequest {
        system,
        history: Vec::new(),
        user,
        question_only: None,
        self_report: true,
        ..Default::default()
    }
}

/// Puts the time each user message was sent in front of it. Only the request
/// sees these marks; memory keeps the words as they were said.
fn stamped(mut history: Vec<Turn>, now: &DateTime<Local>, hours: Hours) -> Vec<Turn> {
    for turn in &mut history {
        // A turn whose time could not be read has none to show.
        if turn.role == Role::User && turn.at.timestamp() != 0 {
            let at = turn.at.with_timezone(&Local);
            turn.text = format!("{} {}", clock::sent_mark(&at, now, hours), turn.text);
        }
    }
    history
}

/// Asks the brain what of a finished session is worth keeping and stores
/// it in the journal (see [`journal`]): lessons, open items, things learned
/// about the user and topics, one entry each. A session with nothing worth
/// keeping leaves nothing. `exchanges` is how many exchanges the session
/// had; short sessions are skipped because their turns are still in the
/// recent history. Returns whether anything was kept.
pub async fn summarise_session(
    brain: &dyn Brain,
    memory: &Memory,
    config: &Config,
    session: &str,
    exchanges: usize,
) -> Result<bool, TurnError> {
    // A private conversation leaves nothing behind.
    if exchanges < 2 || memory.private()? {
        return Ok(false);
    }
    let history = memory.recent_turns(exchanges)?;
    // A /clear in the session may have left too little to sum up.
    if history.len() < 4 {
        return Ok(false);
    }
    let now = Local::now();
    let earlier = journal::recall(&memory.latest_summaries(journal::LOOKBACK)?, now.to_utc());
    let today = now.format("%A, %Y-%m-%d, %H:%M").to_string();
    let request = BrainRequest {
        system: journal::writer_prompt(&config.bot.name, &today, &earlier),
        // The conversation goes in as one text to read, so the brain writes
        // about it as a note-taker instead of carrying it on.
        history: Vec::new(),
        user: journal::transcript(&config.bot.name, &history),
        // A journal entry is made of the conversation itself, so it is never
        // sent to a fallback in the cloud.
        question_only: None,
        self_report: false,
        ..Default::default()
    };
    let (sink, _chunks) = unbounded_channel();
    let reply = brain.reply(&request, &sink).await?;
    let user_words: Vec<&str> = history
        .iter()
        .filter(|turn| turn.role == Role::User)
        .map(|turn| turn.text.as_str())
        .collect();
    let items: Vec<_> = journal::parse(&reply, &earlier.open_texts())
        .into_iter()
        .filter(|item| journal::backed(item, &user_words))
        .collect();
    if items.is_empty() {
        return Ok(false);
    }
    let today = now.date_naive();
    let writable = || config.memory.vaults.iter().filter(|vault| vault.write);
    let mut known: Vec<String> = memory
        .facts(usize::MAX)?
        .into_iter()
        .map(|fact| fact.text)
        .collect();
    for item in &items {
        let line = item.line();
        memory.add_summary(session, &line)?;
        // A fact the conversation missed with [remember] joins the facts,
        // which every request carries.
        let journal = alwaysbot_core::memory::Learned::Journal;
        if item.kind == Kind::Learned
            && !journal::repeats(&item.text, &known)
            && memory.remember_as(&item.text, None, &journal)?
        {
            known.push(item.text.clone());
            for vault in writable() {
                let _ = notes::write_fact(vault, &item.text, today);
            }
        }
        for vault in writable() {
            // The vault is a mirror; a failed write must not lose the entry.
            let _ = notes::write_summary(vault, &line, today);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alwaysbot_core::reply::spoken_text;
    use alwaysbot_core::Mood;
    use async_trait::async_trait;
    use std::sync::Mutex;
    use tokio::sync::mpsc::UnboundedSender;

    /// Replies with fixed chunks and records the requests it saw.
    struct Scripted {
        chunks: Vec<&'static str>,
        seen: Mutex<Vec<BrainRequest>>,
    }

    impl Scripted {
        fn new(chunks: &[&'static str]) -> Self {
            Self {
                chunks: chunks.to_vec(),
                seen: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl Brain for Scripted {
        fn name(&self) -> &str {
            "scripted"
        }

        async fn reply(
            &self,
            request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            self.seen.lock().unwrap().push(request.clone());
            if self.chunks.is_empty() {
                return Err(BrainError::failed("scripted", "no reply"));
            }
            for chunk in &self.chunks {
                let _ = sink.send((*chunk).to_string());
            }
            Ok(self.chunks.concat())
        }
    }

    #[tokio::test]
    async fn looked_up_facts_and_earlier_talk_go_with_the_message_only() {
        let memory = Memory::in_memory().unwrap();
        let mut config = Config::default();
        config.memory.max_facts = 12;
        config.memory.history_turns = 2;
        memory.remember("The user's name is Robin").unwrap();
        memory.remember("The boiler was serviced in March").unwrap();
        for i in 0..20 {
            memory.remember(&format!("filler fact {i}")).unwrap();
        }
        memory
            .add_turn("s0", Role::User, "the boiler is clicking again")
            .unwrap();
        memory
            .add_turn("s0", Role::Bot, "Sounds like the igniter.")
            .unwrap();
        for i in 0..4 {
            memory
                .add_turn("s0", Role::User, &format!("hi {i}"))
                .unwrap();
            memory.add_turn("s0", Role::Bot, "hello").unwrap();
        }
        let brain = Scripted::new(&["[happy] In March."]);
        take_turn(
            &brain,
            &memory,
            &config,
            "s1",
            "what did I tell you about the boiler?",
            |_| {},
        )
        .await
        .unwrap();
        let seen = brain.seen.lock().unwrap();
        let request = &seen[0];
        assert!(request.system.contains("name is Robin"), "pinned core fact");
        assert!(!request.system.contains("serviced in March"));
        assert!(request.system.contains("You remember more"));
        assert!(request.user.contains("serviced in March"), "looked up");
        assert!(request.user.contains("igniter"), "earlier talk found");
        let plain = request.question_only.as_ref().unwrap();
        assert!(!plain.user.contains("igniter") && !plain.user.contains("serviced"));
        assert!(!plain.system.contains("serviced") && !plain.system.contains("igniter"));
    }

    #[tokio::test]
    async fn a_message_to_the_cloud_is_logged_without_its_words() {
        let dir = tempfile::tempdir().unwrap();
        let memory = Memory::open(&dir.path().join("memory.db")).unwrap();
        let config = Config::default();
        // The stand-in brain counts as the cloud, like any brain that does
        // not say where it runs.
        let brain = Scripted::new(&["[happy] Sure."]);
        take_turn(&brain, &memory, &config, "s1", "my secret plan", |_| {})
            .await
            .unwrap();
        let log = activity::read_in(dir.path());
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].entry.kind, activity::Kind::Sent);
        assert_eq!(log[0].entry.brain.as_deref(), Some("scripted"));
        assert!(!log[0].line().contains("secret"));

        // Asking what was done is answered here and counts it.
        let brain = Scripted::new(&[]);
        let events = take_turn(
            &brain,
            &memory,
            &config,
            "s1",
            "What have you done today?",
            |_| {},
        )
        .await
        .unwrap()
        .events;
        assert!(stored_text(&events).contains("1 thing"), "{events:?}");
        assert!(brain.seen.lock().unwrap().is_empty());
    }

    /// A plain model: no tools, so it looks nothing up.
    struct NoTools(Scripted);

    #[async_trait]
    impl Brain for NoTools {
        fn name(&self) -> &str {
            "plain"
        }

        fn may_use_tools(&self) -> bool {
            false
        }

        async fn reply(
            &self,
            request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            self.0.reply(request, sink).await
        }
    }

    #[tokio::test]
    async fn a_weather_card_no_tool_looked_up_is_not_available() {
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        let reply = &[
            "[happy] It is lovely. [card: sun | 18° | Clear in ",
            "Lisbon]",
        ];
        let cards = |events: &[ReplyEvent]| -> Vec<alwaysbot_core::card::Card> {
            events
                .iter()
                .filter_map(|event| match event {
                    ReplyEvent::Card(card) => Some(card.clone()),
                    _ => None,
                })
                .collect()
        };
        let plain = NoTools(Scripted::new(reply));
        let events = take_turn(&plain, &memory, &config, "s1", "weather?", |_| {})
            .await
            .unwrap()
            .events;
        let shown = cards(&events);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].big, "n/a");
        assert!(!format!("{events:?}").contains("18°"));

        // A brain that does not say which tools it ran keeps its card.
        let unknown = Scripted::new(reply);
        let events = take_turn(&unknown, &memory, &config, "s2", "weather?", |_| {})
            .await
            .unwrap()
            .events;
        assert_eq!(cards(&events)[0].big, "18°");
    }

    #[tokio::test]
    async fn stores_the_exchange_and_remembered_facts() {
        let brain = Scripted::new(&[
            "[hap",
            "py] Nice to meet you, Sam! [remember: ",
            "name is Sam]",
        ]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();

        let mut seen = Vec::new();
        let events = take_turn(&brain, &memory, &config, "s1", "I'm Sam", |e| {
            seen.push(e.clone());
        })
        .await
        .unwrap()
        .events;

        assert_eq!(events, seen);
        assert_eq!(events[0], ReplyEvent::Mood(Mood::Happy));
        let turns = memory.recent_turns(5).unwrap();
        assert_eq!(turns[0].text, "I'm Sam");
        assert_eq!(turns[1].text, "Nice to meet you, Sam!");
        assert_eq!(memory.facts(5).unwrap()[0].text, "name is Sam");

        // The next request carries the fact and the history.
        take_turn(&brain, &memory, &config, "s1", "hello again", |_| {})
            .await
            .unwrap();
        let requests = brain.seen.lock().unwrap();
        assert!(requests[1].full().contains("- name is Sam"));
        assert_eq!(requests[1].history.len(), 2);
    }

    #[tokio::test]
    async fn a_promise_to_come_back_needs_something_that_does() {
        use alwaysbot_core::jobs;
        let dir = tempfile::tempdir().unwrap();
        let memory = Memory::open(&dir.path().join("memory.db")).unwrap();
        let config = Config::default();
        let warned = |events: &[ReplyEvent]| {
            events
                .iter()
                .any(|e| matches!(e, ReplyEvent::Note(note) if note.contains("can't come back")))
        };
        let brain = Scripted::new(&["[happy] I'll tell you when it's finished."]);
        assert!(warned(&turn(&brain, &memory, &config, "fetch them").await));
        let owner = jobs::this_program();
        jobs::start(dir.path(), jobs::Kind::Skill, "records", "sync", &owner).unwrap();
        assert!(!warned(&turn(&brain, &memory, &config, "fetch them").await));
    }

    #[tokio::test]
    async fn a_promise_to_remember_without_the_tag_is_kept() {
        let brain = Scripted::new(&["[happy] I will remember that your nickname is Ziggy."]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        let said = "My nickname is Ziggy. Please remember that.";

        let mut seen = Vec::new();
        let events = take_turn(&brain, &memory, &config, "s1", said, |e| {
            seen.push(e.clone());
        })
        .await
        .unwrap()
        .events;
        let fact = "the user's nickname is Ziggy".to_string();
        assert!(events.contains(&ReplyEvent::Remember(fact.clone())));
        assert_eq!(events, seen, "the chat says it was remembered");
        let facts = memory.facts(5).unwrap();
        assert_eq!(facts[0].text, fact);
        assert!(facts[0].source.is_some());

        // Said again, it is neither saved nor announced twice.
        let events = take_turn(&brain, &memory, &config, "s1", said, |_| {})
            .await
            .unwrap()
            .events;
        assert!(!events.iter().any(|e| matches!(e, ReplyEvent::Remember(_))));

        // A promise alone is kept too, but not one about a question.
        for said in ["What is my nickname?", "I'm vegetarian"] {
            take_turn(&brain, &memory, &config, "s1", said, |_| {})
                .await
                .unwrap();
        }
        let texts: Vec<_> = memory
            .facts(9)
            .unwrap()
            .into_iter()
            .map(|f| f.text)
            .collect();
        assert_eq!(texts, [fact.as_str(), "the user is vegetarian"]);
    }

    #[tokio::test]
    async fn remember_that_on_its_own_keeps_the_message_before() {
        let brain = Scripted::new(&["[happy] Okay."]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        for said in ["The gate code is 4417.", "Remember that."] {
            take_turn(&brain, &memory, &config, "s1", said, |_| {})
                .await
                .unwrap();
        }
        assert_eq!(memory.facts(5).unwrap()[0].text, "The gate code is 4417");
    }

    #[tokio::test]
    async fn a_brain_that_tags_the_fact_is_left_to_it() {
        let brain = Scripted::new(&["[happy] Hi! [remember: goes by Ziggy]"]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        take_turn(&brain, &memory, &config, "s1", "My name is Ziggy", |_| {})
            .await
            .unwrap();
        let facts = memory.facts(5).unwrap();
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].text, "goes by Ziggy");
    }

    #[tokio::test]
    async fn a_missed_fact_is_not_kept_in_a_private_conversation() {
        let brain = Scripted::new(&["[happy] I'll remember that."]);
        let memory = Memory::in_memory().unwrap();
        memory.set_private(true).unwrap();
        let config = Config::default();
        let events = take_turn(
            &brain,
            &memory,
            &config,
            "s1",
            "Remember that I'm vegetarian",
            |_| {},
        )
        .await
        .unwrap()
        .events;
        assert!(memory.facts(5).unwrap().is_empty());
        assert!(events
            .iter()
            .any(|e| matches!(e, ReplyEvent::Note(n) if n.contains("not saved"))));
    }

    #[tokio::test]
    async fn easter_eggs_are_answered_without_the_brain() {
        let brain = Scripted::new(&[]);
        let memory = Memory::in_memory().unwrap();
        let mut config = Config::default();

        let events = take_turn(&brain, &memory, &config, "s1", "Do a barrel roll!", |_| {})
            .await
            .unwrap()
            .events;
        assert!(events.contains(&ReplyEvent::Trick(alwaysbot_core::Trick::Spin)));
        assert!(brain.seen.lock().unwrap().is_empty());
        assert_eq!(memory.recent_turns(5).unwrap().len(), 2);

        // Switched off, the same words go to the brain (which fails here).
        config.bot.easter_eggs = false;
        let result = take_turn(&brain, &memory, &config, "s1", "Do a barrel roll!", |_| {}).await;
        assert!(result.is_err());
        assert_eq!(brain.seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn move_asks_the_pet_for_the_characters_own_move_without_the_brain() {
        let brain = Scripted::new(&[]);
        let memory = Memory::in_memory().unwrap();
        let mut config = Config::default();
        config.bot.moves = vec!["kick".to_string()];
        let events = take_turn(&brain, &memory, &config, "s1", "/move kick", |_| {})
            .await
            .unwrap()
            .events;
        assert!(events.contains(&ReplyEvent::Move("kick".to_string())));
        let events = take_turn(&brain, &memory, &config, "s1", "/trick dance", |_| {})
            .await
            .unwrap()
            .events;
        assert!(events.contains(&ReplyEvent::Trick(alwaysbot_core::Trick::Dance)));
        assert!(brain.seen.lock().unwrap().is_empty());
        assert!(memory.recent_turns(5).unwrap().is_empty(), "not stored");
    }

    /// Runs one turn and returns its events.
    async fn turn(
        brain: &dyn Brain,
        memory: &Memory,
        config: &Config,
        text: &str,
    ) -> Vec<ReplyEvent> {
        take_turn(brain, memory, config, "s1", text, |_| {})
            .await
            .unwrap()
            .events
    }

    #[tokio::test]
    async fn retry_replaces_the_last_answer_and_hides_it_from_the_brain() {
        let brain = Scripted::new(&["[happy] Tea."]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        let none = turn(&brain, &memory, &config, "/retry").await;
        assert!(stored_text(&none).contains("nothing I can try again"));
        assert!(brain.seen.lock().unwrap().is_empty());

        turn(&brain, &memory, &config, "hello there").await;
        turn(&brain, &memory, &config, "coffee or tea?").await;
        let events = turn(&brain, &memory, &config, "/retry").await;
        assert!(
            matches!(&events[0], ReplyEvent::Note(note) if note.contains("coffee or tea?")),
            "{events:?}"
        );
        // Again after a retry works too.
        turn(&brain, &memory, &config, "/again").await;
        {
            let seen = brain.seen.lock().unwrap();
            assert_eq!(seen.len(), 4);
            for request in &seen[2..] {
                assert!(request.user.contains("coffee or tea?"));
                assert_eq!(request.history.len(), 2, "only the exchange before it");
            }
        }
        let kept: Vec<_> = memory.recent_turns(9).unwrap();
        assert_eq!(kept.len(), 4, "{kept:?}");
        assert_eq!(kept[2].text, "coffee or tea?");

        // Something to be forgotten is not brought back.
        turn(&brain, &memory, &config, "/forget coffee").await;
        assert!(memory.asked().is_none());
    }

    #[tokio::test]
    async fn retry_sends_a_message_again_whose_answer_failed() {
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        turn(&Scripted::new(&["Hi."]), &memory, &config, "hello there").await;
        let broken = Scripted::new(&[]);
        for text in ["what is up?", "/retry"] {
            let failed = take_turn(&broken, &memory, &config, "s1", text, |_| {}).await;
            assert!(failed.is_err());
        }
        assert_eq!(memory.recent_turns(9).unwrap().len(), 2, "nothing is lost");
        turn(&Scripted::new(&["The sky."]), &memory, &config, "/retry").await;
        let kept = memory.recent_turns(9).unwrap();
        assert_eq!(kept.len(), 4);
        assert_eq!(kept[3].text, "The sky.");

        // An answer whose retry fails stays.
        let failed = take_turn(&broken, &memory, &config, "s1", "/retry", |_| {}).await;
        assert!(failed.is_err());
        assert_eq!(memory.recent_turns(9).unwrap().len(), 4);
        turn(&Scripted::new(&["The roof."]), &memory, &config, "/retry").await;
        let kept = memory.recent_turns(9).unwrap();
        assert_eq!(kept.len(), 4);
        assert_eq!(kept[3].text, "The roof.");
    }

    #[tokio::test]
    async fn a_file_handed_over_is_not_retried_by_its_label() {
        let brain = Scripted::new(&["Done."]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        turn(&brain, &memory, &config, "hello there").await;
        let (sent, label) = ("Summarize this: a long file", "Summarize notes.md");
        take_turn_as(&brain, &memory, &config, "s1", sent, label, |_| {})
            .await
            .unwrap();
        let events = turn(&brain, &memory, &config, "/retry").await;
        assert!(stored_text(&events).contains("hand it to me once more"));
        assert_eq!(brain.seen.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn remember_saves_word_for_word_and_nothing_in_private() {
        let brain = Scripted::new(&[]);
        let memory = Memory::in_memory().unwrap();
        let vault = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        config.memory.vaults = vec![notes::Vault {
            path: vault.path().to_path_buf(),
            write: true,
        }];
        let events = turn(&brain, &memory, &config, "/remember that my bike  is red").await;
        assert!(events.contains(&ReplyEvent::Remember("my bike is red".to_string())));
        assert_eq!(memory.facts(5).unwrap()[0].text, "my bike is red");
        let mirror = vault.path().join(notes::BOT_FOLDER).join("Memory.md");
        assert!(std::fs::read_to_string(mirror).unwrap().contains("bike"));

        let events = turn(&brain, &memory, &config, "/remember my bike is red").await;
        assert!(stored_text(&events).contains("knew that already"));
        let long = format!("/remember {}", "a ".repeat(400));
        turn(&brain, &memory, &config, &long).await;
        turn(&brain, &memory, &config, "/remember").await;
        turn(&brain, &memory, &config, "/private").await;
        let events = turn(&brain, &memory, &config, "/remember my cat is Tom").await;
        assert!(stored_text(&events).contains("not saving anything"));
        assert_eq!(memory.facts(5).unwrap().len(), 1);
        assert!(brain.seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn search_asks_a_brain_that_can_and_says_so_when_it_cannot() {
        let brain = Scripted::new(&["At noon."]);
        let memory = Memory::in_memory().unwrap();
        let mut config = Config::default();
        let events = turn(&brain, &memory, &config, "/search tides in Porto").await;
        assert!(stored_text(&events).contains("can't search the web"));
        assert!(brain.seen.lock().unwrap().is_empty());

        config.brain.kind = BrainKind::Codex;
        turn(&brain, &memory, &config, "/search tides in Porto").await;
        let seen = brain.seen.lock().unwrap();
        let asked = "Search the web for tides in Porto";
        assert!(seen[0].user.contains(asked));
        assert!(alwaysbot_core::web::asks_for_web(asked));
        assert_eq!(memory.recent_turns(1).unwrap()[0].text, asked);
    }

    #[tokio::test]
    async fn version_and_the_last_answer_need_no_brain() {
        let brain = Scripted::new(&["[happy] Forty-two."]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        let events = turn(&brain, &memory, &config, "/version").await;
        let text = stored_text(&events);
        assert!(text.contains(
            alwaysbot_core::build_info::LONG_VERSION
                .split(' ')
                .next()
                .unwrap()
        ));
        assert!(!spoken_text(&events).contains("built"), "{events:?}");
        let events = turn(&brain, &memory, &config, "/copy").await;
        assert!(stored_text(&events).contains("nothing to copy"));
        turn(&brain, &memory, &config, "the answer?").await;
        assert_eq!(last_answer(&memory).unwrap().as_deref(), Some("Forty-two."));
    }

    #[tokio::test]
    async fn clear_is_handled_without_the_brain_and_the_brain_hears_of_it() {
        let brain = Scripted::new(&["[happy] Hi Sam."]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        take_turn(&brain, &memory, &config, "s1", "I'm Sam", |_| {})
            .await
            .unwrap();
        memory.remember("name is Sam").unwrap();

        let events = take_turn(&brain, &memory, &config, "s1", "/clear", |_| {})
            .await
            .unwrap()
            .events;
        assert_eq!(events[0], ReplyEvent::Mood(Mood::Happy));
        assert!(spoken_text(&events).contains("I cleared our conversation"));
        assert_eq!(
            brain.seen.lock().unwrap().len(),
            1,
            "the brain never saw /clear"
        );
        assert!(memory.recent_turns(10).unwrap().is_empty());
        assert_eq!(memory.facts(5).unwrap().len(), 1);

        // The next turn starts fresh, and the brain knows why.
        take_turn(&brain, &memory, &config, "s1", "was it cleared?", |_| {})
            .await
            .unwrap();
        let requests = brain.seen.lock().unwrap();
        assert!(requests[1].history.is_empty());
        assert!(requests[1].full().contains("cleared your conversation at"));
        assert!(requests[1].full().contains("- name is Sam"));
    }

    #[tokio::test]
    async fn the_clear_drops_out_of_the_prompt_once_the_history_is_full() {
        let brain = Scripted::new(&["[happy] Sure."]);
        let memory = Memory::in_memory().unwrap();
        let mut config = Config::default();
        config.memory.history_turns = 1;
        take_turn(&brain, &memory, &config, "s1", "/clear", |_| {})
            .await
            .unwrap();
        for text in ["one", "two"] {
            take_turn(&brain, &memory, &config, "s1", text, |_| {})
                .await
                .unwrap();
        }
        let requests = brain.seen.lock().unwrap();
        assert!(requests[0].full().contains("cleared your conversation"));
        assert!(!requests[1].full().contains("cleared your conversation"));
    }

    #[tokio::test]
    async fn help_and_unknown_commands_are_answered_locally() {
        let brain = Scripted::new(&[]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        let help = take_turn(&brain, &memory, &config, "s1", "/help", |_| {})
            .await
            .unwrap()
            .events;
        assert!(spoken_text(&help).contains("/clear"));
        let unknown = take_turn(&brain, &memory, &config, "s1", "/compact", |_| {})
            .await
            .unwrap()
            .events;
        assert_eq!(unknown[0], ReplyEvent::Mood(Mood::Confused));
        assert!(spoken_text(&unknown).contains("/help"));
        assert!(brain.seen.lock().unwrap().is_empty());
        // Commands are not part of the conversation.
        assert!(memory.recent_turns(5).unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_session_cleared_near_its_end_is_not_summarised() {
        let brain = Scripted::new(&["[neutral] We talked."]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        memory.add_turn("s1", Role::User, "hi").unwrap();
        memory.add_turn("s1", Role::Bot, "hello").unwrap();
        assert!(!summarise_session(&brain, &memory, &config, "s1", 3)
            .await
            .unwrap());
        assert!(brain.seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_first_conversation_is_introduced() {
        let brain = Scripted::new(&["[happy] Hi!"]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        take_turn(&brain, &memory, &config, "s1", "hello", |_| {})
            .await
            .unwrap();
        take_turn(&brain, &memory, &config, "s1", "hello again", |_| {})
            .await
            .unwrap();
        let requests = brain.seen.lock().unwrap();
        assert!(requests[0].full().contains("very first conversation"));
        // Every request carries the clock, so no brain has to guess the time.
        assert!(requests[0].full().contains("Right now:\n- It is "));
        assert!(requests[1].full().contains("(UTC"));
        assert!(!requests[1].full().contains("very first conversation"));
    }

    #[tokio::test]
    async fn a_cleared_conversation_is_not_the_first() {
        let brain = Scripted::new(&["[happy] Hi!"]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        take_turn(&brain, &memory, &config, "s1", "hello", |_| {})
            .await
            .unwrap();
        take_turn(&brain, &memory, &config, "s1", "/clear", |_| {})
            .await
            .unwrap();
        take_turn(&brain, &memory, &config, "s2", "hello", |_| {})
            .await
            .unwrap();
        let requests = brain.seen.lock().unwrap();
        let after = requests.last().unwrap().full();
        assert!(after.contains("cleared your conversation"));
        assert!(!after.contains("very first conversation"));
    }

    #[tokio::test]
    async fn remembered_facts_mean_it_is_not_the_first_conversation() {
        let brain = Scripted::new(&["[happy] Hi!"]);
        let memory = Memory::in_memory().unwrap();
        memory.remember("name is Sam").unwrap();
        let config = Config::default();
        take_turn(&brain, &memory, &config, "s1", "hello", |_| {})
            .await
            .unwrap();
        let requests = brain.seen.lock().unwrap();
        assert!(!requests[0].full().contains("very first conversation"));
    }

    #[tokio::test]
    async fn a_private_conversation_is_never_introduced_as_the_first() {
        let brain = Scripted::new(&["[happy] Hi!"]);
        let memory = Memory::in_memory().unwrap();
        memory.set_private(true).unwrap();
        let config = Config::default();
        take_turn(&brain, &memory, &config, "s1", "hello", |_| {})
            .await
            .unwrap();
        let requests = brain.seen.lock().unwrap();
        assert!(!requests[0].full().contains("very first conversation"));
    }

    #[tokio::test]
    async fn cited_notes_are_shown_as_links_and_never_said() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Sourdough.md"),
            "# Bread\n\n## Feeding\n\nFeed the starter every 12 hours.",
        )
        .unwrap();
        let mut config = Config::default();
        config.memory.vaults.push(notes::Vault {
            path: dir.path().to_path_buf(),
            write: false,
        });
        let memory = Memory::in_memory().unwrap();
        let ask = "how do I feed my sourdough starter?";

        let brain = Scripted::new(&["[happy] Every 12 hours. [cite: N1] [cite: N7]"]);
        let outcome = take_turn(&brain, &memory, &config, "s1", ask, |_| {})
            .await
            .unwrap();
        let shown: Vec<&String> = outcome
            .events
            .iter()
            .filter_map(|event| match event {
                ReplyEvent::Shown(line) => Some(line),
                _ => None,
            })
            .collect();
        assert_eq!(shown.len(), 1);
        assert!(shown[0].starts_with("Note: [Sourdough › Feeding](file:///"));
        assert!(shown[0].ends_with("/Sourdough.md)"));
        assert_eq!(spoken_text(&outcome.events), "Every 12 hours.");

        // Nothing cited and no note named: no source line, no error.
        let brain = Scripted::new(&["[happy] Every 12 hours."]);
        let outcome = take_turn(&brain, &memory, &config, "s1", ask, |_| {})
            .await
            .unwrap();
        assert!(!outcome
            .events
            .iter()
            .any(|event| matches!(event, ReplyEvent::Shown(_))));
    }

    #[tokio::test]
    async fn vault_notes_reach_the_brain_and_facts_are_mirrored() {
        let dir = std::env::temp_dir().join(format!("alwaysbot-vault-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Sourdough.md"), "Feed the starter every 12 hours.").unwrap();
        let mut config = Config::default();
        config.memory.vaults.push(notes::Vault {
            path: dir.clone(),
            write: true,
        });
        let memory = Memory::in_memory().unwrap();

        let brain = Scripted::new(&["[happy] Every 12 hours. [remember: bakes sourdough]"]);
        take_turn(
            &brain,
            &memory,
            &config,
            "s1",
            "how do I feed my sourdough starter?",
            |_| {},
        )
        .await
        .unwrap();
        let system = brain.seen.lock().unwrap()[0].full();
        assert!(system.contains("[N1] Note \"Sourdough\": Feed the starter every 12 hours."));
        assert!(system.contains("you have read access to one folder of the user's notes"));
        let mirror = dir.join("AlwaysBot").join("Memory.md");
        assert!(std::fs::read_to_string(&mirror)
            .unwrap()
            .contains("- bakes sourdough ("));

        // Forgetting removes the fact from memory and from the vault.
        let brain = Scripted::new(&["[neutral] Forgotten. [forget: sourdough]"]);
        take_turn(&brain, &memory, &config, "s1", "forget that I bake", |_| {})
            .await
            .unwrap();
        assert!(memory.facts(5).unwrap().is_empty());
        assert!(!std::fs::read_to_string(&mirror)
            .unwrap()
            .contains("sourdough"));

        let brain = Scripted::new(&["Topic: The user is learning to bake bread."]);
        assert!(summarise_session(&brain, &memory, &config, "s1", 2)
            .await
            .unwrap());
        assert!(
            dir.join("AlwaysBot")
                .join("Journal")
                .read_dir()
                .unwrap()
                .count()
                == 1
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn slash_forget_forgets_without_asking_the_brain() {
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        let brain = Scripted::new(&["[happy] Black it is. [remember: takes coffee black]"]);
        take_turn(
            &brain,
            &memory,
            &config,
            "s1",
            "I take my coffee black",
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(memory.facts(5).unwrap().len(), 1);

        // A brain that would fail if it were asked.
        let brain = Scripted::new(&[]);
        let events = take_turn(
            &brain,
            &memory,
            &config,
            "s1",
            "/forget coffee black",
            |_| {},
        )
        .await
        .unwrap()
        .events;
        assert!(memory.facts(5).unwrap().is_empty());
        assert!(events.contains(&ReplyEvent::Sentence("Done, it's forgotten.".to_string())));
        assert!(matches!(events.last(), Some(ReplyEvent::Note(note)) if note.contains("forgot")));
        for turn in memory.recent_turns(10).unwrap() {
            assert!(!turn.text.contains("coffee"), "{}", turn.text);
        }

        let events = take_turn(&brain, &memory, &config, "s1", "/forget", |_| {})
            .await
            .unwrap()
            .events;
        assert!(events
            .iter()
            .any(|e| matches!(e, ReplyEvent::Sentence(s) if s.contains("/forget my address"))));
    }

    #[tokio::test]
    async fn forgetting_takes_out_the_conversation_and_says_what_went() {
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        let brain = Scripted::new(&["[happy] Black it is. [remember: takes coffee black]"]);
        take_turn(
            &brain,
            &memory,
            &config,
            "s1",
            "I take my coffee black",
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(memory.facts(5).unwrap().len(), 1);

        let brain = Scripted::new(&["[neutral] Consider it gone. [forget: coffee black]"]);
        let mut shown = Vec::new();
        let events = take_turn(
            &brain,
            &memory,
            &config,
            "s1",
            "forget how I take my coffee black",
            |event| shown.push(event.clone()),
        )
        .await
        .unwrap()
        .events;
        assert!(memory.facts(5).unwrap().is_empty());
        let note = ReplyEvent::Note(
            "forgot “takes coffee black”; also removed it from 3 saved messages".to_string(),
        );
        assert_eq!(events.last(), Some(&note));
        assert_eq!(shown.last(), Some(&note));
        // Nothing of it reaches the brain again.
        for turn in memory.recent_turns(10).unwrap() {
            assert!(!turn.text.contains("coffee"), "{}", turn.text);
        }

        // Asking for something that was never saved gets a true answer.
        let brain = Scripted::new(&["[neutral] Done. [forget: sourdough]"]);
        let events = take_turn(&brain, &memory, &config, "s1", "forget my bread", |_| {})
            .await
            .unwrap()
            .events;
        assert_eq!(
            events.last(),
            Some(&ReplyEvent::Note(
                "nothing saved matched “sourdough”, so there was nothing to forget".to_string()
            ))
        );
    }

    #[tokio::test]
    async fn a_private_conversation_saves_nothing() {
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        let brain = Scripted::new(&["[happy] Hi Sam. [remember: name is Sam]"]);
        take_turn(&brain, &memory, &config, "s1", "hello", |_| {})
            .await
            .unwrap();
        let events = take_turn(&brain, &memory, &config, "s1", "/private", |_| {})
            .await
            .unwrap()
            .events;
        assert!(spoken_text(&events).contains("won't save anything"));
        assert!(memory.private().unwrap());

        let mut shown = Vec::new();
        let brain = Scripted::new(&["[happy] Noted. [remember: likes jazz]"]);
        let events = take_turn(&brain, &memory, &config, "s1", "I like jazz", |event| {
            shown.push(event.clone())
        })
        .await
        .unwrap()
        .events;
        assert!(!shown.iter().any(|e| matches!(e, ReplyEvent::Remember(_))));
        assert!(
            !events.iter().any(|e| matches!(e, ReplyEvent::Remember(_))),
            "a private reply hands back nothing as remembered"
        );
        assert_eq!(
            events.last(),
            Some(&ReplyEvent::Note(
                "not saved: this conversation is private".to_string()
            ))
        );
        let system = brain.seen.lock().unwrap()[0].full();
        assert!(system.contains("This conversation is private"));
        // The bot still follows the private conversation while it lasts...
        assert_eq!(memory.recent_turns(10).unwrap().len(), 4);
        assert_eq!(memory.turn_count().unwrap(), 2);
        assert_eq!(memory.facts(5).unwrap().len(), 1);
        assert!(!summarise_session(&brain, &memory, &config, "s1", 3)
            .await
            .unwrap());

        // ...and ending it drops what was said.
        take_turn(&brain, &memory, &config, "s1", "/private", |_| {})
            .await
            .unwrap();
        assert!(!memory.private().unwrap());
        assert_eq!(memory.recent_turns(10).unwrap().len(), 2);
    }

    #[tokio::test]
    async fn the_time_is_answered_from_the_clock_whatever_the_brain() {
        // No scripted reply: asking the brain would fail.
        let brain = Scripted::new(&[]);
        let memory = Memory::in_memory().unwrap();
        // Earlier refusals and a lesson must not matter.
        memory
            .add_turn("s1", Role::User, "what time is it?")
            .unwrap();
        memory
            .add_turn("s1", Role::Bot, "I cannot see the live clock right now.")
            .unwrap();
        let mut config = Config::default();
        config.bot.easter_eggs = false;
        let turn = take_turn(&brain, &memory, &config, "s1", "what time is it?", |_| {})
            .await
            .unwrap();
        assert!(brain.seen.lock().unwrap().is_empty());
        assert!(turn.origin.is_none());
        assert!(turn
            .events
            .iter()
            .any(|e| matches!(e, ReplyEvent::Sentence(s) if s.starts_with("It's "))));
        assert!(turn.events.iter().any(|e| matches!(e, ReplyEvent::Card(_))));
        let kept = memory.recent_turns(5).unwrap();
        assert!(kept.last().unwrap().text.contains("It's "));
    }

    #[tokio::test]
    async fn every_turn_carries_the_current_time_next_to_the_message() {
        let brain = Scripted::new(&["[happy] It is 20:05."]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        take_turn(
            &brain,
            &memory,
            &config,
            "s1",
            "how late is it getting?",
            |_| {},
        )
        .await
        .unwrap();
        take_turn(&brain, &memory, &config, "s1", "and now?", |_| {})
            .await
            .unwrap();

        let requests = brain.seen.lock().unwrap();
        let second = &requests[1];
        // The new message is marked with the time it was sent ...
        let said = second.user.rsplit(MESSAGE_HEAD).next().unwrap().trim();
        assert!(said.starts_with("(sent "), "{}", second.user);
        assert!(second.user.starts_with(CONTEXT_HEAD), "{}", second.user);
        assert!(second.user.ends_with(") and now?"), "{}", second.user);
        // ... and so is the earlier question, while the bot's old answer is
        // left as it was, so the brain can tell that it is stale.
        assert!(second.history[0].text.starts_with("(sent "));
        assert!(second.history[0]
            .text
            .ends_with(") how late is it getting?"));
        assert_eq!(second.history[1].text, "It is 20:05.");
        assert!(second.full().contains("out of date now"));
        // Memory keeps the words as they were said.
        assert_eq!(memory.recent_turns(5).unwrap()[2].text, "and now?");
    }

    #[test]
    fn earlier_messages_show_when_they_were_sent() {
        let now = Local::now();
        let three_minutes_ago = now - chrono::Duration::minutes(3);
        let turn = |role, text: &str, at: DateTime<Local>| Turn {
            role,
            text: text.to_string(),
            at: at.with_timezone(&chrono::Utc),
        };
        let history = stamped(
            vec![
                turn(Role::User, "what time is it?", three_minutes_ago),
                turn(Role::Bot, "It is noon.", three_minutes_ago),
                Turn {
                    role: Role::User,
                    text: "no time known".to_string(),
                    at: Default::default(),
                },
            ],
            &now,
            Hours::Twelve,
        );
        let expected = format!(
            "{} what time is it?",
            clock::sent_mark(&three_minutes_ago, &now, Hours::Twelve)
        );
        assert_eq!(history[0].text, expected);
        assert_eq!(history[1].text, "It is noon.");
        assert_eq!(history[2].text, "no time known");
    }

    #[tokio::test]
    async fn a_failed_reply_stores_nothing() {
        let brain = Scripted::new(&[]);
        let memory = Memory::in_memory().unwrap();
        let result = take_turn(&brain, &memory, &Config::default(), "s1", "hi", |_| {}).await;
        assert!(matches!(result, Err(TurnError::Brain(_))));
        assert!(memory.recent_turns(5).unwrap().is_empty());
    }

    #[tokio::test]
    async fn summarises_only_longer_sessions() {
        let brain = Scripted::new(&["[neutral] Topic: Tea blends for the winter."]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        for i in 0..3 {
            memory.add_turn("s1", Role::User, &format!("q{i}")).unwrap();
            memory.add_turn("s1", Role::Bot, &format!("a{i}")).unwrap();
        }
        assert!(!summarise_session(&brain, &memory, &config, "s1", 1)
            .await
            .unwrap());
        assert!(summarise_session(&brain, &memory, &config, "s1", 3)
            .await
            .unwrap());
        assert_eq!(
            memory.summaries(5).unwrap(),
            ["Topic: Tea blends for the winter."]
        );
    }

    #[tokio::test]
    async fn a_session_with_nothing_worth_keeping_leaves_no_entry() {
        let brain = Scripted::new(&["The user asked the time and I told them.\nNothing"]);
        let memory = Memory::in_memory().unwrap();
        for i in 0..3 {
            memory.add_turn("s1", Role::User, &format!("q{i}")).unwrap();
            memory.add_turn("s1", Role::Bot, &format!("a{i}")).unwrap();
        }
        assert!(
            !summarise_session(&brain, &memory, &Config::default(), "s1", 3)
                .await
                .unwrap()
        );
        assert!(memory.summaries(5).unwrap().is_empty());
    }

    #[tokio::test]
    async fn journal_lessons_and_open_items_reach_later_requests() {
        let memory = Memory::in_memory().unwrap();
        let mut config = Config::default();
        config.bot.name = "Pixel".to_string();
        for (user, bot) in [
            ("can you send me the packing list later?", "Sure, I will."),
            ("what's the moon like tonight?", "It is full and bright."),
            ("you can't see the sky, can you?", "No, I guessed. Sorry."),
        ] {
            memory.add_turn("s1", Role::User, user).unwrap();
            memory.add_turn("s1", Role::Bot, bot).unwrap();
        }
        let writer = Scripted::new(&["Open: Send the user the packing list.\n\
             Lesson: When I cannot see something live, say so instead of guessing.\n\
             Learned: The user is going on a trip."]);
        assert!(summarise_session(&writer, &memory, &config, "s1", 3)
            .await
            .unwrap());
        {
            // The writer reads the conversation as a text with both sides
            // named, not as a chat to carry on.
            let seen = writer.seen.lock().unwrap();
            assert!(seen[0].history.is_empty());
            assert!(seen[0]
                .user
                .contains("User: can you send me the packing list later?"));
            assert!(seen[0].user.contains("Pixel: No, I guessed. Sorry."));
            assert!(seen[0].system.contains("journal of Pixel"));
            assert!(seen[0].question_only.is_none());
        }
        assert_eq!(
            memory.facts(5).unwrap()[0].text,
            "The user is going on a trip."
        );

        let brain = Scripted::new(&["[happy] Hi!"]);
        take_turn(&brain, &memory, &config, "s2", "hello", |_| {})
            .await
            .unwrap();
        let system = brain.seen.lock().unwrap()[0].full();
        assert!(system.contains("- When I cannot see something live, say so instead of guessing."));
        assert!(system.contains(") Send the user the packing list."));
        assert!(system.contains("- The user is going on a trip."));

        // The next session closes the open item by its number.
        let writer = Scripted::new(&["Done: 1"]);
        assert!(summarise_session(&writer, &memory, &config, "s2", 3)
            .await
            .unwrap());
        assert!(writer.seen.lock().unwrap()[0]
            .system
            .contains("Open list:\n1. ("));
        let brain = Scripted::new(&["[happy] Hi!"]);
        take_turn(&brain, &memory, &config, "s3", "hello", |_| {})
            .await
            .unwrap();
        let system = brain.seen.lock().unwrap()[0].full();
        assert!(!system.contains("packing list"), "{system}");
        assert!(system.contains("say so instead of guessing"));
    }

    #[tokio::test]
    async fn a_general_question_about_notes_still_tells_the_brain_it_can_see_them() {
        let dir = tempfile_dir("general");
        std::fs::write(dir.join("Garden.md"), "Plant tomatoes in May.").unwrap();
        let mut config = Config::default();
        config.memory.vaults.push(notes::Vault {
            path: dir.clone(),
            write: false,
        });
        let memory = Memory::in_memory().unwrap();
        let brain = Scripted::new(&["[happy] Yes."]);
        take_turn(
            &brain,
            &memory,
            &config,
            "s1",
            "can you access my data?",
            |_| {},
        )
        .await
        .unwrap();
        let system = brain.seen.lock().unwrap()[0].full();
        assert!(system.contains("you have read access to one folder of the user's notes"));
        assert!(system.contains("holding 1 note."));
        assert!(system.contains("Recently changed notes: \"Garden\"."));
        assert!(system.contains("never say you have no access"));
        std::fs::remove_dir_all(&dir).unwrap();

        // Without vaults nothing about notes is said.
        let brain = Scripted::new(&["[happy] Hi."]);
        take_turn(&brain, &memory, &Config::default(), "s1", "hi", |_| {})
            .await
            .unwrap();
        assert!(!brain.seen.lock().unwrap()[0]
            .full()
            .contains("user's notes"));
    }

    /// A brain that cannot be reached, standing in for a stopped Ollama.
    struct Down;

    #[async_trait]
    impl Brain for Down {
        fn name(&self) -> &str {
            "direct"
        }
        fn reach(&self) -> alwaysbot_core::reach::Reach {
            alwaysbot_core::reach::Reach::ThisComputer
        }
        async fn reply(
            &self,
            _request: &BrainRequest,
            _sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            Err(BrainError::unavailable("direct", "connection refused"))
        }
    }

    /// Hands every request on to a shared [`Scripted`], as a cloud brain.
    struct Cloud(std::sync::Arc<Scripted>);

    #[async_trait]
    impl Brain for Cloud {
        fn name(&self) -> &str {
            "claude-code"
        }
        fn reach(&self) -> alwaysbot_core::reach::Reach {
            alwaysbot_core::reach::Reach::Cloud
        }
        async fn reply(
            &self,
            request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            self.0.reply(request, sink).await
        }
    }

    /// Everything private a request can carry: a fact, a summary, earlier
    /// turns, a location and a matching note.
    fn private_setup(name: &str) -> (Memory, Config, std::path::PathBuf) {
        let dir = tempfile_dir(name);
        std::fs::write(
            dir.join("Backup plan.md"),
            "The spare key is under the blue pot.",
        )
        .unwrap();
        let mut config = Config::default();
        config.bot.name = "Pixel".to_string();
        config.bot.location = "Lisbon, Portugal".to_string();
        config.memory.vaults.push(notes::Vault {
            path: dir.clone(),
            write: false,
        });
        let memory = Memory::in_memory().unwrap();
        memory.remember("the user's name is Quillon").unwrap();
        memory
            .add_summary("s0", "Quillon talked about the alarm code.")
            .unwrap();
        memory
            .add_turn("s0", Role::User, "my bank is Fictive Bank")
            .unwrap();
        memory.add_turn("s0", Role::Bot, "Noted.").unwrap();
        (memory, config, dir)
    }

    fn assert_nothing_private(request: &BrainRequest) {
        let everything = format!("{}\n{}", request.system, request.user);
        for secret in [
            "Quillon",
            "alarm code",
            "Lisbon",
            "Backup plan",
            "blue pot",
            "Fictive Bank",
            "user's notes",
        ] {
            assert!(
                !everything.contains(secret),
                "{secret} leaked:\n{everything}"
            );
        }
        assert!(request.history.is_empty());
        assert!(request.question_only.is_none());
    }

    #[tokio::test]
    async fn a_cloud_fallback_gets_only_the_question() {
        let (memory, config, dir) = private_setup("handoff");
        let cloud = std::sync::Arc::new(Scripted::new(&["[happy] I can't see your notes now."]));
        let brain = crate::FallbackBrain::new(Box::new(Down), Box::new(Cloud(cloud.clone())))
            .with_handoff(alwaysbot_core::config::CloudFallback::JustTheQuestion);

        let outcome = take_turn(
            &brain,
            &memory,
            &config,
            "s1",
            "what did I write about the backup plan?",
            |_| {},
        )
        .await
        .unwrap();

        let origin = outcome.origin.unwrap();
        assert_eq!(origin.brain, "claude-code");
        assert_eq!(origin.reach, alwaysbot_core::reach::Reach::Cloud);
        assert!(origin.question_only);
        assert_eq!(origin.label(), "cloud · claude-code · just the question");

        let seen = cloud.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        let sent = &seen[0];
        assert_nothing_private(sent);
        // What is sent: the question, who the bot is, the time, and why
        // the rest is missing.
        assert!(sent
            .user
            .ends_with("what did I write about the backup plan?"));
        assert!(sent.system.contains("You are Pixel"));
        assert!(sent.system.contains("Right now:\n- It is "));
        assert!(sent.system.contains("given only the question"));
        // The units Lisbon uses, without the place itself.
        assert!(sent.system.contains("Give measurements in metric units"));
        drop(seen);

        // The exchange is still kept on this computer.
        assert_eq!(memory.recent_turns(5).unwrap().len(), 4);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn the_main_brain_still_gets_everything() {
        let (memory, config, dir) = private_setup("main");
        let brain = Scripted::new(&["[happy] Under the blue pot."]);
        let outcome = take_turn(
            &brain,
            &memory,
            &config,
            "s1",
            "what did I write about the backup plan?",
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(outcome.origin.unwrap().brain, "scripted");
        let seen = brain.seen.lock().unwrap();
        let sent = &seen[0];
        for private in ["Quillon", "alarm code", "Lisbon", "blue pot"] {
            assert!(sent.full().contains(private), "{private}");
        }
        assert_eq!(sent.history.len(), 2);
        // The plain version rides along for a fallback, and holds nothing.
        assert_nothing_private(sent.question_only.as_deref().unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn shown_material_never_goes_to_a_cloud_fallback() {
        let (memory, config, dir) = private_setup("shown");
        let cloud = std::sync::Arc::new(Scripted::new(&["[neutral] Hm."]));
        let brain = crate::FallbackBrain::new(Box::new(Down), Box::new(Cloud(cloud.clone())))
            .with_handoff(alwaysbot_core::config::CloudFallback::JustTheQuestion);
        let extras = Extras {
            images: vec![crate::Image {
                mime: "image/png".to_string(),
                base64: "AAAA".to_string(),
            }],
            only_this_brain: true,
            ..Default::default()
        };
        let result = take_turn_full(
            &brain,
            &memory,
            &config,
            "s1",
            "my clipboard: the alarm code",
            "Explain what I copied",
            None,
            extras,
            |_| {},
        )
        .await;
        assert!(result.is_err());
        // Neither the words nor the picture reached the cloud.
        assert!(cloud.seen.lock().unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn pictures_reach_the_main_brain() {
        let (memory, config, dir) = private_setup("pictures");
        let brain = Scripted::new(&["[neutral] A cat."]);
        let extras = Extras {
            images: vec![crate::Image {
                mime: "image/png".to_string(),
                base64: "AAAA".to_string(),
            }],
            vision_model: Some("llava".to_string()),
            only_this_brain: true,
            canvas: true,
        };
        take_turn_full(
            &brain,
            &memory,
            &config,
            "s1",
            "what is this?",
            "what is this?",
            None,
            extras,
            |_| {},
        )
        .await
        .unwrap();
        let seen = brain.seen.lock().unwrap();
        assert_eq!(seen[0].images.len(), 1);
        assert_eq!(seen[0].vision_model.as_deref(), Some("llava"));
        // An open canvas is mentioned, so the answer can use its parts.
        let note = alwaysbot_core::canvas::compose::PROMPT_NOTE;
        assert!(seen[0].full().contains(note));
        assert!(seen[0].question_only.is_none());
        drop(seen);
        // Only the words are kept.
        let kept = memory.recent_turns(5).unwrap();
        assert!(kept.iter().any(|turn| turn.text == "what is this?"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn summaries_never_go_to_a_cloud_fallback() {
        let (memory, config, dir) = private_setup("summary");
        for i in 0..3 {
            memory.add_turn("s1", Role::User, &format!("q{i}")).unwrap();
            memory.add_turn("s1", Role::Bot, &format!("a{i}")).unwrap();
        }
        let cloud = std::sync::Arc::new(Scripted::new(&["[neutral] We talked."]));
        let brain = crate::FallbackBrain::new(Box::new(Down), Box::new(Cloud(cloud.clone())))
            .with_handoff(alwaysbot_core::config::CloudFallback::JustTheQuestion);
        let result = summarise_session(&brain, &memory, &config, "s1", 3).await;
        assert!(matches!(
            result,
            Err(TurnError::Brain(BrainError::Unavailable { .. }))
        ));
        assert!(cloud.seen.lock().unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn answers_the_bot_gives_itself_name_no_brain() {
        let brain = Scripted::new(&[]);
        let memory = Memory::in_memory().unwrap();
        let outcome = take_turn(&brain, &memory, &Config::default(), "s1", "/help", |_| {})
            .await
            .unwrap();
        assert!(outcome.origin.is_none());
    }

    fn tempfile_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("alwaysbot-vault-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
