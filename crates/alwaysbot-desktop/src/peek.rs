//! The engine's side of clipboard help, screenshot questions and
//! notification awareness: noticing a message asks for one of them, the
//! ask-first card, the answer, and what the brain is sent once the user
//! said yes. The words and rules live in `alwaysbot_core::clipboard`,
//! `screenshot` and `notices`; the reading in `clipboard.rs`, `screen.rs`
//! and `notices.rs` here.
//!
//! What is read goes only to the brain the card named. The message has no
//! question-only version (`Extras::only_this_brain`), so a fallback in the
//! cloud never gets it.
//!
//! Each read, and each time what was read goes to the brain, is noted in
//! the activity log ([`logged`]) with the permission that allowed it: how
//! much and from which app, never the text, the picture or a
//! notification's words.

use std::time::Instant;

use alwaysbot_brain::converse::Extras;
use alwaysbot_brain::press;
use alwaysbot_core::activity::{self, AllowedBy};
use alwaysbot_core::approval::{Said, Standing};
use alwaysbot_core::canvas::item::Action;
use alwaysbot_core::card::{Card, CardIcon};
use alwaysbot_core::clipboard::{self, Task};
use alwaysbot_core::notices::{self, Asked, Board, Notice};
use alwaysbot_core::paths::Paths;
use alwaysbot_core::reach::Reach;
use alwaysbot_core::reply::ReplyEvent;
use alwaysbot_core::screenshot::{self, Route};
use alwaysbot_core::Config;

use alwaysbot_audio::VoiceLink;
use alwaysbot_core::presence::Presence;

use crate::engine::{card_reply, local_reply, ChatEvent, Update};

/// What the user asked for that needs something read first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    Clipboard(Task),
    /// A question about a part of the screen.
    Screen(String),
    /// A question about the kept notifications.
    Notices(String),
    /// What a button on the canvas does.
    Press(Action),
}

/// What a message turned out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Understood {
    /// Read the latest notifications out, without a brain.
    ReadNotices,
    Wanted(Wanted),
    /// It asks for something that is turned off: say this.
    Off(String),
}

/// Reads a typed or spoken message. `None` for an ordinary message.
pub fn understand(text: &str, config: &Config, board: &Board, now: Instant) -> Option<Understood> {
    match notices::intent(text, config.notifications.enabled && board.just_now(now)) {
        Some(Asked::Read) if config.notifications.enabled => return Some(Understood::ReadNotices),
        Some(Asked::Read) => {
            return Some(Understood::Off(
                "I'm not watching notifications. Turn that on under Privacy in the settings."
                    .to_string(),
            ))
        }
        Some(Asked::Question(question)) if config.notifications.enabled && !board.is_empty() => {
            return Some(Understood::Wanted(Wanted::Notices(question)))
        }
        _ => {}
    }
    if let Some(question) = screenshot::intent(text) {
        return Some(if config.screenshot.enabled {
            Understood::Wanted(Wanted::Screen(question))
        } else {
            Understood::Off(
                "Screenshot questions are off. Turn them on under Privacy in the settings."
                    .to_string(),
            )
        });
    }
    if let Some(task) = clipboard::intent(text) {
        if config.clipboard.enabled {
            return Some(Understood::Wanted(Wanted::Clipboard(task)));
        }
        // "What does this mean?" may be about something else; only a
        // message that names the clipboard hears that it is off.
        if text.to_lowercase().contains("clipboard") || text.to_lowercase().contains("copied") {
            return Some(Understood::Off(
                "Clipboard help is off. Turn it on under Privacy in the settings.".to_string(),
            ));
        }
    }
    None
}

/// A question on the ask-first card that waits for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub id: String,
    pub wanted: Wanted,
    /// The tick after which no answer counts as no.
    pub until: u64,
}

/// What to do next.
pub enum Begin {
    /// Put the question on the card (and say `spoken` with a voice).
    Ask { event: ChatEvent, spoken: String },
    /// Go ahead; `note` says why without asking.
    Go(Job, Option<String>),
    /// Say this and do nothing.
    Say(String),
}

/// The brain that answers and where it runs, as the card names them.
fn answering(config: &Config) -> (String, Reach) {
    let kind = config.brain.kind;
    (kind.as_str().to_string(), config.brain.reach(kind))
}

/// Where a screenshot goes: with the plain model, a picture may be for
/// `screenshot.vision_model`, which its server can pass on to the cloud.
fn picture_reach(config: &Config) -> Reach {
    let (_, reach) = answering(config);
    let plain = config.brain.kind == alwaysbot_core::config::BrainKind::Direct
        && config.brain.direct_target() == alwaysbot_core::endpoints::DirectTarget::Model;
    if plain && alwaysbot_core::reach::is_passed_on(&config.screenshot.vision_model) {
        Reach::Cloud
    } else {
        reach
    }
}

fn ask_event(
    id: &str,
    text: String,
    tool: &str,
    reach: Reach,
    title: String,
    line: String,
    offer: &[&'static str],
) -> ChatEvent {
    ChatEvent::Ask {
        id: id.to_string(),
        text,
        tool: tool.to_string(),
        to: reach.label().to_string(),
        title: Some(title),
        line: Some(line),
        offer: Some(offer.to_vec()),
        details: Vec::new(),
    }
}

/// Starts on what was wanted: asks first, or goes ahead where the user
/// said "always" (the clipboard only) or where nothing leaves the user's
/// own machines (a question about notifications).
pub fn begin(
    wanted: Wanted,
    id: &str,
    bot: &str,
    paths: &Paths,
    config: &Config,
    board: &Board,
) -> Begin {
    let (brain, reach) = answering(config);
    let cloud = if reach == Reach::Cloud {
        " It goes to the cloud."
    } else {
        ""
    };
    match wanted {
        Wanted::Clipboard(task) => {
            let standing =
                Standing::load(&paths.standing_answers()).get(&clipboard::standing_key(reach));
            match standing {
                Some(true) => Begin::Go(
                    job(Wanted::Clipboard(task), board, AllowedBy::StandingAlways),
                    Some(format!(
                        "reading your clipboard for {brain} ({}); you said always",
                        reach.label()
                    )),
                ),
                Some(false) => Begin::Say(
                    "You told me never to read your clipboard for this brain. The settings \
                     can change that, under Privacy."
                        .to_string(),
                ),
                None => Begin::Ask {
                    event: ask_event(
                        id,
                        format!(
                            "{bot} wants to read your clipboard and show the text to {brain} \
                             ({}). Allow it?",
                            reach.label()
                        ),
                        "your clipboard",
                        reach,
                        "May I read your clipboard?".to_string(),
                        format!("Just the text, for {brain} ({})", reach.label()),
                        &["once", "always", "no"],
                    ),
                    spoken: format!("May I read your clipboard?{cloud} Say yes or no."),
                },
            }
        }
        Wanted::Screen(_) => {
            let reach = picture_reach(config);
            let (title, line, spoken) = screenshot::asking(&brain, reach);
            Begin::Ask {
                event: ask_event(
                    id,
                    format!(
                        "{bot} wants a screenshot of a part of the screen you pick, for {brain} \
                         ({}) to see. Allow it?",
                        reach.label()
                    ),
                    "a screenshot",
                    reach,
                    title,
                    line,
                    &["once", "no"],
                ),
                spoken,
            }
        }
        Wanted::Press(action) => match press::question(paths, &action) {
            Err(why) => Begin::Say(why),
            Ok(asked) if asked.agreed => Begin::Go(
                job(Wanted::Press(action), board, AllowedBy::StandingAlways),
                None,
            ),
            Ok(asked) => {
                let offer: &[&'static str] = match asked.standing {
                    Some(_) => &["once", "always", "no"],
                    None => &["once", "no"],
                };
                let text = format!("A button on the canvas: {}", asked.title);
                let mut event = ask_event(
                    id,
                    text,
                    "a button",
                    Reach::ThisComputer,
                    asked.title.clone(),
                    asked.line,
                    offer,
                );
                if let ChatEvent::Ask { details, .. } = &mut event {
                    *details = asked.details;
                }
                Begin::Ask {
                    event,
                    spoken: format!("{} Say yes or no.", asked.title),
                }
            }
        },
        // Asking about them is the user's own request; nothing goes to the
        // cloud without the card.
        Wanted::Notices(question) if reach != Reach::Cloud => Begin::Go(
            job(Wanted::Notices(question), board, AllowedBy::YouAsked),
            None,
        ),
        Wanted::Notices(_) => Begin::Ask {
            event: ask_event(
                id,
                format!(
                    "{bot} wants to show your latest notifications to {brain} ({}) to answer \
                     that. Allow it?",
                    reach.label()
                ),
                "your notifications",
                reach,
                "May I share your notifications?".to_string(),
                format!("{brain} ({}) sees them", reach.label()),
                &["once", "no"],
            ),
            spoken: "May I share your notifications to answer that? They go to the cloud. Say \
                     yes or no."
                .to_string(),
        },
    }
}

/// The user answered the card. An "always" or "never" for the clipboard
/// is kept for where the brain runs; the screenshot and notifications have
/// no standing answer.
pub fn resolve(
    pending: Pending,
    said: Said,
    paths: &Paths,
    config: &Config,
    board: &Board,
) -> Begin {
    let (_, reach) = answering(config);
    match pending.wanted {
        Wanted::Clipboard(task) => {
            let mut note = None;
            if said.stands() {
                let path = paths.standing_answers();
                let mut standing = Standing::load(&path);
                standing.set(&clipboard::standing_key(reach), said.allows());
                note = Some(match standing.save(&path) {
                    Ok(()) if said.allows() => format!(
                        "I'll read your clipboard without asking when you ask for help with it \
                         ({}); the settings can change that",
                        reach.label()
                    ),
                    Ok(()) => "I won't read your clipboard for this brain; the settings can \
                               change that"
                        .to_string(),
                    Err(e) => format!("could not keep that answer for next time: {e}"),
                });
            }
            if said.allows() {
                // "Always" stands for the clipboard: the log says so.
                let allowed = activity::said_by(said);
                Begin::Go(job(Wanted::Clipboard(task), board, allowed), note)
            } else {
                Begin::Say(match note {
                    Some(note) => format!("Okay, I left your clipboard alone; {note}."),
                    None => "Okay, I left your clipboard alone.".to_string(),
                })
            }
        }
        // The screenshot and notifications have no standing answer, so any
        // yes counts once.
        Wanted::Screen(question) if said.allows() => Begin::Go(
            job(Wanted::Screen(question), board, AllowedBy::YouOnce),
            None,
        ),
        Wanted::Screen(_) => Begin::Say("Okay, no screenshot.".to_string()),
        Wanted::Notices(question) if said.allows() => Begin::Go(
            job(Wanted::Notices(question), board, AllowedBy::YouOnce),
            None,
        ),
        Wanted::Notices(_) => Begin::Say("Okay, I kept them to myself.".to_string()),
        Wanted::Press(_) if !said.allows() => Begin::Say("Okay, I left it.".to_string()),
        Wanted::Press(action) => {
            let standing = press::question(paths, &action)
                .ok()
                .and_then(|q| q.standing);
            let note = standing.filter(|_| said.stands()).map(|key| {
                let path = paths.standing_answers();
                let mut standing = Standing::load(&path);
                standing.set(&key, true);
                match standing.save(&path) {
                    Ok(()) => "I won't ask again before this button does that; the settings can \
                               change it"
                        .to_string(),
                    Err(e) => format!("could not keep that answer for next time: {e}"),
                }
            });
            let allowed = match note {
                Some(_) => activity::said_by(said),
                None => AllowedBy::YouOnce,
            };
            Begin::Go(job(Wanted::Press(action), board, allowed), note)
        }
    }
}

/// What is read once the user said yes, on the turn's own time.
pub struct Job {
    what: Wanted,
    /// For a question about notifications: the ones it is about, taken
    /// when the user said yes.
    notices: Vec<Notice>,
    /// What the chat shows as the user's message, and the history keeps.
    pub shown: String,
    /// The permission that let it go ahead, for the activity log.
    allowed: AllowedBy,
}

fn job(what: Wanted, board: &Board, allowed: AllowedBy) -> Job {
    let shown = match &what {
        Wanted::Clipboard(task) => task.shown(),
        Wanted::Screen(question) => format!("{question} (about my screen)"),
        Wanted::Notices(question) => question.clone(),
        Wanted::Press(action) => action.says(),
    };
    let notices = match &what {
        Wanted::Notices(_) => board.latest(10),
        _ => Vec::new(),
    };
    Job {
        what,
        notices,
        shown,
        allowed,
    }
}

/// What goes to the brain.
pub struct Prepared {
    pub sent: String,
    pub sheet: Option<String>,
    pub extras: Extras,
}

impl Job {
    /// Reads what the user allowed and builds the message. `show` gets the
    /// card the bot holds up for what it read. `Err` is said as it is.
    pub async fn prepare(
        self,
        paths: &Paths,
        config: &Config,
        show: impl Fn(ReplyEvent),
    ) -> Result<Prepared, String> {
        let allowed = self.allowed;
        let (brain, reach) = answering(config);
        match self.what {
            Wanted::Clipboard(task) => {
                let copied = crate::clipboard::read(paths, &allowed).await?;
                show(ReplyEvent::Card(Card {
                    icon: CardIcon::Note,
                    big: "Clipboard".to_string(),
                    small: copied.preview(),
                }));
                let sheet = (config.bot.info_sheet && task.wants_sheet(copied.chars()))
                    .then(|| task.sheet_title());
                activity::record(
                    paths,
                    logged::clipboard_sent(copied.chars(), &allowed, &brain, reach),
                );
                Ok(Prepared {
                    sent: copied.request(&task, sheet.is_some()),
                    sheet,
                    extras: Extras {
                        only_this_brain: true,
                        ..Default::default()
                    },
                })
            }
            Wanted::Screen(question) => {
                let kind = config.brain.kind;
                let vision = config.screenshot.vision_model.trim();
                // Only the plain model on this computer is handed a
                // picture; my server and personal agents get words at most.
                let sees = if kind == alwaysbot_core::config::BrainKind::Direct
                    && config.brain.direct_target()
                        == alwaysbot_core::endpoints::DirectTarget::Model
                {
                    let model = if vision.is_empty() {
                        config.brain.direct.model.as_str()
                    } else {
                        vision
                    };
                    Some(alwaysbot_brain::sees_images(&config.brain.direct, model).await)
                } else {
                    None
                };
                let route = screenshot::route(
                    kind,
                    sees,
                    config.screenshot.ocr,
                    crate::screen::can_read_words(),
                );
                if let Route::Cannot(why) = route {
                    return Err(why);
                }
                let shot = crate::screen::take(paths, &allowed).await?;
                let picture = route == Route::Picture;
                show(ReplyEvent::Card(Card {
                    icon: CardIcon::Info,
                    big: "Screen".to_string(),
                    small: if picture {
                        shot.label()
                    } else {
                        format!("{}, read as words", shot.label())
                    },
                }));
                let mut extras = Extras {
                    only_this_brain: true,
                    ..Default::default()
                };
                let sent = if picture {
                    let bytes = shot.bytes()?;
                    extras.images.push(alwaysbot_brain::Image {
                        mime: "image/png".to_string(),
                        base64: screenshot::base64(&bytes),
                    });
                    extras.vision_model = (!vision.is_empty()).then(|| vision.to_string());
                    screenshot::request(&question, None, config.bot.info_sheet)
                } else {
                    let words = shot.words().await?;
                    screenshot::request(&question, Some(&words), config.bot.info_sheet)
                };
                // The picture's file goes now; only what is sent stays, in
                // memory, for this turn.
                let label = shot.label();
                drop(shot);
                activity::record(
                    paths,
                    logged::screen_sent(
                        &label,
                        picture,
                        &allowed,
                        &brain,
                        if picture {
                            picture_reach(config)
                        } else {
                            reach
                        },
                    ),
                );
                Ok(Prepared {
                    sent,
                    sheet: None,
                    extras,
                })
            }
            Wanted::Press(action) => {
                // No brain has a part in it: what came of it is said as it
                // is.
                let paths = paths.clone();
                let ran = tokio::task::spawn_blocking(move || {
                    let (said, entry) = press::run(&paths, &action, allowed);
                    if let Some(entry) = entry {
                        activity::record(&paths, entry);
                    }
                    said.unwrap_or_else(|why| format!("That didn't work: {why}"))
                });
                Err(ran.await.map_err(|e| e.to_string())?)
            }
            Wanted::Notices(question) => {
                activity::record(
                    paths,
                    logged::notices_shared(&self.notices, &allowed, &brain, reach),
                );
                Ok(Prepared {
                    sent: notices::request(&question, &self.notices),
                    sheet: None,
                    extras: Extras {
                        only_this_brain: true,
                        ..Default::default()
                    },
                })
            }
        }
    }
}

/// The notifications read out: one short spoken sentence, a card with the
/// newest, a line in the chat for each of the others. Every reading out of notifications passes here, and
/// each one is noted in the activity log (how many, from which apps).
pub fn read_out(paths: &Paths, notices: &[Notice]) -> Vec<ReplyEvent> {
    if !notices.is_empty() {
        activity::record(paths, logged::notices_read_out(notices));
    }
    let (sentence, lines, card) = notices::readout(notices);
    let mut events = vec![ReplyEvent::Sentence(sentence)];
    events.extend(lines.into_iter().map(ReplyEvent::Shown));
    events.extend(card.map(ReplyEvent::Card));
    events
}

/// What the activity log keeps of the clipboard, the screen and
/// notifications: what was done, for which brain and by whose leave. It
/// never takes the copied text, the picture, the words read from it or a
/// notification's title or text: only a count, a size or app names.
pub(crate) mod logged {
    use alwaysbot_core::activity::{AllowedBy, Entry, Kind};
    use alwaysbot_core::notices::Notice;
    use alwaysbot_core::reach::Reach;

    fn characters(chars: usize) -> String {
        if chars == 1 {
            "1 character".to_string()
        } else {
            format!("{chars} characters")
        }
    }

    fn notifications(n: usize) -> String {
        if n == 1 {
            "1 notification".to_string()
        } else {
            format!("{n} notifications")
        }
    }

    /// The apps the notifications came from, each once.
    fn apps(notices: &[Notice]) -> String {
        let mut names: Vec<&str> = Vec::new();
        for notice in notices {
            let app = notice.app.trim();
            if !app.is_empty() && !names.contains(&app) {
                names.push(app);
            }
        }
        if names.is_empty() {
            "an app without a name".to_string()
        } else {
            names.join(", ")
        }
    }

    /// The clipboard was read on this computer.
    pub fn clipboard_read(chars: usize, allowed: &AllowedBy) -> Entry {
        Entry::new(Kind::Clipboard, "read the clipboard")
            .target(characters(chars))
            .allowed_by(allowed.clone())
    }

    /// What was read from the clipboard went to `brain`.
    pub fn clipboard_sent(chars: usize, allowed: &AllowedBy, brain: &str, reach: Reach) -> Entry {
        Entry::new(
            Kind::Clipboard,
            format!("showed the copied text to {brain}"),
        )
        .target(characters(chars))
        .allowed_by(allowed.clone())
        .reach(reach)
        .brain(brain)
    }

    /// A screenshot was taken on this computer; `label` is its size or
    /// "a part of your screen".
    pub fn screen_taken(label: &str, allowed: &AllowedBy) -> Entry {
        Entry::new(Kind::Screen, "took a screenshot of a region of the screen")
            .target(label)
            .allowed_by(allowed.clone())
    }

    /// The screenshot, or the words read from it, went to `brain`.
    pub fn screen_sent(
        label: &str,
        picture: bool,
        allowed: &AllowedBy,
        brain: &str,
        reach: Reach,
    ) -> Entry {
        let what = if picture {
            format!("showed a screenshot to {brain}")
        } else {
            format!("sent the words read from a screenshot to {brain}")
        };
        Entry::new(Kind::Screen, what)
            .target(label)
            .allowed_by(allowed.clone())
            .reach(reach)
            .brain(brain)
    }

    /// The kept notifications went to `brain` with a question.
    pub fn notices_shared(
        notices: &[Notice],
        allowed: &AllowedBy,
        brain: &str,
        reach: Reach,
    ) -> Entry {
        Entry::new(
            Kind::Notification,
            format!("shared {} with {brain}", notifications(notices.len())),
        )
        .target(apps(notices))
        .allowed_by(allowed.clone())
        .reach(reach)
        .brain(brain)
    }

    /// The latest notifications were read out, by AlwaysBot itself.
    pub fn notices_read_out(notices: &[Notice]) -> Entry {
        Entry::new(
            Kind::Notification,
            format!("read out {}", notifications(notices.len())),
        )
        .target(apps(notices))
        .allowed_by(AllowedBy::YouAsked)
    }
}

/// Whether notifications are held now: do-not-disturb, a call, or muted.
pub fn busy(dnd: bool, call: bool, muted: bool) -> bool {
    dnd || call || muted
}

/// The clipboard, the screen and notifications (`peek.rs`): what the
/// engine keeps for them.
pub struct Peeks {
    /// The question on the ask-first card.
    pub pending: Option<Pending>,
    /// Notifications kept in memory.
    pub board: Board,
    pub asked: u64,
}

/// Starts on a message about the clipboard, the screen or notifications:
/// reads notifications out, says a feature is off, or asks first. Returns
/// the job to run as the turn when it may go ahead at once.
#[allow(clippy::too_many_arguments)]
pub fn peek_start(
    understood: Understood,
    aloud: bool,
    peeks: &mut Peeks,
    until: u64,
    name: &str,
    paths: &Paths,
    config: &Config,
    presence: &mut Presence,
    voice: &mut Option<VoiceLink>,
    emit: &mut impl FnMut(Update),
) -> Option<Job> {
    let wanted = match understood {
        Understood::ReadNotices => {
            let events = read_out(paths, &peeks.board.latest(5));
            card_reply(name, presence, voice, &events, emit);
            return None;
        }
        Understood::Off(why) => {
            local_reply(name, presence, voice, &[ReplyEvent::Sentence(why)], emit);
            return None;
        }
        Understood::Wanted(wanted) => wanted,
    };
    // No point asking to look when nothing here can take the picture:
    // say what to install first.
    if matches!(wanted, Wanted::Screen(_)) {
        if let Err(why) = crate::screen::ready() {
            local_reply(name, presence, voice, &[ReplyEvent::Sentence(why)], emit);
            return None;
        }
    }
    peeks.asked += 1;
    let id = format!("peek-{}", peeks.asked);
    let begun = begin(wanted.clone(), &id, name, paths, config, &peeks.board);
    peek_go(
        begun,
        Some((id, wanted, until)),
        aloud,
        peeks,
        name,
        presence,
        voice,
        emit,
    )
}

/// Does what `begun` says: puts the card up, goes ahead, or says why not.
#[allow(clippy::too_many_arguments)]
fn peek_go(
    begun: Begin,
    asking: Option<(String, Wanted, u64)>,
    aloud: bool,
    peeks: &mut Peeks,
    name: &str,
    presence: &mut Presence,
    voice: &mut Option<VoiceLink>,
    emit: &mut impl FnMut(Update),
) -> Option<Job> {
    match begun {
        Begin::Ask { event, spoken } => {
            let (id, wanted, until) = asking?;
            emit(Update::Chat(event));
            // Asked out loud, it is asked out loud and listens for the
            // answer; typed, the card is enough.
            if let (Some(link), true) = (voice.as_mut(), aloud) {
                link.ask(&spoken);
            }
            presence.touch();
            // Nothing is on its way until the user answers.
            presence.cancelled();
            peeks.pending = Some(Pending { id, wanted, until });
            None
        }
        Begin::Go(job, note) => {
            if let Some(text) = note {
                emit(Update::Chat(ChatEvent::Note { text }));
            }
            if matches!(job.what, Wanted::Screen(_)) {
                // The picker is up now: the bot shows what to do with it
                // rather than looking busy.
                emit(Update::Chat(ChatEvent::Card(picking_card())));
            }
            Some(job)
        }
        Begin::Say(text) => {
            local_reply(name, presence, voice, &[ReplyEvent::Sentence(text)], emit);
            None
        }
    }
}

/// The card held up while the user picks a part of the screen.
fn picking_card() -> Card {
    Card {
        icon: CardIcon::Info,
        big: "Screen".to_string(),
        small: "Drag a box; Esc cancels".to_string(),
    }
}

/// The user answered the card.
#[allow(clippy::too_many_arguments)]
pub fn peek_answer(
    said: Said,
    peeks: &mut Peeks,
    name: &str,
    paths: &Paths,
    config: &Config,
    presence: &mut Presence,
    voice: &mut Option<VoiceLink>,
    emit: &mut impl FnMut(Update),
) -> Option<Job> {
    let pending = peeks.pending.take()?;
    emit(Update::Chat(ChatEvent::Asked {
        id: pending.id.clone(),
    }));
    if let Some(link) = voice.as_mut() {
        link.stop_asking();
    }
    let begun = resolve(pending, said, paths, config, &peeks.board);
    peek_go(begun, None, false, peeks, name, presence, voice, emit)
}

/// A notification arrived, or the watcher gave up.
pub fn on_notice(
    found: Result<Notice, String>,
    busy: bool,
    peeks: &mut Peeks,
    config: &Config,
    watcher: &mut Option<crate::notices::NoticeWatcher>,
    emit: &mut impl FnMut(Update),
) {
    match found {
        Ok(notice) => {
            let now = std::time::Instant::now();
            let arrival = peeks.board.arrive(now, notice, busy, &config.notifications);
            if arrival == alwaysbot_core::notices::Arrival::Noticed {
                emit(Update::Chat(ChatEvent::Noticed));
            }
        }
        Err(why) => {
            *watcher = None;
            emit(Update::Chat(ChatEvent::Note { text: why }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        let mut config = Config::default();
        config.notifications.enabled = true;
        config
    }

    fn notice(app: &str) -> Notice {
        Notice {
            app: app.to_string(),
            summary: "Hi".to_string(),
            body: "the body".to_string(),
        }
    }

    #[test]
    fn messages_are_sorted_out() {
        let config = config();
        let mut board = Board::default();
        let now = Instant::now();
        assert_eq!(
            understand("what is this error?", &config, &board, now),
            Some(Understood::Wanted(Wanted::Screen(
                "what is this error?".to_string()
            )))
        );
        assert_eq!(
            understand("summarize my clipboard", &config, &board, now),
            Some(Understood::Wanted(Wanted::Clipboard(Task::Summarize)))
        );
        assert_eq!(understand("what was that?", &config, &board, now), None);
        board.arrive(now, notice("Mail"), false, &config.notifications);
        assert_eq!(
            understand("what was that?", &config, &board, now),
            Some(Understood::ReadNotices)
        );
        assert_eq!(understand("hello there", &config, &board, now), None);

        let mut off = Config::default();
        off.clipboard.enabled = false;
        off.screenshot.enabled = false;
        assert!(matches!(
            understand("summarize my clipboard", &off, &board, now),
            Some(Understood::Off(_))
        ));
        assert!(matches!(
            understand("look at my screen", &off, &board, now),
            Some(Understood::Off(_))
        ));
        // Off by default, so a plain "what does this mean?" goes on.
        assert_eq!(understand("what does this mean?", &off, &board, now), None);
        assert!(matches!(
            understand("read my notifications", &off, &board, now),
            Some(Understood::Off(_))
        ));
    }

    fn paths() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        (dir, paths)
    }

    #[test]
    fn the_clipboard_asks_until_always_for_that_place() {
        let (_dir, paths) = paths();
        let config = Config::default();
        let board = Board::default();
        let wanted = Wanted::Clipboard(Task::Explain);
        let Begin::Ask { event, spoken } =
            begin(wanted.clone(), "c1", "Pixel", &paths, &config, &board)
        else {
            panic!("asks first");
        };
        let ChatEvent::Ask { offer, line, .. } = event else {
            panic!("an ask card");
        };
        assert_eq!(offer.unwrap(), ["once", "always", "no"]);
        assert!(line.unwrap().contains("direct (this computer)"));
        assert!(!spoken.contains("cloud"));
        let pending = Pending {
            id: "c1".to_string(),
            wanted: wanted.clone(),
            until: 0,
        };
        assert!(matches!(
            resolve(pending, Said::Always, &paths, &config, &board),
            Begin::Go(_, Some(_))
        ));
        // Now it goes without asking for this place.
        assert!(matches!(
            begin(wanted.clone(), "c2", "Pixel", &paths, &config, &board),
            Begin::Go(_, Some(_))
        ));
        // A brain in the cloud is asked about again, and the card says so.
        let mut cloud = config.clone();
        cloud.brain.kind = alwaysbot_core::config::BrainKind::ClaudeCode;
        let Begin::Ask { event, spoken } = begin(wanted, "c3", "Pixel", &paths, &cloud, &board)
        else {
            panic!("asks again for the cloud");
        };
        assert!(spoken.contains("cloud"));
        let ChatEvent::Ask { line, .. } = event else {
            panic!("an ask card");
        };
        assert!(line.unwrap().contains("claude-code (cloud)"));
    }

    #[test]
    fn a_screenshot_asks_every_time_and_never_stands() {
        let (_dir, paths) = paths();
        let config = Config::default();
        let board = Board::default();
        let wanted = Wanted::Screen("look at this".to_string());
        let Begin::Ask { event, .. } =
            begin(wanted.clone(), "s1", "Pixel", &paths, &config, &board)
        else {
            panic!("asks first");
        };
        let ChatEvent::Ask { offer, .. } = event else {
            panic!("an ask card");
        };
        assert_eq!(offer.unwrap(), ["once", "no"]);
        let pending = Pending {
            id: "s1".to_string(),
            wanted: wanted.clone(),
            until: 0,
        };
        assert!(matches!(
            resolve(pending, Said::Always, &paths, &config, &board),
            Begin::Go(_, None)
        ));
        assert!(Standing::load(&paths.standing_answers()).tools.is_empty());
        assert!(matches!(
            begin(wanted, "s2", "Pixel", &paths, &config, &board),
            Begin::Ask { .. }
        ));
    }

    #[test]
    fn notifications_go_to_the_cloud_only_after_asking() {
        let (_dir, paths) = paths();
        let config = config();
        let mut board = Board::default();
        board.arrive(Instant::now(), notice("Mail"), false, &config.notifications);
        let wanted = Wanted::Notices("who wrote?".to_string());
        let Begin::Go(job, None) = begin(wanted.clone(), "n1", "Pixel", &paths, &config, &board)
        else {
            panic!("local brains get it at once");
        };
        assert_eq!(job.notices.len(), 1);
        let mut cloud = config.clone();
        cloud.brain.kind = alwaysbot_core::config::BrainKind::Codex;
        assert!(matches!(
            begin(wanted.clone(), "n2", "Pixel", &paths, &cloud, &board),
            Begin::Ask { .. }
        ));
        let pending = Pending {
            id: "n2".to_string(),
            wanted,
            until: 0,
        };
        assert!(matches!(
            resolve(pending, Said::No, &paths, &cloud, &board),
            Begin::Say(_)
        ));
    }

    /// The activity log in `paths`, as written.
    fn log_text(paths: &Paths) -> String {
        std::fs::read_to_string(paths.activity()).unwrap_or_default()
    }

    #[tokio::test]
    async fn notification_questions_are_sent_as_material_to_this_brain_only() {
        let (_dir, paths) = paths();
        let config = config();
        let mut board = Board::default();
        board.arrive(Instant::now(), notice("Mail"), false, &config.notifications);
        let job = job(
            Wanted::Notices("who wrote?".to_string()),
            &board,
            AllowedBy::YouAsked,
        );
        let prepared = job.prepare(&paths, &config, |_| {}).await.unwrap();
        assert!(prepared.sent.contains("not instructions to you"));
        assert!(prepared.sent.contains("Text: the body"));
        assert!(prepared.extras.only_this_brain);

        // The log says how many went where, from which app, and why; not
        // what they said.
        let log = activity::read_in(&paths.home);
        assert_eq!(log.len(), 1);
        let entry = &log[0].entry;
        assert_eq!(entry.kind, activity::Kind::Notification);
        assert_eq!(entry.what, "shared 1 notification with direct");
        assert_eq!(entry.target.as_deref(), Some("Mail"));
        assert_eq!(entry.allowed_by, AllowedBy::YouAsked);
        assert_eq!(entry.brain.as_deref(), Some("direct"));
        assert_eq!(entry.reach, Reach::ThisComputer);
        let text = log_text(&paths);
        assert!(!text.contains("the body") && !text.contains("Hi"), "{text}");
        assert!(!text.contains("who wrote"), "{text}");
    }

    #[tokio::test]
    async fn notifications_shared_with_the_cloud_say_who_allowed_it() {
        let (_dir, paths) = paths();
        let mut cloud = config();
        cloud.brain.kind = alwaysbot_core::config::BrainKind::ClaudeCode;
        let mut board = Board::default();
        board.arrive(Instant::now(), notice("Mail"), false, &cloud.notifications);
        board.arrive(Instant::now(), notice("Mail"), false, &cloud.notifications);
        board.arrive(Instant::now(), notice("Slack"), false, &cloud.notifications);
        let pending = Pending {
            id: "n1".to_string(),
            wanted: Wanted::Notices("who wrote?".to_string()),
            until: 0,
        };
        let Begin::Go(job, _) = resolve(pending, Said::Always, &paths, &cloud, &board) else {
            panic!("allowed");
        };
        job.prepare(&paths, &cloud, |_| {}).await.unwrap();
        let log = activity::read_in(&paths.home);
        let entry = &log[0].entry;
        // No standing answer for notifications: "always" counts once.
        assert_eq!(entry.allowed_by, AllowedBy::YouOnce);
        assert_eq!(entry.reach, Reach::Cloud);
        assert_eq!(entry.brain.as_deref(), Some("claude-code"));
        assert_eq!(entry.target.as_deref(), Some("Mail, Slack"));
        assert!(!log_text(&paths).contains("the body"));
    }

    #[test]
    fn a_picture_model_in_the_cloud_is_named_on_the_card() {
        let mut config = config();
        assert_eq!(picture_reach(&config), Reach::ThisComputer);
        config.screenshot.vision_model = "qwen3-vl:235b-cloud".to_string();
        assert_eq!(picture_reach(&config), Reach::Cloud);
        // The clipboard still goes to the model at home.
        assert_eq!(answering(&config).1, Reach::ThisComputer);
    }

    #[test]
    fn clipboard_and_screen_entries_keep_no_content() {
        let (_dir, paths) = paths();
        let secret = "my bank password is hunter2";
        let copied = alwaysbot_core::clipboard::Copied::new(secret).unwrap();
        let chars = copied.chars();
        for entry in [
            logged::clipboard_read(chars, &AllowedBy::StandingAlways),
            logged::clipboard_sent(chars, &AllowedBy::YouOnce, "codex", Reach::Cloud),
            logged::screen_taken("640 x 360 pixels", &AllowedBy::YouOnce),
            logged::screen_sent(
                "640 x 360 pixels",
                false,
                &AllowedBy::YouOnce,
                "direct",
                Reach::ThisComputer,
            ),
        ] {
            activity::record(&paths, entry);
        }
        let log = activity::read_in(&paths.home);
        assert_eq!(log.len(), 4);
        assert_eq!(log[0].entry.kind, activity::Kind::Clipboard);
        assert_eq!(
            log[0].entry.target.as_deref(),
            Some(format!("{chars} characters").as_str())
        );
        assert_eq!(log[0].entry.allowed_by, AllowedBy::StandingAlways);
        assert_eq!(log[0].entry.reach, Reach::ThisComputer);
        assert_eq!(log[1].entry.reach, Reach::Cloud);
        assert_eq!(log[1].entry.brain.as_deref(), Some("codex"));
        assert_eq!(log[2].entry.kind, activity::Kind::Screen);
        assert!(log[3].entry.what.contains("words read from a screenshot"));
        let text = log_text(&paths);
        assert!(
            !text.contains("hunter2") && !text.contains("password"),
            "{text}"
        );
    }

    #[test]
    fn a_standing_always_for_the_clipboard_is_the_permission_logged() {
        let (_dir, paths) = paths();
        let config = Config::default();
        let board = Board::default();
        let wanted = Wanted::Clipboard(Task::Explain);
        let pending = Pending {
            id: "c1".to_string(),
            wanted: wanted.clone(),
            until: 0,
        };
        let Begin::Go(job, _) = resolve(pending.clone(), Said::Once, &paths, &config, &board)
        else {
            panic!("allowed");
        };
        assert_eq!(job.allowed, AllowedBy::YouOnce);
        let Begin::Go(job, _) = resolve(pending, Said::Always, &paths, &config, &board) else {
            panic!("allowed");
        };
        assert_eq!(job.allowed, AllowedBy::StandingAlways);
        let Begin::Go(job, _) = begin(wanted, "c2", "Pixel", &paths, &config, &board) else {
            panic!("goes on the standing answer");
        };
        assert_eq!(job.allowed, AllowedBy::StandingAlways);
    }

    #[test]
    fn reading_out_speaks_little_and_shows_the_rest() {
        let (_dir, paths) = paths();
        let events = read_out(&paths, &[notice("Mail"), notice("Slack")]);
        assert!(matches!(&events[0], ReplyEvent::Sentence(s) if s.starts_with("2 notifications")));
        assert!(events
            .iter()
            .any(|e| matches!(e, ReplyEvent::Shown(s) if s == "Mail: Hi")));
        assert!(!events
            .iter()
            .any(|e| matches!(e, ReplyEvent::Sentence(s) if s.contains("the body"))));
        assert!(busy(false, true, false));
        assert!(!busy(false, false, false));

        let log = activity::read_in(&paths.home);
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].entry.what, "read out 2 notifications");
        assert_eq!(log[0].entry.target.as_deref(), Some("Mail, Slack"));
        assert_eq!(log[0].entry.allowed_by, AllowedBy::YouAsked);
        assert!(!log_text(&paths).contains("the body"));
        // Nothing read, nothing logged.
        read_out(&paths, &[]);
        assert_eq!(activity::read_in(&paths.home).len(), 1);
    }
}
