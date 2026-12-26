//! Commands and questions about the house, understood without a model:
//! "lights off", "set the heat to 68", "is the garage door shut?". Only
//! whole sentences about devices the user picked count. Anything left over
//! ("turn off the lights when I leave") makes it a message for the brain,
//! so a command is never half understood.

use super::{listed, Act, Device, Home, May, State};

/// What a message asks of the house.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    /// Do these, together.
    Do(Vec<(Device, Act)>),
    /// "Is the garage door open?": whether these are `word`.
    Whether { devices: Vec<Device>, word: Word },
    /// "Which lights are on?", "is anything unlocked?".
    Which { devices: Vec<Device>, word: Word },
    /// "What's the kitchen sensor?": how these are.
    How(Vec<Device>),
    /// "How warm is it in the bedroom?".
    Warm(Vec<Device>),
    /// More than one fits and only one was meant.
    Several(Vec<String>),
    /// The device is there but may only be looked at.
    OnlySeen(String),
}

/// How something can be asked to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Word {
    On,
    Off,
    Open,
    Closed,
    Locked,
    Unlocked,
}

impl Word {
    fn read(word: &str) -> Option<Word> {
        Some(match word {
            "on" | "running" => Word::On,
            "off" => Word::Off,
            "open" | "opened" => Word::Open,
            "closed" | "shut" | "close" => Word::Closed,
            "locked" => Word::Locked,
            "unlocked" => Word::Unlocked,
            _ => return None,
        })
    }

    fn as_str(self) -> &'static str {
        match self {
            Word::On => "on",
            Word::Off => "off",
            Word::Open => "open",
            Word::Closed => "closed",
            Word::Locked => "locked",
            Word::Unlocked => "unlocked",
        }
    }

    /// Whether the device is so; `None` when its state does not say.
    pub fn holds(self, state: &State) -> Option<bool> {
        if !state.known() {
            return None;
        }
        let word = state.word();
        let kind = state.id.split('.').next().unwrap_or_default();
        let on = match kind {
            // Heating is "heat", "cool", "auto"; a player is "playing".
            "climate" | "media_player" | "humidifier" | "vacuum" => match state.state.as_str() {
                "off" | "idle" | "standby" | "docked" => Some(false),
                _ => Some(true),
            },
            _ => match word.as_str() {
                "on" | "running" | "active" => Some(true),
                "off" | "not running" | "clear" => Some(false),
                _ => None,
            },
        };
        let open = match word.as_str() {
            "open" | "opening" | "closing" => Some(true),
            "closed" => Some(false),
            _ => None,
        };
        let locked = match word.as_str() {
            "locked" => Some(true),
            "unlocked" | "locking" | "unlocking" | "open" | "opening" | "jammed" => Some(false),
            _ => None,
        };
        match self {
            Word::On => on,
            Word::Off => on.map(|v| !v),
            Word::Open => open,
            Word::Closed => open.map(|v| !v),
            Word::Locked => locked,
            Word::Unlocked => locked.map(|v| !v),
        }
    }

    /// Whether a device of this kind can be so at all.
    fn fits(self, device: &Device) -> bool {
        let class = device.class.as_str();
        match (self, device.kind()) {
            (Word::Open | Word::Closed, "cover" | "valve") => true,
            (Word::Open | Word::Closed, "binary_sensor") => {
                matches!(class, "door" | "garage_door" | "opening" | "window")
            }
            (Word::Locked | Word::Unlocked, "lock") => true,
            (Word::Locked | Word::Unlocked, "binary_sensor") => class == "lock",
            (Word::On | Word::Off, "binary_sensor") => !matches!(
                class,
                "door" | "garage_door" | "opening" | "window" | "lock"
            ),
            (Word::On | Word::Off, kind) => matches!(
                kind,
                "light"
                    | "switch"
                    | "fan"
                    | "input_boolean"
                    | "climate"
                    | "media_player"
                    | "humidifier"
                    | "vacuum"
                    | "script"
            ),
            _ => false,
        }
    }
}

/// Lowercase words, without punctuation. Digits keep their point, and a
/// percent sign is a word of its own.
pub(super) fn split(text: &str) -> Vec<String> {
    let text = text
        .to_lowercase()
        .replace(['’', '`'], "'")
        .replace('%', " percent ")
        .replace('°', " degrees ");
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut word = String::new();
    for (i, c) in chars.iter().enumerate() {
        let point = *c == '.'
            && word.chars().last().is_some_and(|c| c.is_ascii_digit())
            && chars.get(i + 1).is_some_and(char::is_ascii_digit);
        if c.is_alphanumeric() || *c == '\'' || point {
            word.push(*c);
        } else if !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// A target as [`find`] takes it.
pub fn spoken(text: &str) -> Vec<String> {
    split(text)
}

/// Words that say nothing about which device is meant.
const ARTICLES: &[&str] = &["the", "my", "our", "a", "an", "all", "every", "of"];

/// What people call kinds of device, the first form singular.
const KINDS: &[(&[&str], &str)] = &[
    (&["light", "lights", "lamp", "lamps"], "light"),
    (&["fan", "fans"], "fan"),
    (
        &["switch", "switches", "plug", "plugs", "outlet", "outlets"],
        "switch",
    ),
    (
        &[
            "blind", "blinds", "shade", "shades", "curtain", "curtains", "shutter", "shutters",
        ],
        "blinds",
    ),
    (&["door", "doors"], "door"),
    (&["window", "windows"], "window"),
    (&["garage"], "garage"),
    (&["lock", "locks"], "lock"),
    (
        &[
            "thermostat",
            "thermostats",
            "heat",
            "heating",
            "heater",
            "ac",
            "temperature",
            "air",
            "conditioning",
            "conditioner",
        ],
        "climate",
    ),
    (&["alarm"], "alarm"),
    (&["vacuum", "vacuums"], "vacuum"),
];

/// Kind words that are one of a thing: "the lamp", not "the lamps".
fn plural(word: &str) -> bool {
    word.ends_with('s') || matches!(word, "heat" | "heating" | "temperature")
}

fn is_kind(device: &Device, kind: &str) -> bool {
    let named = |words: &[&str]| {
        split(&device.name)
            .iter()
            .any(|w| words.contains(&w.as_str()))
    };
    let class = device.class.as_str();
    match (kind, device.kind()) {
        ("light", "light") => true,
        ("light", "switch" | "input_boolean") => named(&["light", "lights", "lamp", "lamps"]),
        ("fan", "fan") => true,
        ("fan", "switch") => named(&["fan"]),
        ("switch", "switch" | "input_boolean") => true,
        ("blinds", "cover") => matches!(class, "blind" | "shade" | "curtain" | "shutter"),
        ("door", "cover") => matches!(class, "door" | "garage" | "gate"),
        ("door", "binary_sensor") => matches!(class, "door" | "garage_door"),
        ("door", "lock") => true,
        ("window", "cover" | "binary_sensor") => class == "window",
        ("garage", "cover") => class == "garage",
        ("garage", "binary_sensor") => class == "garage_door",
        ("lock", "lock") => true,
        ("climate", "climate") => true,
        ("alarm", "alarm_control_panel") => true,
        ("vacuum", "vacuum") => true,
        _ => false,
    }
}

/// Which devices the words of a target name.
#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    Devices(Vec<Device>),
    /// More than one device fits words that mean one.
    Several(Vec<String>),
}

/// "ceiling light" and "ceiling lights" are the same name.
fn same_words(a: &[String], b: &[String]) -> bool {
    let stem = |w: &String| w.strip_suffix('s').unwrap_or(w).to_string();
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a == b || stem(a) == stem(b))
}

fn plain(words: &[String]) -> Vec<String> {
    words
        .iter()
        .filter(|w| !ARTICLES.contains(&w.as_str()))
        .cloned()
        .collect()
}

/// The devices among `home`'s that `fits` and that `target` names: by name,
/// by room and name, by room and kind ("office lights", "lights in the
/// office"), by kind alone, or by words only one of them has. Every word
/// has to be used up.
pub fn find(home: &Home, target: &[String], fits: &dyn Fn(&Device) -> bool) -> Option<Found> {
    let all: Vec<&Device> = home.devices.iter().filter(|d| fits(d)).collect();
    let every = target.iter().any(|w| w == "all" || w == "every");
    let mut words = plain(target);
    // "lights in the office" is "office lights".
    if let Some(at) = words.iter().rposition(|w| w == "in" || w == "on") {
        if at > 0 && at + 1 < words.len() {
            let mut turned = words[at + 1..].to_vec();
            turned.extend_from_slice(&words[..at]);
            words = turned;
        }
    }
    if words.is_empty() {
        return None;
    }
    let found =
        |devices: Vec<&Device>| Some(Found::Devices(devices.into_iter().cloned().collect()));
    let one_of = |devices: Vec<&Device>| match devices.len() {
        1 => found(devices),
        _ => Some(Found::Several(
            devices
                .iter()
                .map(|d| {
                    if d.area.is_empty() {
                        d.name.clone()
                    } else {
                        format!("{} ({})", d.name, d.area)
                    }
                })
                .collect(),
        )),
    };
    let named = |wanted: &dyn Fn(&Device) -> Vec<String>| -> Vec<&Device> {
        all.iter()
            .filter(|d| same_words(&words, &wanted(d)))
            .copied()
            .collect()
    };
    for wanted in [
        &(|d: &Device| plain(&split(&d.name))) as &dyn Fn(&Device) -> Vec<String>,
        &|d: &Device| plain(&split(&format!("{} {}", d.area, d.name))),
    ] {
        let by_name = named(wanted);
        if !by_name.is_empty() {
            return one_of(by_name);
        }
    }
    // A kind, alone or in a room. "Garage door" is one kind here.
    let last = words.last().expect("not empty");
    let kind = KINDS
        .iter()
        .find(|(names, _)| names.contains(&last.as_str()))
        .map(|(_, kind)| *kind);
    if let Some(kind) = kind {
        let mut room = words[..words.len() - 1].to_vec();
        let mut kind = kind;
        match (kind, room.last().map(String::as_str)) {
            ("door", Some("garage")) => {
                kind = "garage";
                room.pop();
            }
            ("climate", Some("air")) => {
                room.pop();
            }
            _ => {}
        }
        let of_kind: Vec<&Device> = all
            .iter()
            .filter(|d| {
                is_kind(d, kind) && (room.is_empty() || same_words(&room, &plain(&split(&d.area))))
            })
            .copied()
            .collect();
        if !of_kind.is_empty() {
            // "The office light" means the office's light, all of it; "the
            // light" of a whole house has to be one.
            return if every || plural(last) || (kind == "light" && !room.is_empty()) {
                found(of_kind)
            } else {
                one_of(of_kind)
            };
        }
    }
    // Words that only one device's name and room have.
    let mut holding: Vec<&Device> = all
        .iter()
        .filter(|d| {
            let has = split(&format!("{} {}", d.area, d.name));
            words.iter().all(|w| has.contains(w))
                && words.iter().any(|w| split(&d.name).contains(w))
        })
        .copied()
        .collect();
    if holding.len() > 1 {
        return one_of(holding);
    }
    holding.pop().and_then(|d| found(vec![d]))
}

const POLITE: &[&str] = &[
    "please", "hey", "ok", "okay", "so", "and", "now", "just", "thanks",
];

/// The words of the request without "could you", "please" and the bot's
/// name.
fn request(text: &str, name: &str) -> Vec<String> {
    let mut words = split(text);
    let name = split(name);
    loop {
        let before = words.len();
        while words.first().is_some_and(|w| POLITE.contains(&w.as_str())) {
            words.remove(0);
        }
        if !name.is_empty() && words.len() > name.len() && words.starts_with(&name) {
            words.drain(..name.len());
        }
        for lead in [
            &["can", "you"][..],
            &["could", "you"],
            &["would", "you"],
            &["will", "you"],
            &["go", "ahead", "and"],
        ] {
            if words.len() > lead.len() && words.iter().zip(lead).all(|(a, b)| a == b) {
                words.drain(..lead.len());
            }
        }
        for tail in [&["for", "me"][..], &["right", "now"], &["thank", "you"]] {
            let n = words.len();
            if n > tail.len()
                && words[n - tail.len()..]
                    .iter()
                    .zip(tail)
                    .all(|(a, b)| a == b)
            {
                words.truncate(n - tail.len());
            }
        }
        while words.len() > 1 && words.last().is_some_and(|w| POLITE.contains(&w.as_str())) {
            words.pop();
        }
        if words.len() == before {
            return words;
        }
    }
}

/// Reads a number, in digits or in words up to a hundred, that is all of
/// `words`.
fn number(words: &[String]) -> Option<f64> {
    const ONES: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    let ones = |w: &str| ONES.iter().position(|o| *o == w).map(|n| n as f64);
    let tens = |w: &str| {
        TENS.iter()
            .position(|t| *t == w)
            .map(|n| (n + 2) as f64 * 10.0)
    };
    match words {
        [one] => one
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && one.starts_with(|c: char| c.is_ascii_digit()))
            .or_else(|| ones(one))
            .or_else(|| tens(one))
            .or((one == "half").then_some(50.0)),
        [ten, one] => {
            if (ten == "one" || ten == "a") && one == "hundred" {
                return Some(100.0);
            }
            Some(tens(ten)? + ones(one).filter(|n| (1.0..10.0).contains(n))?)
        }
        _ => None,
    }
}

/// The amount after "to": "40 percent", "68", "sixty eight degrees".
enum Amount {
    Percent(u8),
    Degrees(f64),
    Plain(f64),
}

fn amount(words: &[String]) -> Option<Amount> {
    let percent = |n: f64| (0.0..=100.0).contains(&n).then_some(n.round() as u8);
    let mut words = words.to_vec();
    if words
        .last()
        .is_some_and(|w| matches!(w.as_str(), "fahrenheit" | "celsius" | "f" | "c"))
        && words.len() > 1
    {
        words.pop();
    }
    match words.last().map(String::as_str) {
        Some("percent") => Some(Amount::Percent(percent(number(
            &words[..words.len() - 1],
        )?)?)),
        Some("degrees" | "degree") => Some(Amount::Degrees(number(&words[..words.len() - 1])?)),
        Some("half") => Some(Amount::Percent(50)),
        _ => Some(Amount::Plain(number(&words)?)),
    }
}

fn act_for(device: &Device, amount: &Amount) -> Option<Act> {
    let act = match (device.kind(), amount) {
        ("climate", Amount::Degrees(n) | Amount::Plain(n)) => Act::Degrees(*n),
        ("climate", Amount::Percent(_)) => return None,
        (_, Amount::Percent(p)) => Act::Level(*p),
        (_, Amount::Plain(n)) if (0.0..=100.0).contains(n) => Act::Level(n.round() as u8),
        _ => return None,
    };
    device.call(act).map(|_| act)
}

/// The devices for `target` with what to do with each, or the reason not.
fn plan(home: &Home, target: &[String], act: &dyn Fn(&Device) -> Option<Act>) -> Option<Asked> {
    let can = |d: &Device| act(d).is_some();
    let mut chosen: Vec<(Device, Act)> = Vec::new();
    // "the lamp and the fan" is two targets, unless a device is called so.
    let whole = find(home, target, &can);
    let targets: Vec<Vec<String>> = if whole.is_some() {
        vec![target.to_vec()]
    } else {
        target
            .split(|w| w == "and")
            .map(<[String]>::to_vec)
            .collect()
    };
    for target in targets {
        match find(home, &target, &can)? {
            Found::Several(names) => return Some(Asked::Several(names)),
            Found::Devices(devices) => {
                for device in devices {
                    let act = act(&device)?;
                    if !chosen.iter().any(|(d, _)| d.id == device.id) {
                        chosen.push((device, act));
                    }
                }
            }
        }
    }
    let (usable, seen): (Vec<_>, Vec<_>) = chosen.into_iter().partition(|(d, _)| d.may == May::Use);
    if usable.is_empty() {
        let names: Vec<String> = seen.iter().map(|(d, _)| d.name.clone()).collect();
        return Some(Asked::OnlySeen(listed(&names)));
    }
    Some(Asked::Do(usable))
}

/// What `text` asks of the house, or `None` when it is about something
/// else. `name` is the bot's.
pub fn understand(text: &str, name: &str, home: &Home) -> Option<Asked> {
    if !home.ready() || text.chars().count() > 200 {
        return None;
    }
    let words = request(text, name);
    if words.len() < 2 || words.len() > 20 {
        return None;
    }
    question(home, &words).or_else(|| command(home, &words))
}

fn command(home: &Home, words: &[String]) -> Option<Asked> {
    let w: Vec<&str> = words.iter().map(String::as_str).collect();
    let fixed = |act: Act| move |d: &Device| d.call(act).map(|_| act);
    let on_off = |word: &str| match word {
        "on" => Some(Act::On),
        "off" => Some(Act::Off),
        _ => None,
    };
    // "set the heat to 68", "dim the lamp to 40 percent", "turn the heat up
    // to 70".
    let setting = matches!(
        w[0],
        "set" | "turn" | "change" | "dim" | "brighten" | "put" | "raise" | "lower"
    );
    if setting {
        if let Some(at) = w.iter().rposition(|w| *w == "to" || *w == "at") {
            let mut target = words[1..at].to_vec();
            for edge in [0, target.len().saturating_sub(1)] {
                if target
                    .get(edge)
                    .is_some_and(|w| matches!(w.as_str(), "up" | "down"))
                {
                    target.remove(edge);
                    break;
                }
            }
            for lead in ["brightness", "level", "speed"] {
                if target.contains(&lead.to_string()) {
                    target.retain(|w| w != lead);
                }
            }
            let amount = amount(&words[at + 1..])?;
            return plan(home, &target, &|d| act_for(d, &amount));
        }
    }
    let rest = &words[1..];
    match w[0] {
        "turn" | "switch" | "put" | "shut" if on_off(w[1]).is_some() && w.len() > 2 => {
            let act = on_off(w[1])?;
            plan(home, &words[2..], &fixed(act))
        }
        "turn" | "switch" | "put" if on_off(w[w.len() - 1]).is_some() && w.len() > 2 => {
            let act = on_off(w[w.len() - 1])?;
            plan(home, &words[1..words.len() - 1], &fixed(act))
        }
        "dim" => plan(home, rest, &fixed(Act::Level(30))),
        "open" => plan(home, rest, &fixed(Act::Open)),
        "close" | "shut" => plan(home, rest, &fixed(Act::Close)),
        "lock" => plan(home, rest, &fixed(Act::Lock)),
        "unlock" => plan(home, rest, &fixed(Act::Unlock)),
        "arm" => plan(home, rest, &fixed(Act::ArmAway)),
        "disarm" => plan(home, rest, &fixed(Act::Disarm)),
        "run" | "start" | "activate" | "trigger" | "press" => plan(home, rest, &fixed(Act::Start)),
        "stop" => plan(home, rest, &fixed(Act::Stop)),
        "dock" => plan(home, rest, &fixed(Act::Dock)),
        // "Lights off."
        _ => {
            let act = on_off(w[w.len() - 1])?;
            plan(home, &words[..words.len() - 1], &fixed(act))
        }
    }
}

fn question(home: &Home, words: &[String]) -> Option<Asked> {
    let w: Vec<&str> = words.iter().map(String::as_str).collect();
    let n = w.len();
    match w[0] {
        "is" | "are" => {
            let word = Word::read(w[n - 1])?;
            let mut target = words[1..n - 1].to_vec();
            while target
                .last()
                .is_some_and(|w| matches!(w.as_str(), "still" | "turned" | "left" | "currently"))
            {
                target.pop();
            }
            let any = |t: &[String]| {
                t.first()
                    .is_some_and(|w| matches!(w.as_str(), "any" | "anything" | "something"))
            };
            if any(&target) {
                return which(home, &target[1..], word);
            }
            about(home, &target, word)
        }
        // "Which lights are on?", "what's unlocked?"
        "which" | "what" | "what's" | "whats" if Word::read(w[n - 1]).is_some() => {
            let word = Word::read(w[n - 1])?;
            let mut target = words[1..n - 1].to_vec();
            if target.last().is_some_and(|w| w == "still" || w == "left") {
                target.pop();
            }
            if target.last().is_some_and(|w| w == "is" || w == "are") {
                target.pop();
            } else if !matches!(w[0], "what's" | "whats") {
                return None;
            }
            which(home, &target, word)
        }
        "did" if n > 3 && w[1] == "i" => match w[2] {
            "leave" => about(home, &words[3..n - 1], Word::read(w[n - 1])?),
            "lock" => about(home, &words[3..], Word::Locked),
            "close" | "shut" => about(home, &words[3..], Word::Closed),
            "turn" if w[3] == "off" => about(home, &words[4..], Word::Off),
            "turn" if w[n - 1] == "off" => about(home, &words[3..n - 1], Word::Off),
            _ => None,
        },
        "how" if n > 3 && matches!(w[1], "warm" | "cold" | "hot") && w[2] == "is" => {
            let from = if w[3] == "it" { 4 } else { 3 };
            warm(home, &words[from..])
        }
        "what's" | "whats" | "what" | "how's" | "how" => {
            let mut rest = &words[1..];
            if matches!(w[0], "what" | "how") {
                if w[1] != "is" && w[1] != "are" {
                    return None;
                }
                rest = &rest[1..];
            }
            let rest = plain(rest);
            if rest.first().is_some_and(|w| w == "temperature") && rest.len() > 1 {
                return warm(home, &rest[1..]);
            }
            if rest.last().is_some_and(|w| w == "temperature") && rest.len() > 1 {
                if let Some(warm) = warm(home, &rest[..rest.len() - 1]) {
                    return Some(warm);
                }
            }
            let rest = match rest.first().map(String::as_str) {
                Some("status" | "state") => &rest[1..],
                _ => &rest[..],
            };
            // Only by its whole name, so "what's a fan" stays a question
            // for the brain.
            let devices: Vec<Device> = home
                .devices
                .iter()
                .filter(|d| {
                    let name = plain(&split(&d.name));
                    let room = plain(&split(&format!("{} {}", d.area, d.name)));
                    (rest.len() > 1 && same_words(rest, &name))
                        || (!d.area.is_empty() && same_words(rest, &room))
                })
                .cloned()
                .collect();
            (!devices.is_empty()).then_some(Asked::How(devices))
        }
        _ => None,
    }
}

fn about(home: &Home, target: &[String], word: Word) -> Option<Asked> {
    Some(match find(home, target, &|d| word.fits(d))? {
        Found::Devices(devices) => Asked::Whether { devices, word },
        // Asked about, every one of them is an answer.
        Found::Several(_) => {
            let mut all = target.to_vec();
            all.insert(0, "all".into());
            match find(home, &all, &|d| word.fits(d))? {
                Found::Devices(devices) => Asked::Whether { devices, word },
                Found::Several(names) => Asked::Several(names),
            }
        }
    })
}

fn which(home: &Home, target: &[String], word: Word) -> Option<Asked> {
    let target = plain(target);
    // "What's on?" is about a television more often than about lights.
    if target.is_empty() && matches!(word, Word::On | Word::Off) {
        return None;
    }
    let devices = if target.is_empty() {
        home.devices
            .iter()
            .filter(|d| word.fits(d))
            .cloned()
            .collect()
    } else {
        let mut all = target;
        all.insert(0, "all".into());
        match find(home, &all, &|d| word.fits(d))? {
            Found::Devices(devices) => devices,
            Found::Several(_) => return None,
        }
    };
    (!devices.is_empty()).then_some(Asked::Which { devices, word })
}

/// Thermometers and thermostats in a room, or by name.
fn warm(home: &Home, target: &[String]) -> Option<Asked> {
    let target: Vec<String> = plain(target)
        .into_iter()
        .filter(|w| !matches!(w.as_str(), "in" | "inside" | "at" | "is" | "right" | "it"))
        .collect();
    if target.is_empty() {
        return None;
    }
    let measures = |d: &&Device| d.kind() == "climate" || d.class == "temperature";
    let mut devices: Vec<Device> = home
        .devices
        .iter()
        .filter(measures)
        .filter(|d| {
            let name: Vec<String> = plain(&split(&d.name))
                .into_iter()
                .filter(|w| !matches!(w.as_str(), "temperature" | "thermostat" | "sensor"))
                .collect();
            same_words(&target, &plain(&split(&d.area))) || same_words(&target, &name)
        })
        .cloned()
        .collect();
    // One thermometer answers better than the thermostat beside it.
    if devices.iter().any(|d| d.class == "temperature") {
        devices.retain(|d| d.class == "temperature");
    }
    (!devices.is_empty()).then_some(Asked::Warm(devices))
}

fn are(names: &[String]) -> &'static str {
    match names {
        [one] if !one.to_lowercase().ends_with('s') => "is",
        _ => "are",
    }
}

/// The answer to a question, from the devices' states: a short sentence to
/// say, and lines that are only shown.
pub fn answer(asked: &Asked, states: &[State]) -> (String, Vec<String>) {
    let of = |d: &Device| states.iter().find(|s| s.id == d.id);
    let names =
        |devices: &[&Device]| -> Vec<String> { devices.iter().map(|d| d.name.clone()).collect() };
    match asked {
        Asked::Whether { devices, word } | Asked::Which { devices, word } => {
            let judged: Vec<(&Device, Option<bool>)> = devices
                .iter()
                .map(|d| (d, of(d).and_then(|s| word.holds(s))))
                .collect();
            let unknown: Vec<&Device> = judged
                .iter()
                .filter(|(_, v)| v.is_none())
                .map(|(d, _)| *d)
                .collect();
            let so: Vec<&Device> = judged
                .iter()
                .filter(|(_, v)| *v == Some(true))
                .map(|(d, _)| *d)
                .collect();
            let not: Vec<&Device> = judged
                .iter()
                .filter(|(_, v)| *v == Some(false))
                .map(|(d, _)| *d)
                .collect();
            let missing = |said: String| {
                if unknown.is_empty() {
                    said
                } else {
                    format!("{said} I can't tell about {}.", listed(&names(&unknown)))
                }
            };
            if so.is_empty() && not.is_empty() {
                return (
                    format!("I can't reach {} right now.", listed(&names(&unknown))),
                    Vec::new(),
                );
            }
            let which = matches!(asked, Asked::Which { .. });
            let said = |list: &[&Device], tail: &str| {
                let names = names(list);
                let line = format!("{} {} {tail}.", listed(&names), are(&names));
                let shown = if names.len() > 4 { names } else { Vec::new() };
                (line, shown)
            };
            if which {
                if so.is_empty() {
                    return (
                        missing(format!("Nothing is {}.", word.as_str())),
                        Vec::new(),
                    );
                }
                let (line, shown) = said(&so, word.as_str());
                return (missing(line), shown);
            }
            if not.is_empty() {
                let (line, shown) = said(&so, word.as_str());
                return (missing(format!("Yes, {line}")), shown);
            }
            // Say how the others are, in Home Assistant's word when it is
            // one device ("No, Garage Door is closing.").
            let tail = match not.as_slice() {
                [one] => of(one).map(State::word).unwrap_or_default(),
                _ => format!("not {}", word.as_str()),
            };
            let (line, shown) = said(&not, &tail);
            (missing(format!("No, {line}")), shown)
        }
        Asked::Warm(devices) => {
            let read: Vec<(String, f64, String)> = devices
                .iter()
                .filter_map(|d| {
                    let (t, unit) = of(d)?.temperature()?;
                    Some((d.name.clone(), t, unit.to_string()))
                })
                .collect();
            match read.as_slice() {
                [] => (
                    "I can't reach the thermometer right now.".into(),
                    Vec::new(),
                ),
                [(_, t, unit)] => (format!("It's {t}{unit}."), Vec::new()),
                many => (
                    format!("It's {}{}.", many[0].1, many[0].2),
                    many.iter()
                        .map(|(n, t, u)| format!("{n}: {t}{u}"))
                        .collect(),
                ),
            }
        }
        Asked::How(devices) => {
            let lines: Vec<String> = devices
                .iter()
                .map(|d| {
                    let how = of(d).map_or("not reachable".to_string(), State::describe);
                    format!("{}: {how}", d.name)
                })
                .collect();
            (format!("{}.", lines[0]), lines[1..].to_vec())
        }
        Asked::Several(names) => (format!("Which one: {}?", names.join(", ")), Vec::new()),
        Asked::OnlySeen(name) => (
            format!("I may only look at {name}. Settings, under Home, can change that."),
            Vec::new(),
        ),
        Asked::Do(_) => (String::new(), Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str, area: &str, class: &str) -> Device {
        Device {
            id: id.into(),
            name: name.into(),
            area: area.into(),
            class: class.into(),
            may: May::Use,
            ask: false,
        }
    }

    fn home() -> Home {
        let mut devices = vec![
            device("light.office_ceiling", "Ceiling", "Office", ""),
            device("light.office_desk", "Desk Lamp", "Office", ""),
            device("light.bedroom", "Bedroom Light", "Bedroom", ""),
            device("fan.bedroom", "Fan", "Bedroom", ""),
            device("cover.garage", "Garage Door", "Garage", "garage"),
            device("cover.blinds", "Blinds", "Living Room", "blind"),
            device("lock.front", "Front Door Lock", "Hall", ""),
            device("climate.main", "Thermostat", "Living Room", ""),
            device("sensor.bed_t", "Temperature", "Bedroom", "temperature"),
            device("binary_sensor.back", "Back Door", "Kitchen", "door"),
            device("scene.movie", "Movie Night", "", ""),
            device("switch.coffee", "Coffee Maker", "Kitchen", ""),
            device("vacuum.robo", "Rosie", "", ""),
        ];
        for d in &mut devices {
            if matches!(d.kind(), "sensor" | "binary_sensor") {
                d.may = May::See;
            }
        }
        Home {
            url: "http://192.168.1.20:8123".into(),
            devices,
            ..Home::default()
        }
    }

    fn acts(text: &str) -> Vec<(String, Act)> {
        match understand(text, "Pixel", &home()) {
            Some(Asked::Do(list)) => list.into_iter().map(|(d, a)| (d.id, a)).collect(),
            other => panic!("{text}: {other:?}"),
        }
    }

    fn one(id: &str, act: Act) -> Vec<(String, Act)> {
        vec![(id.to_string(), act)]
    }

    #[test]
    fn plain_commands_are_understood() {
        let office = |act| {
            vec![
                ("light.office_ceiling".to_string(), act),
                ("light.office_desk".to_string(), act),
            ]
        };
        assert_eq!(acts("Turn off the office lights."), office(Act::Off));
        assert_eq!(acts("turn the lights in the office on"), office(Act::On));
        assert_eq!(acts("office light off"), office(Act::Off));
        assert_eq!(acts("lights off").len(), 3);
        assert_eq!(
            acts("Pixel, could you turn off all the lights please?").len(),
            3
        );
        assert_eq!(
            acts("turn on the desk lamp"),
            one("light.office_desk", Act::On)
        );
        assert_eq!(acts("switch on the coffee"), one("switch.coffee", Act::On));
        assert_eq!(
            acts("dim the bedroom light to 40%"),
            one("light.bedroom", Act::Level(40))
        );
        assert_eq!(
            acts("set the desk lamp brightness to fifty five percent"),
            one("light.office_desk", Act::Level(55))
        );
        assert_eq!(
            acts("set the heat to 68"),
            one("climate.main", Act::Degrees(68.0))
        );
        assert_eq!(
            acts("turn the thermostat down to 65.5 degrees"),
            one("climate.main", Act::Degrees(65.5))
        );
        assert_eq!(
            acts("turn up the heat to seventy"),
            one("climate.main", Act::Degrees(70.0))
        );
        assert_eq!(acts("open the garage"), one("cover.garage", Act::Open));
        assert_eq!(
            acts("close the garage door"),
            one("cover.garage", Act::Close)
        );
        assert_eq!(acts("shut the blinds"), one("cover.blinds", Act::Close));
        assert_eq!(acts("lock the front door"), one("lock.front", Act::Lock));
        assert_eq!(
            acts("unlock the front door"),
            one("lock.front", Act::Unlock)
        );
        assert_eq!(acts("turn on movie night"), one("scene.movie", Act::On));
        assert_eq!(acts("start Rosie"), one("vacuum.robo", Act::Start));
        assert_eq!(
            acts("turn off the desk lamp and the fan"),
            vec![
                ("light.office_desk".to_string(), Act::Off),
                ("fan.bedroom".to_string(), Act::Off)
            ]
        );
    }

    #[test]
    fn anything_not_wholly_about_a_device_goes_to_the_brain() {
        for text in [
            "turn off the lights when I leave",
            "turn off the lights in ten minutes",
            "don't turn off the lights",
            "turn off the lights and play some jazz",
            "turn it off",
            "turn on do not disturb",
            "set a timer to 10 minutes",
            "set the heat to high",
            "open the settings",
            "open the garage band project",
            "lock the screen",
            "close the window",
            "what is a fan",
            "what's on",
            "what's the weather",
            "how cold is it in Paris",
            "is the office a good place to work on",
            "are you on",
            "what are you working on",
            "the office lights are nice",
            "start",
            "I went to bed with the lights on",
            "set the coffee maker to 68 degrees",
            "is it open",
            "did I leave",
            "which one is closed",
        ] {
            assert_eq!(understand(text, "Pixel", &home()), None, "{text}");
        }
        assert_eq!(understand("lights off", "Pixel", &Home::default()), None);
    }

    #[test]
    fn one_of_several_is_asked_and_looked_at_only_stays_so() {
        assert!(matches!(
            understand("turn on the light", "", &home()),
            Some(Asked::Several(names)) if names.len() == 3
        ));
        let mut seen = home();
        seen.devices.iter_mut().for_each(|d| d.may = May::See);
        assert_eq!(
            understand("open the garage door", "", &seen),
            Some(Asked::OnlySeen("Garage Door".into()))
        );
    }

    fn state(id: &str, state: &str, class: &str) -> State {
        State {
            id: id.into(),
            state: state.into(),
            class: class.into(),
            ..State::default()
        }
    }

    fn say(text: &str, states: &[State]) -> String {
        let asked = understand(text, "", &home()).unwrap_or_else(|| panic!("{text}"));
        answer(&asked, states).0
    }

    #[test]
    fn questions_are_answered_from_the_states() {
        let closed = [state("cover.garage", "closed", "garage")];
        assert_eq!(
            say("is the garage door shut?", &closed),
            "Yes, Garage Door is closed."
        );
        assert_eq!(
            say("Is the garage open?", &closed),
            "No, Garage Door is closed."
        );
        assert_eq!(
            say(
                "did I leave the garage door open?",
                &[state("cover.garage", "open", "")]
            ),
            "Yes, Garage Door is open."
        );
        assert_eq!(
            say(
                "is the garage door open",
                &[state("cover.garage", "unavailable", "")]
            ),
            "I can't reach Garage Door right now."
        );
        assert_eq!(
            say(
                "did I lock the front door?",
                &[state("lock.front", "unlocked", "")]
            ),
            "No, Front Door Lock is unlocked."
        );
        assert_eq!(
            say(
                "is the back door open?",
                &[state("binary_sensor.back", "on", "door")]
            ),
            "Yes, Back Door is open."
        );
        let lights = [
            state("light.office_ceiling", "on", ""),
            state("light.office_desk", "off", ""),
            state("light.bedroom", "on", ""),
        ];
        assert_eq!(
            say("which lights are on?", &lights),
            "Ceiling and Bedroom Light are on."
        );
        assert_eq!(
            say("are any lights on", &lights),
            "Ceiling and Bedroom Light are on."
        );
        assert_eq!(
            say("are all the lights off?", &lights),
            "No, Ceiling and Bedroom Light are not off."
        );
        assert_eq!(
            say(
                "is anything unlocked?",
                &[state("lock.front", "locked", "")]
            ),
            "Nothing is unlocked."
        );
        let mut warm = state("sensor.bed_t", "66.2", "temperature");
        warm.unit = "°F".into();
        for text in [
            "how warm is it in the bedroom?",
            "what's the temperature in the bedroom",
            "what is the bedroom temperature?",
        ] {
            assert_eq!(
                say(text, std::slice::from_ref(&warm)),
                "It's 66.2°F.",
                "{text}"
            );
        }
        assert_eq!(
            say(
                "what's the coffee maker?",
                &[state("switch.coffee", "on", "")]
            ),
            "Coffee Maker: on."
        );
    }
}
