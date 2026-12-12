//! Which build of AlwaysBot this is.
//!
//! The version alone cannot tell two builds apart when one is published
//! again under the same version, so every build also carries the commit it
//! was built from and when it was built (set by `build.rs`).

use chrono::{DateTime, Utc};

/// The version in Cargo.toml.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The first ten hex digits of the commit, or empty when it is not known
/// (built outside a git checkout).
pub const COMMIT: &str = env!("ALWAYSBOT_COMMIT");
/// When this build was made, as RFC 3339 in UTC.
pub const BUILT: &str = env!("ALWAYSBOT_BUILT");

/// When this build was made.
pub fn built() -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(BUILT)
        .ok()
        .map(|time| time.with_timezone(&Utc))
}

/// The build without the version: "commit 1a2b3c4d5e, built 2026-12-11
/// 21:14 UTC".
pub const ID: &str = env!("ALWAYSBOT_BUILD_ID");

/// The version and the build: "0.4.0-beta.2 (commit 1a2b3c4d5e, built
/// 2026-12-11 21:14 UTC)", for `--version`, bug reports and backups.
pub const LONG_VERSION: &str = concat!(
    env!("CARGO_PKG_VERSION"),
    " (",
    env!("ALWAYSBOT_BUILD_ID"),
    ")"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_is_known() {
        assert!(built().is_some(), "{BUILT}");
        assert!(COMMIT.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(LONG_VERSION.starts_with(VERSION));
        assert!(LONG_VERSION.contains("built 20"));
        assert!(LONG_VERSION.contains(ID));
        assert!(ID.ends_with(" UTC"), "{ID}");
    }
}
