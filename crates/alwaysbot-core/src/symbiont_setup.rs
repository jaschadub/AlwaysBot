//! Whether Symbiont can run on this system, and what to tell people who
//! are not set up for it yet.
//!
//! Symbiont confines AlwaysBot's tools with Landlock, a Linux kernel
//! feature, so elsewhere it is not offered at all. On Linux its `symbi`
//! program has to be installed before `alwaysbot symbiont init` can make
//! the project, and hints say so.

/// Where the Symbiont setup is explained.
pub const DOCS: &str = "https://docs.alwaysbot.org/brains/#symbiont";

/// How to install `symbi`, for a hint, with where it is explained.
pub const INSTALL: &str =
    "install Symbiont 3.0.1 or newer (for example `cargo install symbi`; see \
     https://docs.alwaysbot.org/brains/#symbiont)";

/// Why Symbiont is not offered here, as a sentence without its full stop.
pub const UNAVAILABLE: &str = "Symbiont, which runs the bot's tools under permissions you \
     control, is not available on this system yet: it confines the tools with Landlock, which \
     only Linux has";

/// What to use instead of Symbiont where it is not available.
pub const INSTEAD: &str = "Use a model on this computer (Ollama), an API key or a coding agent \
     instead (`alwaysbot brain`).";

/// Whether Symbiont can run on this system.
pub fn supported() -> bool {
    cfg!(target_os = "linux")
}

/// Whether Symbiont's `symbi` program is on `PATH`.
pub fn installed() -> bool {
    crate::autostart::on_path("symbi").is_some()
}

/// Where someone stands on the way to a Symbiont project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readiness {
    /// Not on this system.
    Unavailable,
    /// Supported, but `symbi` is not installed.
    NotInstalled,
    /// `symbi` is installed; `alwaysbot symbiont init` makes the project.
    Installed,
}

impl Readiness {
    /// For this system and this `PATH`.
    pub fn here() -> Self {
        Self::of(supported(), installed())
    }

    pub fn of(supported: bool, installed: bool) -> Self {
        match (supported, installed) {
            (false, _) => Self::Unavailable,
            (true, false) => Self::NotInstalled,
            (true, true) => Self::Installed,
        }
    }

    /// How to get to a Symbiont project from here, as a clause such as
    /// "run `alwaysbot symbiont init`", or `None` where Symbiont is not
    /// available.
    pub fn steps(self) -> Option<String> {
        match self {
            Self::Unavailable => None,
            Self::NotInstalled => Some(format!("{INSTALL}, then run `alwaysbot symbiont init`")),
            Self::Installed => Some("run `alwaysbot symbiont init`".to_string()),
        }
    }

    /// The error for something that needs a Symbiont project when there is
    /// none: `what` says why it is needed, such as "web lookups run as
    /// Symbiont tools".
    pub fn no_project(self, what: &str) -> String {
        match self.steps() {
            None => format!("{what}, and {UNAVAILABLE}. {INSTEAD}"),
            Some(steps) => {
                format!("{what}, and there is no Symbiont project yet. To make one, {steps}")
            }
        }
    }

    /// How to switch to the Symbiont brain, as a clause, or `None` where it
    /// is not available.
    pub fn switch(self) -> Option<String> {
        match self {
            Self::Unavailable => None,
            Self::NotInstalled => Some(format!(
                "{INSTALL}, then run `alwaysbot brain set symbiont` and `alwaysbot symbiont init`"
            )),
            Self::Installed => Some(
                "run `alwaysbot brain set symbiont`, then `alwaysbot symbiont init`".to_string(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_follow_where_someone_stands() {
        let unavailable = Readiness::of(false, true);
        assert_eq!(unavailable, Readiness::Unavailable);
        assert_eq!(unavailable.steps(), None);
        assert_eq!(unavailable.switch(), None);
        let said = unavailable.no_project("web lookups run as Symbiont tools");
        assert!(said.contains("not available on this system"), "{said}");
        assert!(!said.contains("symbiont init"), "{said}");

        let missing = Readiness::of(true, false);
        let said = missing.no_project("web lookups run as Symbiont tools");
        assert!(said.contains("cargo install symbi"), "{said}");
        assert!(said.contains("alwaysbot symbiont init"), "{said}");
        assert!(said.contains(DOCS), "{said}");
        assert!(missing.switch().unwrap().contains("cargo install symbi"));

        let ready = Readiness::of(true, true);
        let said = ready.no_project("web lookups run as Symbiont tools");
        assert!(
            said.ends_with("To make one, run `alwaysbot symbiont init`"),
            "{said}"
        );
        assert!(!said.contains("cargo install"), "{said}");
        assert!(ready.switch().unwrap().contains("brain set symbiont"));
    }

    #[test]
    fn the_install_hint_links_the_docs() {
        assert!(INSTALL.contains(DOCS));
    }

    #[test]
    fn only_linux_has_it() {
        assert_eq!(supported(), cfg!(target_os = "linux"));
        if !supported() {
            assert_eq!(Readiness::here(), Readiness::Unavailable);
        }
    }
}
