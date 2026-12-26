//! Knowing when a newer AlwaysBot is out, and checking a download of it.
//!
//! Everything here is plain logic and files: comparing versions, picking
//! the newest release from GitHub's answer, picking the file that fits how
//! AlwaysBot was installed, reading `SHA256SUMS`, and the signing identity
//! cosign checks. Asking GitHub and running cosign happen in
//! `alwaysbot_brain::update`; nothing is ever installed by AlwaysBot.

use std::cmp::Ordering;
use std::fmt;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Where releases are published.
pub const REPOSITORY: &str = "jaschadub/AlwaysBot";
/// The release list, newest first, as GitHub's API serves it.
pub const RELEASES_API: &str =
    "https://api.github.com/repos/jaschadub/AlwaysBot/releases?per_page=30";
/// Where the apt, rpm and pacman repositories are served
/// (`packaging/repository`).
pub const PACKAGES_URL: &str = "https://docs.alwaysbot.org/packages";
/// The issuer of the short-lived certificate the release workflow signs with.
pub const OIDC_ISSUER: &str = "https://token.actions.githubusercontent.com";
/// The checksums file every release carries.
pub const SUMS: &str = "SHA256SUMS";
/// The ending of each file's cosign bundle.
pub const BUNDLE_SUFFIX: &str = ".sigstore.json";
/// How long between two looks on their own.
pub const CHECK_EVERY_HOURS: i64 = 24;
/// The file in AlwaysBot's folder that holds when it last looked and the
/// newest version it saw, and nothing else.
pub const STATE_FILE: &str = "update.json";
/// This build's version.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// Which releases count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Channel {
    /// Betas and other pre-releases too.
    Beta,
    /// Only releases without a pre-release part in their version.
    Stable,
}

impl Default for Channel {
    /// A beta build looks for betas too; a stable build only for stable
    /// releases.
    fn default() -> Self {
        if CURRENT.contains('-') {
            Channel::Beta
        } else {
            Channel::Stable
        }
    }
}

impl Channel {
    pub fn as_str(self) -> &'static str {
        match self {
            Channel::Beta => "beta",
            Channel::Stable => "stable",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "beta" => Some(Channel::Beta),
            "stable" => Some(Channel::Stable),
            _ => None,
        }
    }
}

/// `[updates]` in the configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatesConfig {
    /// Look for a newer release once a day: one plain request to
    /// api.github.com that carries nothing but "AlwaysBot/<version>".
    pub check: bool,
    /// Betas too, or stable releases only.
    pub channel: Channel,
    /// Keep a download only when cosign checked its signature. Without
    /// cosign nothing is downloaded. Off: the checksum alone will do.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub require_signature: bool,
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        Self {
            check: true,
            channel: Channel::default(),
            require_signature: false,
        }
    }
}

impl UpdatesConfig {
    /// Left out of the file while it is all defaults.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// A version as `Cargo.toml` and the tags write it: `0.4.0-beta.2`, ordered
/// by the rules of Semantic Versioning (a pre-release comes before its
/// release, `beta.2` before `beta.10`, build data is ignored).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Vec<Ident>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ident {
    Number(u64),
    Text(String),
}

impl Version {
    /// Reads `1.2.3`, `1.2.3-beta.2` or `v1.2.3+build`; `None` for anything
    /// else.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix('v').unwrap_or(text);
        let text = text.split('+').next()?;
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (text, None),
        };
        let mut parts = core.split('.');
        let mut number = || -> Option<u64> {
            let part = parts.next()?;
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            part.parse().ok()
        };
        let (major, minor, patch) = (number()?, number()?, number()?);
        if parts.next().is_some() {
            return None;
        }
        let pre = match pre {
            None => Vec::new(),
            Some(pre) => pre
                .split('.')
                .map(|ident| {
                    if ident.is_empty()
                        || !ident
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    {
                        None
                    } else if ident.bytes().all(|b| b.is_ascii_digit()) {
                        ident.parse().ok().map(Ident::Number)
                    } else {
                        Some(Ident::Text(ident.to_string()))
                    }
                })
                .collect::<Option<Vec<_>>>()?,
        };
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }

    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }

    /// This build's version.
    pub fn current() -> Self {
        Self::parse(CURRENT).expect("the crate version is a version")
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        for (at, ident) in self.pre.iter().enumerate() {
            f.write_str(if at == 0 { "-" } else { "." })?;
            match ident {
                Ident::Number(n) => write!(f, "{n}")?,
                Ident::Text(text) => f.write_str(text)?,
            }
        }
        Ok(())
    }
}

impl Ord for Ident {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Ident::Number(a), Ident::Number(b)) => a.cmp(b),
            (Ident::Number(_), Ident::Text(_)) => Ordering::Less,
            (Ident::Text(_), Ident::Number(_)) => Ordering::Greater,
            (Ident::Text(a), Ident::Text(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for Ident {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// One file of a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// When the file was last uploaded, if GitHub said.
    pub updated: Option<DateTime<Utc>>,
}

/// A published release, as far as AlwaysBot needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub tag: String,
    /// The release page, with its notes.
    pub page: String,
    /// Marked as a pre-release on GitHub. Betas are not always marked, so
    /// the version decides as well.
    pub marked_prerelease: bool,
    pub assets: Vec<Asset>,
}

impl Release {
    pub fn is_prerelease(&self) -> bool {
        self.marked_prerelease || self.version.is_prerelease()
    }

    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }
}

/// The release page of a version, made without asking GitHub.
pub fn release_page(version: &Version) -> String {
    format!("https://github.com/{REPOSITORY}/releases/tag/v{version}")
}

/// Reads GitHub's list of releases (or a single release). Drafts, and
/// releases whose tag is not a version, are left out.
pub fn parse_releases(json: &serde_json::Value) -> Vec<Release> {
    let list = match json {
        serde_json::Value::Array(list) => list.iter().collect::<Vec<_>>(),
        single @ serde_json::Value::Object(_) => vec![single],
        _ => Vec::new(),
    };
    list.into_iter()
        .filter(|release| release["draft"].as_bool() != Some(true))
        .filter_map(|release| {
            let tag = release["tag_name"].as_str()?;
            let version = Version::parse(tag)?;
            let page = release["html_url"]
                .as_str()
                .filter(|url| url.starts_with(&format!("https://github.com/{REPOSITORY}/")))
                .map(str::to_string)
                .unwrap_or_else(|| release_page(&version));
            let assets = release["assets"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|asset| {
                    Some(Asset {
                        name: asset["name"].as_str()?.to_string(),
                        url: asset["browser_download_url"].as_str()?.to_string(),
                        size: asset["size"].as_u64().unwrap_or(0),
                        updated: asset["updated_at"]
                            .as_str()
                            .and_then(|time| DateTime::parse_from_rfc3339(time).ok())
                            .map(|time| time.with_timezone(&Utc)),
                    })
                })
                .collect();
            Some(Release {
                version,
                tag: tag.to_string(),
                page,
                marked_prerelease: release["prerelease"].as_bool() == Some(true),
                assets,
            })
        })
        .collect()
}

/// The newest release on `channel` that is newer than `current`, if any.
pub fn newest<'a>(
    releases: &'a [Release],
    channel: Channel,
    current: &Version,
) -> Option<&'a Release> {
    releases
        .iter()
        .filter(|release| channel == Channel::Beta || !release.is_prerelease())
        .filter(|release| release.version > *current)
        .max_by(|a, b| a.version.cmp(&b.version))
}

/// Files of a release uploaded this long after a build was made count as a
/// newer build of the same version. A release's own files are built and
/// uploaded within an hour or two of each other.
pub const REBUILD_MARGIN_HOURS: i64 = 6;

/// The release of `current` itself, when its files were uploaded well after
/// this build was made (`built`): the same version published again as a
/// newer build. A build made after the release, such as one from source,
/// never counts it as newer.
pub fn rebuilt<'a>(
    releases: &'a [Release],
    current: &Version,
    built: Option<DateTime<Utc>>,
) -> Option<&'a Release> {
    let built = built?;
    releases
        .iter()
        .filter(|release| release.version == *current)
        .find(|release| {
            release
                .assets
                .iter()
                .filter_map(|asset| asset.updated)
                .max()
                .is_some_and(|newest| newest > built + Duration::hours(REBUILD_MARGIN_HOURS))
        })
}

/// How the running AlwaysBot was installed, which decides the file to get.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Install {
    /// Started from an AppImage, at this path.
    AppImage(PathBuf),
    /// From the .deb package.
    Deb,
    /// From the .rpm package.
    Rpm,
    /// From the Arch Linux package.
    Pacman,
    /// With the Windows installer.
    Windows,
    /// Built from source, from the tarball, or not known.
    Other,
}

impl Install {
    pub fn describe(&self) -> &'static str {
        match self {
            Install::AppImage(_) => "an AppImage",
            Install::Deb => "the .deb package",
            Install::Rpm => "the .rpm package",
            Install::Pacman => "the Arch Linux package",
            Install::Windows => "the Windows installer",
            Install::Other => "something other than a package",
        }
    }
}

/// The release file that fits `install`, for this processor: never a
/// signature bundle, the checksums or the Mac app. `None` for an install
/// that is not a package (then only the release page is shown).
pub fn choose_asset<'a>(release: &'a Release, install: &Install, arch: &str) -> Option<&'a Asset> {
    let (deb_arch, rpm_arch) = match arch {
        "x86_64" => ("amd64", "x86_64"),
        "aarch64" => ("arm64", "aarch64"),
        other => (other, other),
    };
    let wanted = |name: &str| -> bool {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(BUNDLE_SUFFIX) || name == SUMS {
            return false;
        }
        match install {
            Install::AppImage(_) => {
                lower.ends_with(".appimage")
                    && (lower.contains(deb_arch) || lower.contains(rpm_arch))
            }
            Install::Deb => lower.ends_with(&format!("_{deb_arch}.deb")),
            Install::Rpm => lower.ends_with(&format!(".{rpm_arch}.rpm")),
            Install::Pacman => lower.ends_with(&format!("-{rpm_arch}.pkg.tar.zst")),
            Install::Windows => arch == "x86_64" && lower.ends_with("_x64-setup.exe"),
            Install::Other => false,
        }
    };
    release.assets.iter().find(|asset| wanted(&asset.name))
}

/// Quotes a path for a command the user copies into a shell.
pub fn shell_quote(text: &str) -> String {
    if !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-+~:=@,".contains(&b))
    {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// The command that installs a checked download, for the user to run.
/// AlwaysBot never runs it.
pub fn install_command(install: &Install, file: &Path) -> Option<String> {
    let path = file.display().to_string();
    // `apt install` needs a path, not a bare name, to take a local file.
    let local = if path.starts_with('/') || path.starts_with("./") {
        path.clone()
    } else {
        format!("./{path}")
    };
    match install {
        Install::Deb => Some(format!("sudo apt install {}", shell_quote(&local))),
        Install::Rpm => Some(format!("sudo dnf install {}", shell_quote(&local))),
        Install::Pacman => Some(format!("sudo pacman -U {}", shell_quote(&local))),
        // For PowerShell, the terminal Windows 11 opens.
        Install::Windows => Some(format!("& '{}'", path.replace('\'', "''"))),
        Install::AppImage(running) => Some(format!(
            "chmod +x {new} && mv {new} {old}",
            new = shell_quote(&path),
            old = shell_quote(&running.display().to_string())
        )),
        Install::Other => None,
    }
}

/// The package source set up on this computer for AlwaysBot, if `sources`
/// (the text of a package manager's settings) has one: `beta` or `stable`.
/// Lines turned off with `#` do not count.
pub fn package_source(sources: &str) -> Option<Channel> {
    // pacman and dnf name the channel in the address; apt names it on a
    // line of its own, or after the address in the one-line form.
    let mut found = false;
    let mut beta = false;
    for line in sources.lines().map(str::trim) {
        if line.starts_with('#') {
            continue;
        }
        let ours = line.contains(PACKAGES_URL);
        found |= ours;
        let channel_line = ours || line.to_ascii_lowercase().starts_with("suites:");
        beta |= channel_line
            && line
                .split(|c: char| c.is_whitespace() || c == '/')
                .any(|word| word == "beta");
    }
    found.then_some(if beta { Channel::Beta } else { Channel::Stable })
}

/// The command that gets `release` through the system's own updates, when
/// AlwaysBot's package source is set up and offers that release. AlwaysBot
/// never runs it.
pub fn system_update_command(
    install: &Install,
    source: Option<Channel>,
    release: &Release,
    zypper: bool,
) -> Option<&'static str> {
    if source? == Channel::Stable && release.is_prerelease() {
        return None;
    }
    match install {
        Install::Deb => Some("sudo apt update && sudo apt install --only-upgrade always-bot"),
        Install::Rpm if zypper => {
            Some("sudo zypper refresh alwaysbot && sudo zypper update always-bot")
        }
        Install::Rpm => Some("sudo dnf upgrade --refresh always-bot"),
        Install::Pacman => Some("sudo pacman -Syu"),
        Install::Windows | Install::AppImage(_) | Install::Other => None,
    }
}

/// Reads `SHA256SUMS` as `sha256sum` writes it: a lowercase digest, two
/// spaces (or a space and `*`) and the file's name. Lines that are not
/// that are skipped.
pub fn parse_sums(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim_end_matches('\r');
            let (digest, rest) = line.split_once(' ')?;
            let name = rest.strip_prefix(' ').or_else(|| rest.strip_prefix('*'))?;
            let digest = digest.to_ascii_lowercase();
            (digest.len() == 64
                && digest.bytes().all(|b| b.is_ascii_hexdigit())
                && !name.is_empty())
            .then(|| (name.to_string(), digest))
        })
        .collect()
}

/// The digest `SHA256SUMS` lists for `name`.
pub fn sum_for<'a>(sums: &'a [(String, String)], name: &str) -> Option<&'a str> {
    sums.iter()
        .find(|(listed, _)| listed == name)
        .map(|(_, digest)| digest.as_str())
}

/// The identity in the signing certificate of a release: the release
/// workflow of this repository, run for the version's tag.
pub fn certificate_identity(version: &Version) -> String {
    format!("https://github.com/{REPOSITORY}/.github/workflows/release.yml@refs/tags/v{version}")
}

/// The cosign command that checks `file` with its bundle, as arguments.
pub fn cosign_args(file: &Path, bundle: &Path, version: &Version) -> Vec<String> {
    vec![
        "verify-blob".to_string(),
        "--bundle".to_string(),
        bundle.display().to_string(),
        "--certificate-identity".to_string(),
        certificate_identity(version),
        "--certificate-oidc-issuer".to_string(),
        OIDC_ISSUER.to_string(),
        file.display().to_string(),
    ]
}

/// The cosign command that checks a file of the character store with its
/// bundle: signed by the store's own workflow on its main branch.
pub fn store_cosign_args(file: &Path, bundle: &Path) -> Vec<String> {
    vec![
        "verify-blob".to_string(),
        "--bundle".to_string(),
        bundle.display().to_string(),
        "--certificate-identity".to_string(),
        format!(
            "{}/.github/workflows/store.yml@refs/heads/main",
            crate::store::STORE_PAGE
        ),
        "--certificate-oidc-issuer".to_string(),
        OIDC_ISSUER.to_string(),
        file.display().to_string(),
    ]
}

/// The SHA-256 of a file, in lowercase hex.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// The activity log's entry for a release file the user asked to download,
/// once it passed its checks: its name (never the folder), and whether
/// cosign checked its signature too. The request went to GitHub.
pub fn download_entry(version: &Version, file: &Path, signed: bool) -> crate::activity::Entry {
    use crate::activity::{AllowedBy, Entry, Kind};
    let name = file
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let what = if signed {
        format!("downloaded version {version}; checksum and signature checked")
    } else {
        format!("downloaded version {version}; checksum checked")
    };
    Entry::new(Kind::Setup, what)
        .target(name)
        .allowed_by(AllowedBy::YouAsked)
        .reach(crate::reach::Reach::Cloud)
}

/// Where downloads go: the user's Downloads folder.
pub fn downloads_dir() -> Option<PathBuf> {
    directories::UserDirs::new().and_then(|dirs| {
        dirs.download_dir()
            .map(Path::to_path_buf)
            .or_else(|| Some(dirs.home_dir().join("Downloads")))
    })
}

/// Whether a download address is one of this repository's release files,
/// the only place AlwaysBot downloads an update from.
pub fn download_url_ok(url: &str) -> bool {
    url.starts_with(&format!(
        "https://github.com/{REPOSITORY}/releases/download/"
    )) && !url.contains("..")
}

/// Whether a redirect from a release file may be followed: GitHub's own
/// download hosts over HTTPS.
pub fn redirect_host_ok(scheme: &str, host: &str) -> bool {
    scheme == "https"
        && (host == "github.com"
            || host.ends_with(".githubusercontent.com")
            || host == "githubusercontent.com")
}

/// A file name from a release that is safe to write into a folder: no
/// path parts, no hidden files.
pub fn file_name_ok(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name.len() <= 200
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-~+".contains(c))
}

/// What is kept between looks: when the last one was, and the newest
/// version it saw. Nothing else is recorded.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateState {
    #[serde(default)]
    pub last_check: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_seen: Option<String>,
}

impl UpdateState {
    pub fn path(home: &Path) -> PathBuf {
        home.join(STATE_FILE)
    }

    /// The saved state; a missing or unreadable file counts as never looked.
    pub fn load(home: &Path) -> Self {
        std::fs::read_to_string(Self::path(home))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, home: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::private::write(&Self::path(home), text)
    }

    /// Whether a look on its own is due: never looked, a day has passed,
    /// or the clock was set back.
    pub fn due(&self, now: DateTime<Utc>) -> bool {
        match self.last_check {
            None => true,
            Some(then) => now < then || now - then >= Duration::hours(CHECK_EVERY_HOURS),
        }
    }

    /// The newest version seen, when it is newer than this build.
    pub fn waiting(&self, current: &Version) -> Option<Version> {
        self.last_seen
            .as_deref()
            .and_then(Version::parse)
            .filter(|seen| seen > current)
    }

    /// Notes a look that found `newest` (or nothing newer). Returns whether
    /// this version is news: newer than anything seen before, so the pet
    /// brings it once.
    pub fn record(&mut self, now: DateTime<Utc>, newest: Option<&Version>) -> bool {
        self.last_check = Some(now);
        let Some(newest) = newest else {
            return false;
        };
        let before = self.last_seen.as_deref().and_then(Version::parse);
        let news = before.as_ref().is_none_or(|before| newest > before);
        if news {
            self.last_seen = Some(newest.to_string());
        }
        news
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap_or_else(|| panic!("{text} is a version"))
    }

    #[test]
    fn versions_compare_by_semver_rules() {
        let ordered = [
            "0.3.9",
            "0.4.0-alpha",
            "0.4.0-alpha.1",
            "0.4.0-alpha.beta",
            "0.4.0-beta",
            "0.4.0-beta.2",
            "0.4.0-beta.10",
            "0.4.0-rc.1",
            "0.4.0",
            "0.4.1",
            "0.10.0",
            "1.0.0",
        ];
        for pair in ordered.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
        }
        assert_eq!(v("v0.4.0-beta.2"), v("0.4.0-beta.2+linux"));
        assert_eq!(v("0.4.0-beta.2").to_string(), "0.4.0-beta.2");
        for bad in [
            "",
            "1.2",
            "1.2.3.4",
            "1.x.3",
            "v",
            "1.2.3-",
            "1.2.3-a..b",
            "1.2.3-a b",
        ] {
            assert!(Version::parse(bad).is_none(), "{bad:?}");
        }
        assert!(Version::current() == v(CURRENT));
    }

    fn release(tag: &str, marked: bool) -> serde_json::Value {
        serde_json::json!({
            "tag_name": tag,
            "html_url": format!("https://github.com/jaschadub/AlwaysBot/releases/tag/{tag}"),
            "draft": false,
            "prerelease": marked,
            "assets": [
                {"name": "SHA256SUMS", "browser_download_url": "https://example/SHA256SUMS", "size": 500},
                {"name": "AlwaysBot_0.5.0_amd64.deb", "browser_download_url": "https://example/deb", "size": 9},
            ],
        })
    }

    #[test]
    fn the_newest_release_on_the_channel_wins_and_unmarked_betas_count_as_betas() {
        let json = serde_json::json!([
            release("v0.5.0-beta.1", false),
            release("v0.4.1", false),
            release("v0.4.0", false),
            release("v0.6.0-rc.1", true),
            release("nightly", false),
            {"tag_name": "v9.0.0", "draft": true, "assets": []},
        ]);
        let releases = parse_releases(&json);
        assert_eq!(releases.len(), 4, "drafts and non-versions are left out");
        let current = v("0.4.0-beta.2");
        let beta = newest(&releases, Channel::Beta, &current).unwrap();
        assert_eq!(beta.version, v("0.6.0-rc.1"));
        let stable = newest(&releases, Channel::Stable, &current).unwrap();
        assert_eq!(stable.version, v("0.4.1"));
        assert!(newest(&releases, Channel::Stable, &v("0.4.1")).is_none());
        assert_eq!(beta.asset(SUMS).unwrap().size, 500);
    }

    #[test]
    fn the_same_version_uploaded_well_after_this_build_is_a_newer_build() {
        let mut json = release("v0.4.0-beta.2", true);
        json["assets"][0]["updated_at"] = "2026-12-10T20:00:00Z".into();
        json["assets"][1]["updated_at"] = "2026-12-10T22:30:00Z".into();
        let releases = parse_releases(&json);
        let current = v("0.4.0-beta.2");
        let at = |text: &str| Some(text.parse::<DateTime<Utc>>().unwrap());
        assert_eq!(releases[0].assets[1].updated, at("2026-12-10T22:30:00Z"));
        // Built a day before the files went up: a newer build is out.
        let found = rebuilt(&releases, &current, at("2026-12-09T18:00:00Z")).unwrap();
        assert_eq!(found.version, current);
        // This build is the one that was uploaded, or was made after it.
        assert!(rebuilt(&releases, &current, at("2026-12-10T19:40:00Z")).is_none());
        assert!(rebuilt(&releases, &current, at("2026-12-11T09:00:00Z")).is_none());
        // Another version, or no build time: nothing.
        assert!(rebuilt(&releases, &v("0.4.0-beta.1"), at("2026-12-01T00:00:00Z")).is_none());
        assert!(rebuilt(&releases, &current, None).is_none());
    }

    #[test]
    fn a_release_page_outside_the_repository_is_not_trusted() {
        let mut json = release("v0.5.0", false);
        json["html_url"] = "https://evil.example/".into();
        let releases = parse_releases(&json);
        assert_eq!(
            releases[0].page,
            "https://github.com/jaschadub/AlwaysBot/releases/tag/v0.5.0"
        );
    }

    fn assets(names: &[&str]) -> Release {
        Release {
            version: v("0.5.0-beta.1"),
            tag: "v0.5.0-beta.1".to_string(),
            page: String::new(),
            marked_prerelease: false,
            assets: names
                .iter()
                .map(|name| Asset {
                    name: name.to_string(),
                    url: format!("https://example/{name}"),
                    size: 1,
                    updated: None,
                })
                .collect(),
        }
    }

    #[test]
    fn the_file_fits_how_it_was_installed() {
        let release = assets(&[
            "AlwaysBot_0.5.0-beta.1_amd64.deb.sigstore.json",
            "AlwaysBot_0.5.0-beta.1_amd64.deb",
            "AlwaysBot-0.5.0~beta.1-1.x86_64.rpm",
            "AlwaysBot-0.5.0~beta.1-1.x86_64.rpm.sigstore.json",
            "AlwaysBot_0.5.0-beta.1_amd64.AppImage",
            "AlwaysBot_0.5.0-beta.1_aarch64_EXPERIMENTAL-unsigned.dmg",
            "alwaysbot-0.5.0-beta.1-linux-x86_64.tar.gz",
            "alwaysbot-0.5.0beta.1-1-x86_64.pkg.tar.zst.sigstore.json",
            "alwaysbot-0.5.0beta.1-1-x86_64.pkg.tar.zst",
            "AlwaysBot_0.5.0-beta.1_x64-setup.exe.sigstore.json",
            "AlwaysBot_0.5.0-beta.1_x64-setup.exe",
            "SHA256SUMS",
            "SHA256SUMS.sigstore.json",
        ]);
        let name = |install: Install| {
            choose_asset(&release, &install, "x86_64").map(|asset| asset.name.clone())
        };
        assert_eq!(
            name(Install::Deb).as_deref(),
            Some("AlwaysBot_0.5.0-beta.1_amd64.deb")
        );
        assert_eq!(
            name(Install::Rpm).as_deref(),
            Some("AlwaysBot-0.5.0~beta.1-1.x86_64.rpm")
        );
        assert_eq!(
            name(Install::Pacman).as_deref(),
            Some("alwaysbot-0.5.0beta.1-1-x86_64.pkg.tar.zst")
        );
        assert_eq!(
            name(Install::AppImage("/opt/AlwaysBot.AppImage".into())).as_deref(),
            Some("AlwaysBot_0.5.0-beta.1_amd64.AppImage")
        );
        assert_eq!(
            name(Install::Windows).as_deref(),
            Some("AlwaysBot_0.5.0-beta.1_x64-setup.exe")
        );
        assert_eq!(name(Install::Other), None);
        assert_eq!(
            choose_asset(&release, &Install::Deb, "aarch64"),
            None,
            "no file for another processor"
        );
    }

    #[test]
    fn the_install_command_is_shown_never_run() {
        let file = Path::new("/home/sam/Downloads/AlwaysBot_0.5.0_amd64.deb");
        assert_eq!(
            install_command(&Install::Deb, file).unwrap(),
            "sudo apt install /home/sam/Downloads/AlwaysBot_0.5.0_amd64.deb"
        );
        assert_eq!(
            install_command(&Install::Rpm, Path::new("x.rpm")).unwrap(),
            "sudo dnf install ./x.rpm"
        );
        assert_eq!(
            install_command(&Install::Pacman, Path::new("x.pkg.tar.zst")).unwrap(),
            "sudo pacman -U ./x.pkg.tar.zst"
        );
        let appimage = Install::AppImage("/home/sam/My Apps/AlwaysBot.AppImage".into());
        assert_eq!(
            install_command(&appimage, Path::new("/tmp/new.AppImage")).unwrap(),
            "chmod +x /tmp/new.AppImage && mv /tmp/new.AppImage '/home/sam/My Apps/AlwaysBot.AppImage'"
        );
        assert_eq!(
            install_command(
                &Install::Windows,
                Path::new(r"C:\Users\Sam O'Neil\Downloads\x.exe")
            )
            .unwrap(),
            r"& 'C:\Users\Sam O''Neil\Downloads\x.exe'"
        );
        assert_eq!(install_command(&Install::Other, file), None);
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
    }

    #[test]
    fn a_package_source_is_recognized_with_its_channel() {
        let apt = "# Change \"stable\" to \"beta\" to get betas too.\nTypes: deb\n\
                   URIs: https://docs.alwaysbot.org/packages/apt\nSuites: stable\n";
        assert_eq!(package_source(apt), Some(Channel::Stable));
        assert_eq!(
            package_source(&apt.replace("Suites: stable", "Suites: beta")),
            Some(Channel::Beta)
        );
        let pacman =
            "[options]\n[alwaysbot]\nServer = https://docs.alwaysbot.org/packages/arch/beta\n";
        assert_eq!(package_source(pacman), Some(Channel::Beta));
        assert_eq!(package_source(&pacman.replace("Server", "#Server")), None);
        assert_eq!(package_source("URIs: https://example.org/beta"), None);
    }

    #[test]
    fn the_systems_own_update_is_named_only_when_it_has_the_release() {
        let beta = assets(&[]);
        let mut stable = assets(&[]);
        stable.version = v("0.5.0");
        let deb = |source, release| system_update_command(&Install::Deb, source, release, false);
        assert!(deb(Some(Channel::Beta), &beta)
            .unwrap()
            .contains("--only-upgrade always-bot"));
        assert!(deb(Some(Channel::Stable), &stable).is_some());
        assert_eq!(deb(Some(Channel::Stable), &beta), None);
        assert_eq!(deb(None, &stable), None);
        let rpm = |zypper| {
            system_update_command(&Install::Rpm, Some(Channel::Stable), &stable, zypper).unwrap()
        };
        assert!(rpm(true).contains("zypper") && rpm(false).contains("dnf"));
        assert_eq!(
            system_update_command(&Install::Windows, Some(Channel::Stable), &stable, false),
            None
        );
    }

    #[test]
    fn a_download_is_logged_by_its_file_name_only() {
        let file = Path::new("/home/sam/Downloads/AlwaysBot_0.5.0_amd64.deb");
        let entry = download_entry(&v("0.5.0"), file, true);
        assert_eq!(entry.kind, crate::activity::Kind::Setup);
        assert_eq!(entry.target.as_deref(), Some("AlwaysBot_0.5.0_amd64.deb"));
        assert!(entry.what.contains("0.5.0") && entry.what.contains("signature"));
        assert_eq!(entry.allowed_by, crate::activity::AllowedBy::YouAsked);
        let dir = tempfile::tempdir().unwrap();
        crate::activity::record_in(dir.path(), false, entry).unwrap();
        let text = std::fs::read_to_string(dir.path().join(crate::activity::FILE)).unwrap();
        assert!(!text.contains("/home/sam"), "{text}");
        assert!(!download_entry(&v("0.5.0"), file, false)
            .what
            .contains("signature"));
    }

    #[test]
    fn sha256sums_are_read_as_sha256sum_writes_them() {
        let digest = "a".repeat(64);
        let text = format!(
            "{digest}  AlwaysBot_0.5.0_amd64.deb\n{} *binary mode.rpm\r\nnot a line\n{}  short\n",
            "B".repeat(64),
            "c".repeat(10)
        );
        let sums = parse_sums(&text);
        assert_eq!(sums.len(), 2);
        assert_eq!(
            sum_for(&sums, "AlwaysBot_0.5.0_amd64.deb"),
            Some(digest.as_str())
        );
        assert_eq!(
            sum_for(&sums, "binary mode.rpm"),
            Some("b".repeat(64).as_str())
        );
        assert_eq!(sum_for(&sums, "short"), None);
    }

    #[test]
    fn the_identity_is_the_release_workflow_at_the_tag() {
        assert_eq!(
            certificate_identity(&v("0.4.0-beta.2")),
            "https://github.com/jaschadub/AlwaysBot/.github/workflows/release.yml@refs/tags/v0.4.0-beta.2"
        );
        let args = cosign_args(
            Path::new("f.deb"),
            Path::new("f.deb.sigstore.json"),
            &v("1.0.0"),
        );
        assert_eq!(args[0], "verify-blob");
        assert_eq!(args.last().unwrap(), "f.deb");
        assert!(args.contains(&OIDC_ISSUER.to_string()));
    }

    #[test]
    fn it_looks_once_a_day_and_brings_each_version_once() {
        let now = Utc::now();
        let mut state = UpdateState::default();
        assert!(state.due(now));
        assert!(state.record(now, Some(&v("0.5.0"))));
        assert!(!state.due(now + Duration::hours(23)));
        assert!(state.due(now + Duration::hours(24)));
        assert!(state.due(now - Duration::hours(1)), "a clock set back");
        assert!(!state.record(now, Some(&v("0.5.0"))), "already brought");
        assert!(!state.record(now, Some(&v("0.4.9"))));
        assert!(state.record(now, Some(&v("0.5.1"))));
        assert_eq!(state.waiting(&v("0.5.0")), Some(v("0.5.1")));
        assert_eq!(state.waiting(&v("0.5.1")), None);

        let home = tempfile::tempdir().unwrap();
        state.save(home.path()).unwrap();
        assert_eq!(UpdateState::load(home.path()), state);
        let text = std::fs::read_to_string(UpdateState::path(home.path())).unwrap();
        let keys: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(keys.as_object().unwrap().len(), 2, "nothing else is kept");
    }

    #[test]
    fn downloads_come_only_from_the_repository() {
        assert!(download_url_ok(
            "https://github.com/jaschadub/AlwaysBot/releases/download/v0.5.0/x.deb"
        ));
        assert!(!download_url_ok(
            "https://github.com/someone/AlwaysBot/releases/download/v1/x"
        ));
        assert!(!download_url_ok(
            "http://github.com/jaschadub/AlwaysBot/releases/download/v1/x"
        ));
        assert!(redirect_host_ok(
            "https",
            "release-assets.githubusercontent.com"
        ));
        assert!(!redirect_host_ok("http", "objects.githubusercontent.com"));
        assert!(!redirect_host_ok(
            "https",
            "githubusercontent.com.evil.example"
        ));
        assert!(file_name_ok("AlwaysBot-0.5.0~beta.1-1.x86_64.rpm"));
        for bad in ["", ".bashrc", "../x", "a/b", "a b"] {
            assert!(!file_name_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_file_is_hashed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x");
        std::fs::write(&file, b"abc").unwrap();
        assert_eq!(
            sha256_file(&file).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn the_settings_default_to_looking_on_the_builds_own_channel() {
        let config = UpdatesConfig::default();
        assert!(config.check);
        assert_eq!(config.channel == Channel::Beta, CURRENT.contains('-'));
        let parsed: UpdatesConfig = toml::from_str("channel = \"stable\"").unwrap();
        assert!(parsed.check && parsed.channel == Channel::Stable);
    }
}
