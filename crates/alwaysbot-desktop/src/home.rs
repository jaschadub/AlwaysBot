//! The house in the desktop app (`alwaysbot_core::home`): commands and
//! questions answered without a model, and what the pet reacts to.
//!
//! `watch` runs on its own thread for as long as the app. It asks Home
//! Assistant only about the devices picked under "The pet reacts", and only
//! while one is; what it notices reaches the engine as `Command::Home`.

use std::path::Path;
use std::time::{Duration, SystemTime};

use alwaysbot_brain::home::{carry_out, About, Client, Job};
use alwaysbot_core::home::react::{Bell, Cold, Laundry};
use alwaysbot_core::home::{check_address, Device, Home, May, Reacts, State, FILE, TOKEN_ENV};
use alwaysbot_core::paths::Paths;
use alwaysbot_core::{activity, keys};
use serde::Serialize;

use crate::agenda::Answering;

/// How often the doorbell is looked at, and the thermometer and laundry.
const BELL_EVERY: Duration = Duration::from_secs(3);
const REST_EVERY: Duration = Duration::from_secs(60);
/// How often to look whether there is anything to look at.
const IDLE_EVERY: Duration = Duration::from_secs(30);
/// A gap this long between looks at the doorbell, such as after the
/// computer slept, starts it over: that ring is old news.
const BELL_STALE: Duration = Duration::from_secs(45);
/// The longest wait after looks that keep failing: Home Assistant may ban
/// an address that keeps coming with a wrong token.
const MAX_WAIT: Duration = Duration::from_secs(600);

/// Something the pet noticed about the house.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Noticed {
    /// The room got too cold, or is fine again.
    Cold(bool),
    Doorbell,
    LaundryDone,
}

/// Carries out `job`, after `before` if an answer is still on its way.
pub fn start<'a>(
    paths: &Paths,
    home: Home,
    job: Job,
    before: Option<Answering<'a>>,
) -> Answering<'a> {
    let paths = paths.clone();
    Box::pin(async move {
        let mut said = match before {
            Some(before) => before.await,
            None => Vec::new(),
        };
        let (events, entry) = carry_out(&paths.home, &home, &job).await;
        if let Some(entry) = entry {
            activity::record(&paths, entry);
        }
        said.extend(events);
        said
    })
}

/// What the looks so far came to.
#[derive(Default)]
struct Looks {
    cold: Cold,
    cold_told: bool,
    bell: Bell,
    laundry: Laundry,
    /// When the doorbell, and the rest, were last looked at.
    bell_at: Option<SystemTime>,
    rest_at: Option<SystemTime>,
    /// A look failed in the last round.
    failed: bool,
}

fn since(then: Option<SystemTime>, now: SystemTime) -> Option<Duration> {
    // A clock set back counts as a long time.
    then.map(|then| now.duration_since(then).unwrap_or(Duration::MAX))
}

impl Looks {
    /// Looks at what is due and returns what is new.
    async fn round(&mut self, client: &Client, home: &Home, now: SystemTime) -> Vec<Noticed> {
        let reacts = &home.reacts;
        let mut news = Vec::new();
        self.failed = false;
        if !reacts.doorbell.is_empty() {
            let look = self.look(client, &reacts.doorbell).await;
            self.bell(look.as_ref(), now, &mut news);
        }
        if since(self.rest_at, now).is_none_or(|gone| gone >= REST_EVERY) {
            let gone = since(self.rest_at.replace(now), now).unwrap_or_default();
            if !reacts.laundry.is_empty() {
                let look = self.look(client, &reacts.laundry).await;
                if self.laundry.feed(look.as_ref(), gone.as_secs_f64()) {
                    news.push(Noticed::LaundryDone);
                }
            }
            let degrees = if reacts.cold.is_empty() {
                None
            } else {
                let look = self.look(client, &reacts.cold).await;
                look.and_then(|s| s.temperature().map(|(degrees, _)| degrees))
            };
            self.cold(degrees, reacts.cold_below, &mut news);
        }
        news
    }

    async fn look(&mut self, client: &Client, id: &str) -> Option<State> {
        let look = client.state(id).await;
        self.failed |= look.is_err();
        look.ok()
    }

    fn bell(&mut self, look: Option<&State>, now: SystemTime, news: &mut Vec<Noticed>) {
        if since(self.bell_at.replace(now), now).is_some_and(|gone| gone > BELL_STALE) {
            self.bell = Bell::default();
        }
        if self.bell.feed(look) {
            news.push(Noticed::Doorbell);
        }
    }

    fn cold(&mut self, degrees: Option<f64>, below: Option<f64>, news: &mut Vec<Noticed>) {
        let cold = below.is_some_and(|below| self.cold.feed(degrees, below));
        if cold != self.cold_told {
            self.cold_told = cold;
            news.push(Noticed::Cold(cold));
        }
    }
}

/// Watches the house for as long as the app runs.
pub fn watch(tell: impl Fn(crate::engine::Command) + Send + 'static) {
    std::thread::spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        runtime.block_on(async move {
            let Ok(paths) = Paths::discover() else {
                return;
            };
            let mut saved = None;
            let mut home = Home::default();
            let mut looks = Looks::default();
            let mut client: Option<Client> = None;
            let mut wait = IDLE_EVERY;
            loop {
                let changed = modified(&paths.home);
                if changed != saved {
                    saved = changed;
                    home = Home::load(&paths.home).unwrap_or_default();
                    client = None;
                    wait = IDLE_EVERY;
                    if looks.cold_told {
                        tell(crate::engine::Command::Home(Noticed::Cold(false)));
                    }
                    looks = Looks::default();
                }
                if home.url.is_empty() || !home.reacts.any() {
                    tokio::time::sleep(IDLE_EVERY).await;
                    continue;
                }
                if client.is_none() {
                    client = Client::saved(&paths.home, &home).await.ok();
                }
                let fine = match &client {
                    Some(open) => {
                        for noticed in looks.round(open, &home, SystemTime::now()).await {
                            tell(crate::engine::Command::Home(noticed));
                        }
                        !looks.failed
                    }
                    None => false,
                };
                if !fine {
                    // The next try looks its address and token up again.
                    client = None;
                    tokio::time::sleep(wait).await;
                    wait = (wait * 2).min(MAX_WAIT);
                    continue;
                }
                wait = IDLE_EVERY;
                tokio::time::sleep(if home.reacts.doorbell.is_empty() {
                    REST_EVERY
                } else {
                    BELL_EVERY
                })
                .await;
            }
        });
    });
}

fn modified(folder: &Path) -> Option<SystemTime> {
    std::fs::metadata(folder.join(FILE))
        .and_then(|m| m.modified())
        .ok()
}

// --- The Home page of the settings window ------------------------------------

/// One device as the page lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub room: String,
    /// How it is right now, in words.
    pub now: String,
    /// `off`, `see` or `use`.
    pub may: &'static str,
    /// The user wants to be asked before every use.
    pub ask: bool,
    /// What it asks before whatever the user picks, such as "unlock".
    pub asks: Vec<String>,
    /// Whether there is anything to use, not only to see.
    pub usable: bool,
    /// Whether it tells a temperature.
    pub thermometer: bool,
}

/// What the Home page shows. The token never goes to the page, only
/// whether there is one.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Page {
    pub url: String,
    pub token: bool,
    /// The home's name in Home Assistant, once it answered.
    pub name: String,
    pub degrees: String,
    pub trouble: Option<String>,
    pub devices: Vec<Row>,
    pub reacts: Reacts,
}

/// The page as things stand, asking Home Assistant for its devices.
pub async fn page(paths: &Paths) -> Result<Page, String> {
    let home = Home::load(&paths.home)?;
    let mut page = Page {
        url: home.url.clone(),
        token: keys::lookup_in(&paths.home, TOKEN_ENV).is_some(),
        reacts: home.reacts.clone(),
        ..Page::default()
    };
    if home.url.is_empty() || !page.token {
        return Ok(page);
    }
    match ask(paths, &home).await {
        Ok((about, found)) => {
            page.name = about.name;
            page.degrees = about.degrees;
            page.devices = rows(&home, found);
        }
        Err(why) => {
            page.trouble = Some(why);
            // What is picked can still be taken back.
            let unknown = State {
                state: "unavailable".to_string(),
                ..State::default()
            };
            let picked = home.devices.iter().map(|d| (d.clone(), unknown.clone()));
            page.devices = rows(&home, picked.collect());
        }
    }
    Ok(page)
}

async fn ask(paths: &Paths, home: &Home) -> Result<(About, Vec<(Device, State)>), String> {
    let client = Client::saved(&paths.home, home).await?;
    let about = client.about().await?;
    Ok((about, client.devices().await?))
}

fn rows(home: &Home, mut found: Vec<(Device, State)>) -> Vec<Row> {
    // Picked devices Home Assistant no longer has stay listed, to take out.
    for gone in &home.devices {
        if !found.iter().any(|(d, _)| d.id == gone.id) {
            found.push((
                gone.clone(),
                State {
                    state: "unavailable".to_string(),
                    ..State::default()
                },
            ));
        }
    }
    found.sort_by_cached_key(|(d, _)| {
        // Rooms by name, devices without one last.
        (
            d.area.is_empty(),
            d.area.to_lowercase(),
            d.name.to_lowercase(),
        )
    });
    found
        .into_iter()
        .map(|(device, state)| {
            let picked = home.device(&device.id);
            let ask = picked.map_or(device.ask, |p| p.ask);
            let own = Device {
                ask: false,
                ..device.clone()
            };
            Row {
                may: match picked.map(|p| p.may) {
                    None => "off",
                    Some(May::See) => "see",
                    Some(May::Use) => "use",
                },
                ask,
                asks: own.asks(),
                usable: device.usable(),
                thermometer: state.temperature().is_some(),
                now: state.describe(),
                id: device.id,
                name: device.name,
                room: device.area,
            }
        })
        .collect()
}

/// Connects the Home Assistant at `address`. An empty `token` keeps the
/// saved one, but only for the address it was saved for. Saved once Home
/// Assistant took it.
pub async fn connect(paths: &Paths, address: &str, token: &str) -> Result<Page, String> {
    let mut home = Home::load(&paths.home)?;
    let url = check_address(address)?;
    let token = match token.trim() {
        "" if url == home.url => keys::lookup_in(&paths.home, TOKEN_ENV),
        "" => None,
        typed => Some(typed.to_string()),
    }
    .ok_or("Paste a long-lived access token from your Home Assistant profile")?;
    Client::open(&url, &token).await?.about().await?;
    keys::save(&paths.home, TOKEN_ENV, &token).map_err(|e| e.to_string())?;
    if home.url != url {
        // Another Home Assistant has other devices.
        home = Home {
            url,
            ..Home::default()
        };
    }
    home.save(&paths.home)?;
    page(paths).await
}

/// Held while the saved home is changed, so quick clicks do not undo each
/// other.
static CHANGING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn change(paths: &Paths, change: impl FnOnce(&mut Home)) -> Result<(), String> {
    let _held = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    let mut home = Home::load(&paths.home)?;
    change(&mut home);
    home.save(&paths.home)
}

/// Sets what the bot may do with one device: `off`, `see` or `use`.
pub async fn pick(paths: &Paths, id: &str, may: &str, ask: bool) -> Result<(), String> {
    let may = match may {
        "off" => return change(paths, |home| home.devices.retain(|d| d.id != id)),
        "see" => May::See,
        "use" => May::Use,
        _ => return Err("pick off, see or use".to_string()),
    };
    let home = Home::load(&paths.home)?;
    let mut device = match home.device(id) {
        Some(device) => device.clone(),
        None => Client::saved(&paths.home, &home)
            .await?
            .devices()
            .await?
            .into_iter()
            .map(|(device, _)| device)
            .find(|d| d.id == id)
            .ok_or("Home Assistant does not know that device")?,
    };
    device.may = may;
    device.ask = ask && may == May::Use;
    change(paths, |home| {
        match home.devices.iter_mut().find(|d| d.id == id) {
            Some(old) => *old = device,
            None => home.devices.push(device),
        }
    })
}

/// Sets what the pet reacts to.
pub fn react(paths: &Paths, reacts: Reacts) -> Result<(), String> {
    if !reacts.cold.is_empty() && reacts.cold_below.is_none() {
        return Err("Say how cold is cold".to_string());
    }
    change(paths, |home| home.reacts = reacts)
}

/// Forgets the address, the devices and the token.
pub fn forget(paths: &Paths) -> Result<(), String> {
    match std::fs::remove_file(paths.home.join(FILE)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
        _ => {}
    }
    keys::remove(&paths.home, TOKEN_ENV)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn bell(state: &str, changed: &str) -> State {
        State {
            id: "binary_sensor.bell".into(),
            state: state.into(),
            changed: changed.into(),
            ..State::default()
        }
    }

    #[test]
    fn a_ring_while_the_computer_slept_is_old_news() {
        let mut looks = Looks::default();
        let mut news = Vec::new();
        looks.bell(Some(&bell("off", "1")), at(0), &mut news);
        looks.bell(Some(&bell("on", "2")), at(3), &mut news);
        assert_eq!(news, [Noticed::Doorbell]);
        news.clear();
        looks.bell(Some(&bell("off", "3")), at(6), &mut news);
        looks.bell(Some(&bell("off", "9")), at(4000), &mut news);
        assert!(news.is_empty(), "{news:?}");
    }

    #[test]
    fn cold_is_told_once_each_way() {
        let mut looks = Looks::default();
        let mut news = Vec::new();
        for degrees in [Some(70.0), Some(60.0), Some(59.0), Some(70.0), None] {
            looks.cold(degrees, Some(62.0), &mut news);
        }
        assert_eq!(news, [Noticed::Cold(true), Noticed::Cold(false)]);
    }

    #[test]
    fn the_page_lists_rooms_and_keeps_devices_that_are_gone() {
        let device = |id: &str, area: &str| Device {
            id: id.into(),
            name: id.into(),
            area: area.into(),
            ..Device::default()
        };
        let mut lock = device("lock.front", "Hall");
        lock.may = May::Use;
        let home = Home {
            url: "http://192.168.1.20:8123".into(),
            devices: vec![lock, device("light.gone", "")],
            ..Home::default()
        };
        let found = vec![
            (device("switch.a", ""), State::default()),
            (device("lock.front", "Hall"), State::default()),
        ];
        let rows = rows(&home, found);
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["lock.front", "light.gone", "switch.a"]);
        assert_eq!(rows[0].may, "use");
        assert_eq!(rows[0].asks, ["open", "unlock"]);
        assert_eq!(rows[2].may, "off");
        assert!(rows[2].asks.is_empty());
    }

    #[tokio::test]
    async fn the_saved_token_never_goes_to_a_new_address() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        keys::save(&paths.home, TOKEN_ENV, "not-a-real-token").unwrap();
        let home = Home {
            url: check_address("http://192.168.1.20:8123").unwrap(),
            ..Home::default()
        };
        home.save(&paths.home).unwrap();
        let why = connect(&paths, "http://127.0.0.1:9", "").await.unwrap_err();
        assert!(why.contains("Paste"), "{why}");
        assert!(connect(&paths, "http://example.com", "x").await.is_err());
        forget(&paths).unwrap();
        assert_eq!(page(&paths).await.unwrap(), Page::default());
    }
}
