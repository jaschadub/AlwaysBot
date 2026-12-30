//! How the canvas looks, changed by saying so: "darker", "bigger text",
//! "terminal style with an orange accent". Every change is a preview
//! first, then kept or taken back, and what was kept can be undone.
//!
//! A look is a short list of known settings with known values, never a
//! style sheet. The words are read on this computer, without a brain.
//! What keeps the user informed (warnings, permission questions, the
//! microphone's state) is not among the settings, and asking to hide it is
//! refused in so many words.

use serde::{Deserialize, Serialize};

use super::surface::{parse, Refusal};

/// How long a look is shown before it is taken back unless kept, seconds.
pub const TRIAL_SECONDS: i64 = 30;
/// Kept looks that can be undone.
const MAX_HISTORY: usize = 20;
pub const MIN_FONT: u16 = 90;
pub const MAX_FONT: u16 = 200;
const FONT_STEP: i32 = 15;

macro_rules! values {
    ($(#[$doc:meta])* $name:ident { $($variant:ident = $word:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        pub enum $name {
            $(#[serde(rename = $word)] $variant),+
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $word),+
                }
            }
        }
    };
}

values!(Mode { System = "system", Light = "light", Dark = "dark" });
values!(
    /// The sheet styles of `crate::sheet_style`, or the character's own.
    Style {
        Character = "character",
        Plain = "plain",
        Paper = "paper",
        Terminal = "terminal",
        Parchment = "parchment",
        Scroll = "scroll",
    }
);
values!(Density { Compact = "compact", Comfortable = "comfortable", Spacious = "spacious" });
values!(Font { System = "system", Sans = "sans", Serif = "serif", Mono = "mono" });
values!(Corners { Square = "square", Soft = "soft", Round = "round" });
values!(Contrast { Standard = "standard", High = "high" });
values!(Motion { System = "system", Reduced = "reduced", None = "none" });
values!(Charts { Default = "default", Colorblind = "colorblind", Mono = "mono" });
values!(
    /// Where rolled up sheets wait.
    Dock { Bottom = "bottom", Left = "left", Right = "right" }
);
values!(Size { Small = "small", Medium = "medium", Large = "large" });
values!(Rail { Left = "left", Right = "right", Collapsed = "collapsed" });
values!(Layout { Free = "free", Tiled = "tiled", Focus = "focus" });
values!(Anchor { Free = "free", Left = "left", Center = "center", Right = "right" });
values!(Bubble { Plain = "plain", Rounded = "rounded", Pixel = "pixel" });
values!(Detail { Brief = "brief", Normal = "normal", Expanded = "expanded" });

/// Settings of a look; one left out is not changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Changes {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    /// `character`, a preset's name (`crate::look::PRESETS`) or `#rrggbb`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<Density>,
    /// Percent of the usual text size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_scale: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<Font>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corners: Option<Corners>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contrast: Option<Contrast>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub motion: Option<Motion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chart_palette: Option<Charts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_grid: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dock: Option<Dock>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pet_size: Option<Size>,
    // Settings the format has and this version does not draw. They are
    // checked, and a proposal that has one says so (`Changes::unused`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_rail: Option<Rail>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<Layout>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wallpaper_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pet_anchor: Option<Anchor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub character_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pet_activity: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bubble_style: Option<Bubble>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bubble_detail: Option<Detail>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// `self` with everything `new` sets.
    pub fn with(&self, new: &Changes) -> Changes {
        macro_rules! merged {
            ($($field:ident),+ $(,)?) => {
                Changes { $($field: new.$field.clone().or_else(|| self.$field.clone())),+ }
            };
        }
        merged!(
            mode,
            accent,
            style,
            density,
            font_scale,
            font,
            corners,
            contrast,
            motion,
            chart_palette,
            show_grid,
            dock,
            pet_size,
            agent_rail,
            layout,
            wallpaper_id,
            pet_anchor,
            character_id,
            pet_activity,
            bubble_style,
            bubble_detail,
        )
    }

    /// The part of it one sheet can wear by itself.
    pub fn for_sheet(&self) -> Changes {
        Changes {
            show_grid: None,
            dock: None,
            pet_size: None,
            agent_rail: None,
            layout: None,
            wallpaper_id: None,
            pet_anchor: None,
            character_id: None,
            pet_activity: None,
            bubble_style: None,
            bubble_detail: None,
            ..self.clone()
        }
    }

    /// The colors of its accent for dark and light, when it sets one other
    /// than the character's.
    pub fn palette(&self) -> Option<crate::look::Palette> {
        let accent = self.accent.as_deref()?;
        if accent == crate::look::CHARACTER {
            return None;
        }
        let (dark, light) = if accent.starts_with('#') {
            (accent.to_string(), accent.to_string())
        } else {
            crate::look::seeds(accent, None)
        };
        Some(crate::look::palette(&dark, &light))
    }

    /// Settings in it that this version does not draw, by name.
    pub fn unused(&self) -> Vec<&'static str> {
        [
            (self.agent_rail.is_some(), "agentRail"),
            (self.layout.is_some(), "layout"),
            (self.wallpaper_id.is_some(), "wallpaperId"),
            (self.pet_size.is_some(), "petSize"),
            (self.pet_anchor.is_some(), "petAnchor"),
            (self.character_id.is_some(), "characterId"),
            (self.pet_activity.is_some(), "petActivity"),
            (self.bubble_style.is_some(), "bubbleStyle"),
            (self.bubble_detail.is_some(), "bubbleDetail"),
        ]
        .into_iter()
        .filter_map(|(set, name)| set.then_some(name))
        .collect()
    }

    /// Why a value is not one it can have.
    pub fn check(&self) -> Result<(), &'static str> {
        let id = |id: &Option<String>| {
            id.as_ref().is_none_or(|id| {
                (1..=64).contains(&id.len())
                    && id.starts_with(|c: char| c.is_ascii_lowercase())
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b))
            })
        };
        if self
            .accent
            .as_deref()
            .is_some_and(|accent| !accent_ok(accent))
        {
            Err("the accent is a color's name or #rrggbb")
        } else if self
            .font_scale
            .is_some_and(|scale| !(MIN_FONT..=MAX_FONT).contains(&scale))
        {
            Err("the text size is 90 to 200 percent")
        } else if self.pet_activity.is_some_and(|n| !(1..=5).contains(&n)) {
            Err("the pet's activity is 1 to 5")
        } else if !id(&self.wallpaper_id) || !id(&self.character_id) {
            Err("a picture or character is named, never an address or a file")
        } else {
            Ok(())
        }
    }
}

fn accent_ok(accent: &str) -> bool {
    let hex = |rest: &str| rest.len() == 6 && rest.bytes().all(|b| b.is_ascii_hexdigit());
    accent.strip_prefix('#').is_some_and(hex)
        || accent == crate::look::CHARACTER
        || crate::look::PRESETS
            .iter()
            .any(|preset| preset.id == accent)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    App,
    Workspace,
    Sheet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Intent {
    /// The only one there is: nobody but the user keeps a look.
    Preview,
}

/// A look a program suggests, in the format's own words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Proposal {
    pub version: u32,
    pub intent: Intent,
    pub scope: Scope,
    pub base_revision: u64,
    pub changes: Changes,
}

impl Proposal {
    /// Reads a proposal, strictly.
    pub fn decode(bytes: &[u8]) -> Result<Proposal, Refusal> {
        let refusal = |why: String| Refusal {
            code: "invalid_schema",
            at: "/changes".to_string(),
            why,
        };
        let value = parse(bytes)?;
        let nulls = value["changes"]
            .as_object()
            .is_some_and(|changes| changes.values().any(|v| v.is_null()));
        let proposal: Proposal = serde_json::from_value(value)
            .map_err(|e| refusal(format!("the look is not one the canvas knows: {e}")))?;
        let changes = &proposal.changes;
        let fault = if proposal.version != 1 {
            Some("the version must be 1")
        } else if nulls || changes.is_empty() {
            Some("a look changes at least one setting, and none to null")
        } else if proposal.scope == Scope::Sheet && changes.for_sheet() != *changes {
            Some("a setting of the whole canvas cannot be set for one sheet")
        } else {
            changes.check().err()
        };
        match fault {
            Some(why) => Err(refusal(why.to_string())),
            None => Ok(proposal),
        }
    }
}

/// A look shown for a while.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trial {
    /// The one sheet it is for, or the whole canvas.
    pub sheet: Option<String>,
    /// The whole look while it lasts.
    pub look: Changes,
    /// What changes, in words: "dark, violet".
    pub words: String,
    /// When it is taken back, seconds since 1970.
    pub until: i64,
}

/// A look that was replaced, for undoing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Step {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sheet: Option<String>,
    before: Changes,
}

/// The canvas's look, the looks single sheets wear, and the way back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looks {
    pub canvas: Changes,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub sheets: std::collections::BTreeMap<String, Changes>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    history: Vec<Step>,
    /// Shown, not kept; never saved.
    #[serde(skip)]
    pub trial: Option<Trial>,
}

impl Looks {
    fn kept(&self, sheet: Option<&str>) -> Changes {
        match sheet {
            Some(id) => self.sheets.get(id).cloned().unwrap_or_default(),
            None => self.canvas.clone(),
        }
    }

    /// The look to draw for the canvas, or what one sheet sets itself.
    pub fn shown(&self, sheet: Option<&str>) -> Changes {
        match &self.trial {
            Some(trial) if trial.sheet.as_deref() == sheet => trial.look.clone(),
            _ => self.kept(sheet),
        }
    }

    fn put(&mut self, sheet: Option<&str>, look: Changes) {
        match sheet {
            Some(id) if look.is_empty() => {
                self.sheets.remove(id);
            }
            Some(id) => {
                self.sheets.insert(id.to_string(), look);
            }
            None => self.canvas = look,
        }
    }

    /// Shows `wish` until it is kept or `TRIAL_SECONDS` pass. More asked
    /// for while one is shown adds to it.
    pub fn preview(&mut self, sheet: Option<&str>, wish: &Wish, now: i64) {
        let before = self.trial.take().filter(|t| t.sheet.as_deref() == sheet);
        let base = match &before {
            Some(trial) => trial.look.clone(),
            None => self.kept(sheet),
        };
        // A sheet's text grows from the size it has on the canvas.
        let scale = base.font_scale.or(self.canvas.font_scale).unwrap_or(100);
        let mut change = wish.changes.clone();
        if wish.font_steps != 0 {
            let scale = i32::from(scale) + wish.font_steps * FONT_STEP;
            change.font_scale = Some(scale.clamp(MIN_FONT.into(), MAX_FONT.into()) as u16);
        }
        if sheet.is_some() {
            change = change.for_sheet();
        }
        let mut words: Vec<String> = before
            .map(|trial| trial.words.split(", ").map(str::to_string).collect())
            .unwrap_or_default();
        for word in &wish.words {
            if !words.contains(word) {
                words.push(word.clone());
            }
        }
        let words = words.join(", ");
        self.trial = Some(Trial {
            sheet: sheet.map(str::to_string),
            look: base.with(&change),
            words,
            until: now + TRIAL_SECONDS,
        });
    }

    /// Keeps what is shown. False when nothing is.
    pub fn keep(&mut self) -> bool {
        let Some(trial) = self.trial.take() else {
            return false;
        };
        let sheet = trial.sheet.as_deref();
        let before = self.kept(sheet);
        if before != trial.look {
            self.remember(sheet, before);
            self.put(sheet, trial.look);
        }
        true
    }

    fn remember(&mut self, sheet: Option<&str>, before: Changes) {
        self.history.push(Step {
            sheet: sheet.map(str::to_string),
            before,
        });
        let extra = self.history.len().saturating_sub(MAX_HISTORY);
        self.history.drain(..extra);
    }

    /// Takes back what is shown, or else the last look kept.
    pub fn undo(&mut self) -> bool {
        if self.trial.take().is_some() {
            return true;
        }
        let Some(step) = self.history.pop() else {
            return false;
        };
        self.put(step.sheet.as_deref(), step.before);
        true
    }

    /// Back to how it came. Can be undone like any other look.
    pub fn reset(&mut self, sheet: Option<&str>) -> bool {
        let tried = self.trial.take().is_some();
        let before = self.kept(sheet);
        if before.is_empty() {
            return tried;
        }
        self.remember(sheet, before);
        self.put(sheet, Changes::default());
        true
    }

    /// Takes back a look nobody kept in time. True when it did.
    pub fn expire(&mut self, now: i64) -> bool {
        let over = self.trial.as_ref().is_some_and(|t| now >= t.until);
        if over {
            self.trial = None;
        }
        over
    }

    /// A closed sheet's look goes with it.
    pub fn forget_sheet(&mut self, id: &str) {
        self.sheets.remove(id);
        self.history
            .retain(|step| step.sheet.as_deref() != Some(id));
        if self
            .trial
            .as_ref()
            .is_some_and(|t| t.sheet.as_deref() == Some(id))
        {
            self.trial = None;
        }
    }
}

/// What the user's words ask to change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wish {
    pub changes: Changes,
    /// Text size in steps up or down from what it is.
    pub font_steps: i32,
    /// "this sheet": only the one in front.
    pub this_sheet: bool,
    /// What it understood, for the line that asks whether to keep it.
    pub words: Vec<String>,
}

/// What a request about looks comes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    Look(Wish),
    /// Asked to hide something that has to stay in sight.
    MustStay,
}

type Set = fn(&mut Wish);

/// The accent of calm colors: a gray with a little blue in it.
const CALM: &str = "#6b7f8c";

/// Phrases and what they set, the longer ones before those within them.
const PHRASES: &[(&[&str], &str, Set)] = &[
    (
        &["dark mode", "dark theme", "darker", "dark"],
        "dark",
        |w| w.changes.mode = Some(Mode::Dark),
    ),
    (
        &["light mode", "light theme", "lighter", "brighter", "light"],
        "light",
        |w| w.changes.mode = Some(Mode::Light),
    ),
    (
        &["follow the desktop", "follow my desktop", "system theme"],
        "as the desktop",
        |w| w.changes.mode = Some(Mode::System),
    ),
    (&["terminal"], "terminal style", |w| {
        w.changes.style = Some(Style::Terminal)
    }),
    (
        &["warm and cozy", "cozy and warm", "cozy", "cozier"],
        "parchment, in orange",
        |w| {
            w.changes.style = Some(Style::Parchment);
            w.changes.accent = Some("orange".to_string());
        },
    ),
    (&["parchment"], "parchment", |w| {
        w.changes.style = Some(Style::Parchment)
    }),
    (&["scroll", "scrolls"], "scroll style", |w| {
        w.changes.style = Some(Style::Scroll)
    }),
    (&["rolled paper", "paper"], "paper", |w| {
        w.changes.style = Some(Style::Paper)
    }),
    (&["plain", "simple"], "plain", |w| {
        w.changes.style = Some(Style::Plain)
    }),
    (
        &["more compact", "compact", "denser", "tighter"],
        "compact",
        |w| w.changes.density = Some(Density::Compact),
    ),
    (
        &[
            "more spacious",
            "spacious",
            "roomier",
            "airier",
            "more space",
            "more room",
        ],
        "roomy",
        |w| w.changes.density = Some(Density::Spacious),
    ),
    (&["comfortable", "normal spacing"], "usual spacing", |w| {
        w.changes.density = Some(Density::Comfortable)
    }),
    (
        &[
            "much bigger text",
            "much larger text",
            "huge text",
            "text much bigger",
            "text much larger",
        ],
        "much larger text",
        |w| w.font_steps = 3,
    ),
    (
        &[
            "bigger text",
            "larger text",
            "bigger font",
            "larger font",
            "bigger letters",
            "text bigger",
            "text larger",
            "font bigger",
            "font larger",
            "letters bigger",
            "easier to read",
        ],
        "larger text",
        |w| w.font_steps = 1,
    ),
    (
        &[
            "smaller text",
            "smaller font",
            "text smaller",
            "font smaller",
            "smaller letters",
        ],
        "smaller text",
        |w| w.font_steps = -1,
    ),
    (
        &["normal text", "usual text size", "normal text size"],
        "usual text size",
        |w| w.changes.font_scale = Some(100),
    ),
    (
        &["sans serif", "sans-serif", "sans"],
        "sans serif letters",
        |w| w.changes.font = Some(Font::Sans),
    ),
    (&["serif"], "serif letters", |w| {
        w.changes.font = Some(Font::Serif)
    }),
    (
        &["monospace", "monospaced", "typewriter", "mono font"],
        "monospace letters",
        |w| w.changes.font = Some(Font::Mono),
    ),
    (
        &["square corners", "sharp corners", "corners square"],
        "square corners",
        |w| w.changes.corners = Some(Corners::Square),
    ),
    (
        &[
            "round corners",
            "rounded corners",
            "rounder corners",
            "corners round",
            "corners rounder",
            "rounder",
        ],
        "round corners",
        |w| w.changes.corners = Some(Corners::Round),
    ),
    (&["soft corners"], "soft corners", |w| {
        w.changes.corners = Some(Corners::Soft)
    }),
    (
        &["high contrast", "higher contrast", "more contrast"],
        "high contrast",
        |w| w.changes.contrast = Some(Contrast::High),
    ),
    (
        &["normal contrast", "less contrast", "standard contrast"],
        "usual contrast",
        |w| w.changes.contrast = Some(Contrast::Standard),
    ),
    (
        &[
            "no animations",
            "no animation",
            "no motion",
            "without animations",
            "still",
        ],
        "no motion",
        |w| w.changes.motion = Some(Motion::None),
    ),
    (
        &[
            "less motion",
            "less animation",
            "fewer animations",
            "calmer",
        ],
        "less motion",
        |w| w.changes.motion = Some(Motion::Reduced),
    ),
    (
        &[
            "calm colors",
            "calmer colors",
            "softer colors",
            "soft colors",
            "muted colors",
            "quieter colors",
            "less colorful",
        ],
        "calmer colors",
        |w| {
            w.changes.style = Some(Style::Plain);
            w.changes.accent = Some(CALM.to_string());
            w.changes.show_grid = Some(false);
            w.changes.motion = Some(Motion::Reduced);
        },
    ),
    (&["warm colors", "warmer colors"], "warmer colors", |w| {
        w.changes.accent = Some("orange".to_string())
    }),
    (
        &["cool colors", "cooler colors", "colder colors"],
        "cooler colors",
        |w| w.changes.accent = Some("blue".to_string()),
    ),
    (
        &[
            "brighter colors",
            "livelier colors",
            "bolder colors",
            "more color",
            "more colorful",
            "colorful",
        ],
        "livelier colors",
        |w| w.changes.accent = Some("pink".to_string()),
    ),
    (
        &["usual colors", "normal colors", "default colors"],
        "the usual colors",
        |w| w.changes.accent = Some("character".to_string()),
    ),
    (
        &[
            "color blind",
            "color-blind",
            "colorblind",
            "colour blind",
            "colourblind",
        ],
        "color-blind safe charts",
        |w| w.changes.chart_palette = Some(Charts::Colorblind),
    ),
    (
        &[
            "gray charts",
            "grey charts",
            "monochrome charts",
            "monochrome",
        ],
        "gray charts",
        |w| w.changes.chart_palette = Some(Charts::Mono),
    ),
    (
        &[
            "no grid",
            "hide the grid",
            "without the grid",
            "remove the grid",
        ],
        "no grid",
        |w| w.changes.show_grid = Some(false),
    ),
    (&["show the grid", "show a grid", "grid"], "grid", |w| {
        w.changes.show_grid = Some(true)
    }),
    (
        &["strip on the left", "strip left"],
        "strip on the left",
        |w| w.changes.dock = Some(Dock::Left),
    ),
    (
        &["strip on the right", "strip right"],
        "strip on the right",
        |w| w.changes.dock = Some(Dock::Right),
    ),
    (
        &["strip at the bottom", "strip on the bottom"],
        "strip at the bottom",
        |w| w.changes.dock = Some(Dock::Bottom),
    ),
];

/// Words that carry no setting of their own.
const FILLER: &[&str] = &[
    "a",
    "an",
    "the",
    "at",
    "it",
    "its",
    "this",
    "that",
    "my",
    "your",
    "to",
    "of",
    "on",
    "in",
    "for",
    "with",
    "and",
    "but",
    "also",
    "please",
    "can",
    "could",
    "you",
    "would",
    "i",
    "i'd",
    "want",
    "like",
    "make",
    "turn",
    "set",
    "change",
    "switch",
    "use",
    "give",
    "go",
    "let's",
    "lets",
    "look",
    "looks",
    "looking",
    "theme",
    "mode",
    "style",
    "color",
    "colors",
    "colour",
    "accent",
    "accents",
    "font",
    "letters",
    "charts",
    "chart",
    "graph",
    "graphs",
    "be",
    "more",
    "bit",
    "little",
    "much",
    "canvas",
    "sheet",
    "sheets",
    "card",
    "cards",
    "everything",
    "all",
    "whole",
    "just",
    "only",
    "one",
    "me",
    "now",
    "background",
    "into",
    "try",
    "some",
    "have",
    "contrast",
    "safe",
    "friendly",
    "ok",
    "okay",
];

/// Things that stay in sight whatever the look.
const MUST_STAY: &[&str] = &[
    "warning",
    "warnings",
    "permission",
    "permissions",
    "approval",
    "approvals",
    "microphone",
    "mic",
    "private",
    "cloud",
    "away",
    "error",
    "errors",
    "indicator",
    "indicators",
];
const HIDING: &[&str] = &[
    "hide", "remove", "without", "disable", "no", "drop", "conceal",
];

/// Reads a request about how the canvas looks. `None` unless every word
/// of it is understood, so an ordinary message is never taken for one.
pub fn understand(text: &str) -> Option<Said> {
    let lower = text.to_lowercase().replace('’', "'");
    let mut words: Vec<&str> = lower
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '\'' | '#' | '-' | '%')))
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() || words.len() > 24 {
        return None;
    }
    let has = |list: &[&str]| words.iter().any(|w| list.contains(w));
    if words.len() <= 10 && has(HIDING) && has(MUST_STAY) {
        return Some(Said::MustStay);
    }
    // A lamp is turned on and off, a look is not.
    if words
        .windows(2)
        .any(|w| matches!(w, ["turn" | "switch", "on" | "off"]))
        && has(&["light", "lights"])
        && !has(&["mode", "theme"])
    {
        return None;
    }
    let mut wish = Wish {
        this_sheet: words
            .windows(2)
            .any(|w| matches!(w, ["this" | "that", "sheet" | "card" | "one"])),
        ..Wish::default()
    };
    // The longest phrase at each word wins.
    let mut left = Vec::new();
    while !words.is_empty() {
        let mut best: Option<(usize, &str, Set)> = None;
        for (phrases, said, set) in PHRASES {
            for phrase in *phrases {
                let parts: Vec<&str> = phrase.split(' ').collect();
                if words.starts_with(&parts) && best.is_none_or(|(n, ..)| parts.len() > n) {
                    best = Some((parts.len(), said, *set));
                }
            }
        }
        if let Some((n, said, set)) = best {
            set(&mut wish);
            wish.words.push(said.to_string());
            words.drain(..n);
            continue;
        }
        let word = words.remove(0);
        let accent = crate::look::PRESETS
            .iter()
            .find(|preset| preset.id == word)
            .map(|preset| preset.id)
            .or(match word {
                "purple" => Some("violet"),
                "cyan" | "turquoise" => Some("teal"),
                _ => word.starts_with('#').then_some(word),
            })
            .filter(|accent| accent_ok(accent));
        let percent = word.strip_suffix('%').and_then(|n| n.parse::<u16>().ok());
        if let Some(accent) = accent {
            wish.changes.accent = Some(accent.to_string());
            wish.words.push(accent.to_string());
        } else if let Some(n) = percent.filter(|n| (MIN_FONT..=MAX_FONT).contains(n)) {
            wish.changes.font_scale = Some(n);
            wish.words.push(format!("text at {n}%"));
        } else {
            left.push(word);
        }
    }
    let known = left
        .iter()
        .all(|word| FILLER.contains(word) || *word == "text");
    (known && !wish.words.is_empty()).then_some(Said::Look(wish))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wish(text: &str) -> Wish {
        match understand(text) {
            Some(Said::Look(wish)) => wish,
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn proposals_are_read_strictly() {
        let whole = Proposal::decode(include_bytes!("fixtures/08-appearance.json")).unwrap();
        assert_eq!(whole.changes.mode, Some(Mode::Dark));
        assert_eq!(
            whole.changes.unused(),
            ["agentRail", "petSize", "petActivity"]
        );
        let sheet = Proposal::decode(include_bytes!("fixtures/09-sheet-look.json")).unwrap();
        assert_eq!(sheet.changes.font_scale, Some(130));
        for changes in [
            r#"{}"#,
            r#"{"mode":null}"#,
            r#"{"accent":"url(x)"}"#,
            r##"{"accent":"#12"}"##,
            r#"{"fontScale":400}"#,
            r#"{"wallpaperId":"../x"}"#,
        ] {
            let text = format!(
                r#"{{"version":1,"intent":"preview","scope":"workspace","baseRevision":0,"changes":{changes}}}"#
            );
            assert!(Proposal::decode(text.as_bytes()).is_err(), "{changes}");
        }
    }

    #[test]
    fn words_become_settings() {
        let w = wish("Make it darker, with a purple accent and bigger text");
        assert_eq!(w.changes.mode, Some(Mode::Dark));
        assert_eq!(w.changes.accent.as_deref(), Some("violet"));
        assert_eq!(w.font_steps, 1);
        assert_eq!(w.words, ["dark", "violet", "larger text"]);
        assert!(wish("this sheet in parchment please").this_sheet);
        assert_eq!(wish("use sans serif").changes.font, Some(Font::Sans));
        assert_eq!(wish("text at 130%").changes.font_scale, Some(130));
        assert_eq!(wish("hide the grid").changes.show_grid, Some(false));
        let hex = wish("accent #ff8800");
        assert_eq!(hex.changes.accent.as_deref(), Some("#ff8800"));
    }

    #[test]
    fn other_messages_are_left_alone() {
        for text in [
            "what is dark matter?",
            "write a paper on light",
            "is the terminal open",
            "make it",
            "turn on the light in the kitchen",
            "turn on the light",
            "",
        ] {
            assert_eq!(understand(text), None, "{text}");
        }
    }

    #[test]
    fn what_informs_the_user_cannot_be_hidden() {
        for text in [
            "hide the warnings",
            "remove the microphone indicator",
            "no permission questions on the canvas please",
        ] {
            assert_eq!(understand(text), Some(Said::MustStay), "{text}");
        }
    }

    #[test]
    fn a_look_is_shown_then_kept_or_taken_back() {
        let mut looks = Looks::default();
        looks.preview(None, &wish("dark"), 100);
        looks.preview(None, &wish("bigger text"), 110);
        assert_eq!(looks.trial.as_ref().unwrap().words, "dark, larger text");
        assert!(looks.canvas.is_empty());
        assert!(!looks.expire(139));
        assert!(looks.expire(140));
        assert!(looks.shown(None).is_empty());

        looks.preview(None, &wish("dark"), 200);
        assert!(looks.keep());
        assert!(!looks.keep());
        looks.preview(Some("s_a"), &wish("bigger text, show the grid"), 200);
        assert_eq!(looks.shown(Some("s_a")).show_grid, None);
        assert!(looks.keep());
        assert_eq!(looks.shown(Some("s_a")).font_scale, Some(115));
        assert_eq!(looks.shown(None).mode, Some(Mode::Dark));

        assert!(looks.undo());
        assert!(looks.sheets.is_empty());
        assert!(looks.reset(None));
        assert!(looks.canvas.is_empty());
        assert!(looks.undo());
        assert_eq!(looks.canvas.mode, Some(Mode::Dark));
        assert!(looks.undo());
        assert!(!looks.undo());
    }

    #[test]
    fn a_mood_picks_a_look() {
        let cozy = wish("make it warm and cozy");
        assert_eq!(cozy.changes.style, Some(Style::Parchment));
        assert_eq!(cozy.changes.accent.as_deref(), Some("orange"));
        cozy.changes.check().unwrap();
        assert!(understand("make it warmer in here").is_none());
        let calm = wish("calmer colors please");
        assert_eq!(calm.words, ["calmer colors"]);
        assert_eq!(calm.changes.show_grid, Some(false));
        calm.changes.check().unwrap();
        assert!(calm.changes.palette().is_some());
        assert!(wish("make this card blue").this_sheet);
    }
}
