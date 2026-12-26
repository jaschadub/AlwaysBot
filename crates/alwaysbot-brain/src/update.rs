//! Asking GitHub for the newest release, downloading one and checking it.
//!
//! The look is one plain GET to GitHub's releases API with the header
//! `User-Agent: AlwaysBot/<version>` and nothing else: no token, no id, no
//! cookie. Downloads come only from this repository's release files (and
//! GitHub's download hosts it redirects to), are checked against
//! `SHA256SUMS` and, when cosign is installed, against their signature,
//! before they get their final name. A file that fails is deleted. Nothing
//! is ever installed: the caller shows the command.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use alwaysbot_core::update::{
    self, choose_asset, Install, Release, UpdateState, UpdatesConfig, Version,
};
use chrono::Utc;
use futures_util::StreamExt;
use tokio::io::AsyncWriteExt;

/// The largest release file taken, and the largest small file (checksums,
/// signature bundles, the API's answer).
const LARGEST_FILE: u64 = 512 * 1024 * 1024;
const LARGEST_SMALL: u64 = 4 * 1024 * 1024;

fn user_agent() -> String {
    format!("AlwaysBot/{}", update::CURRENT)
}

fn client() -> Result<reqwest::Client, String> {
    let policy = reqwest::redirect::Policy::custom(|attempt| {
        let url = attempt.url();
        let ok = update::redirect_host_ok(url.scheme(), url.host_str().unwrap_or_default());
        if ok && attempt.previous().len() < 5 {
            attempt.follow()
        } else {
            attempt.stop()
        }
    });
    reqwest::Client::builder()
        .user_agent(user_agent())
        .redirect(policy)
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())
}

/// Every published release, newest first as GitHub lists them.
pub async fn releases() -> Result<Vec<Release>, String> {
    let answer = client()?
        .get(update::RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| format!("could not reach api.github.com: {e}"))?;
    if !answer.status().is_success() {
        return Err(format!(
            "api.github.com answered {} (try again later)",
            answer.status()
        ));
    }
    let bytes = small_body(answer).await?;
    let json: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|e| format!("GitHub's answer was unreadable: {e}"))?;
    Ok(update::parse_releases(&json))
}

/// What a look found.
#[derive(Debug, Clone)]
pub struct Looked {
    /// The newest release on the channel, when newer than this build. It
    /// can be this very version, published again as a newer build (see
    /// [`Looked::rebuilt`]).
    pub newer: Option<Release>,
    /// That release had not been seen before: bring it to the user once.
    pub news: bool,
}

impl Looked {
    /// What was found is a newer build of this same version, not a newer
    /// version.
    pub fn rebuilt(&self) -> bool {
        self.newer
            .as_ref()
            .is_some_and(|release| release.version == Version::current())
    }
}

/// Looks for a newer release now and notes the look in AlwaysBot's folder.
pub async fn check_now(home: &Path, config: &UpdatesConfig) -> Result<Looked, String> {
    let list = releases().await?;
    let current = Version::current();
    let newer = update::newest(&list, config.channel, &current)
        .or_else(|| update::rebuilt(&list, &current, alwaysbot_core::build_info::built()))
        .cloned();
    let mut state = UpdateState::load(home);
    let news = state.record(Utc::now(), newer.as_ref().map(|r| &r.version));
    if let Err(e) = state.save(home) {
        eprintln!("Could not note the update check in {}: {e}", home.display());
    }
    Ok(Looked { newer, news })
}

/// Looks only when the daily look is on and due. `None` when it did not look.
pub async fn check_if_due(home: &Path, config: &UpdatesConfig) -> Option<Result<Looked, String>> {
    if !config.check || !UpdateState::load(home).due(Utc::now()) {
        return None;
    }
    Some(check_now(home, config).await)
}

/// The release of this version, from GitHub's list.
pub async fn release_of(version: &Version) -> Result<Release, String> {
    releases()
        .await?
        .into_iter()
        .find(|release| release.version == *version)
        .ok_or_else(|| format!("version {version} is not among the published releases"))
}

/// How the running program was installed: the Windows installer leaves its
/// uninstaller beside the program.
#[cfg(windows)]
pub fn detect_install() -> Install {
    let installed = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("uninstall.exe").is_file()))
        .unwrap_or(false);
    if installed {
        Install::Windows
    } else {
        Install::Other
    }
}

/// How the running program was installed. Not told apart here, so the user
/// is pointed to the release page and no install command is shown.
#[cfg(not(any(target_os = "linux", windows)))]
pub fn detect_install() -> Install {
    Install::Other
}

/// Works out how the running program was installed: started from an
/// AppImage (`$APPIMAGE`), a file of the .deb package (`dpkg -S`), of the
/// .rpm package (`rpm -qf`), of the Arch Linux package (`pacman -Qo`), or
/// something else.
#[cfg(target_os = "linux")]
pub fn detect_install() -> Install {
    if let Some(appimage) = std::env::var_os("APPIMAGE").filter(|p| !p.is_empty()) {
        return Install::AppImage(PathBuf::from(appimage));
    }
    let Ok(exe) = std::env::current_exe().and_then(|exe| exe.canonicalize()) else {
        return Install::Other;
    };
    let owned_by = |program: &str, flag: &str| {
        std::process::Command::new(program)
            .arg(flag)
            .arg(&exe)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    };
    // /usr/bin may be a link to /bin on merged systems, where dpkg knows
    // only one of the two.
    if owned_by("dpkg", "-S") || owned_by_dpkg_usr(&exe) {
        return Install::Deb;
    }
    if owned_by("rpm", "-qf") {
        return Install::Rpm;
    }
    if owned_by("pacman", "-Qo") {
        return Install::Pacman;
    }
    Install::Other
}

#[cfg(target_os = "linux")]
fn owned_by_dpkg_usr(exe: &Path) -> bool {
    let Ok(rest) = exe.strip_prefix("/usr") else {
        return false;
    };
    std::process::Command::new("dpkg")
        .arg("-S")
        .arg(Path::new("/").join(rest))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// The command that gets `release` through the system's own updates, when
/// AlwaysBot's package source is set up here and offers it.
pub fn system_update(install: &Install, release: &Release) -> Option<&'static str> {
    let places: &[&str] = match install {
        Install::Deb => &["/etc/apt/sources.list", "/etc/apt/sources.list.d"],
        Install::Rpm => &["/etc/yum.repos.d", "/etc/zypp/repos.d"],
        Install::Pacman => &["/etc/pacman.conf", "/etc/pacman.d"],
        Install::Windows | Install::AppImage(_) | Install::Other => return None,
    };
    let zypper = Path::new("/etc/zypp/repos.d").is_dir();
    let source = package_source_in(places.iter().map(Path::new));
    update::system_update_command(install, source, release, zypper)
}

/// Looks for AlwaysBot's package source in these files, and in the files
/// directly in these folders. One that cannot be read is passed over.
fn package_source_in<'a>(places: impl Iterator<Item = &'a Path>) -> Option<update::Channel> {
    places
        .flat_map(|place| match std::fs::read_dir(place) {
            Ok(entries) => entries.flatten().map(|entry| entry.path()).collect(),
            Err(_) => vec![place.to_path_buf()],
        })
        // apt, dnf and zypper read only these endings; others are backups.
        .filter(|file| {
            file.extension().is_some_and(|ending| {
                ["list", "sources", "repo", "conf"]
                    .iter()
                    .any(|known| ending == *known)
            })
        })
        .filter_map(|file| std::fs::read_to_string(file).ok())
        .find_map(|text| update::package_source(&text))
}

/// How the signature check went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signature {
    /// cosign said `Verified OK`.
    Verified,
    /// cosign is not installed; only the checksum was checked.
    NotChecked,
}

/// A download that passed its checks.
#[derive(Debug, Clone)]
pub struct Downloaded {
    pub file: PathBuf,
    pub bundle: PathBuf,
    pub signature: Signature,
    /// What to run to install it; AlwaysBot never runs it.
    pub install_command: Option<String>,
}

/// How to get cosign, for the message when it is missing.
#[cfg(target_os = "macos")]
pub const COSIGN_HINT: &str = "Install cosign to check signatures too: `brew install cosign`.";
/// How to get cosign, for the message when it is missing.
#[cfg(not(target_os = "macos"))]
pub const COSIGN_HINT: &str = "Install cosign to check signatures too: see \
     https://docs.sigstore.dev/cosign/system_config/installation/ (on Ubuntu, the .deb from \
     https://github.com/sigstore/cosign/releases installs with `sudo apt install ./cosign_*_amd64.deb`).";

/// Downloads the file of `release` that fits `install` into `folder`,
/// checks its SHA-256 against the release's `SHA256SUMS` and its signature
/// with cosign when installed (`require_signature` refuses to go without).
/// The file is written as `<name>.part` and
/// only renamed once it passed; a failed check deletes it. `say` hears
/// each step.
pub async fn download_and_verify(
    release: &Release,
    install: &Install,
    folder: &Path,
    require_signature: bool,
    mut say: impl FnMut(&str),
) -> Result<Downloaded, String> {
    let asset = choose_asset(release, install, std::env::consts::ARCH).ok_or_else(|| {
        format!(
            "there is no package for this kind of install ({}); get it from {}",
            install.describe(),
            release.page
        )
    })?;
    if !update::file_name_ok(&asset.name) {
        return Err(format!(
            "the release file name {:?} is not usable",
            asset.name
        ));
    }
    let bundle_name = format!("{}{}", asset.name, update::BUNDLE_SUFFIX);
    let sums_asset = release
        .asset(update::SUMS)
        .ok_or("the release has no SHA256SUMS, so the download cannot be checked")?;
    let bundle_asset = release
        .asset(&bundle_name)
        .ok_or("the release has no signature for that file, so it cannot be checked")?;
    if asset.size > LARGEST_FILE {
        return Err(format!(
            "{} is larger than expected; not downloaded",
            asset.name
        ));
    }
    let http = client()?;

    say("Getting the checksums…");
    let sums = String::from_utf8(get_small(&http, &sums_asset.url).await?)
        .map_err(|_| "SHA256SUMS is not text".to_string())?;
    let sums = update::parse_sums(&sums);
    let expected = update::sum_for(&sums, &asset.name)
        .ok_or_else(|| format!("SHA256SUMS does not list {}", asset.name))?
        .to_string();

    alwaysbot_core::private::create_folder(folder)
        .map_err(|e| format!("could not create {}: {e}", folder.display()))?;
    let file = folder.join(&asset.name);
    let part = folder.join(format!("{}.part", asset.name));
    let bundle = folder.join(&bundle_name);
    let bundle_part = folder.join(format!("{bundle_name}.part"));
    let discard = |reason: String| {
        let _ = std::fs::remove_file(&part);
        let _ = std::fs::remove_file(&bundle_part);
        reason
    };

    say(&format!("Downloading {}…", asset.name));
    get_to_file(&http, &asset.url, &part, LARGEST_FILE)
        .await
        .map_err(discard)?;
    let bytes = get_small(&http, &bundle_asset.url).await.map_err(discard)?;
    tokio::fs::write(&bundle_part, bytes)
        .await
        .map_err(|e| discard(format!("could not write {}: {e}", bundle_part.display())))?;

    say("Checking the SHA-256 checksum…");
    let actual = update::sha256_file(&part)
        .map_err(|e| discard(format!("could not read the download: {e}")))?;
    if actual != expected {
        return Err(discard(format!(
            "the download of {} does not match SHA256SUMS; it was deleted. Try again later",
            asset.name
        )));
    }

    say("Checking the signature…");
    let signature = match cosign(update::cosign_args(&part, &bundle_part, &release.version)).await {
        Cosign::Verified => Signature::Verified,
        Cosign::Missing if require_signature => {
            return Err(discard(format!(
                "the signature could not be checked, and `require_signature` is on, so the \
                 download was deleted. {COSIGN_HINT}"
            )))
        }
        Cosign::Missing => Signature::NotChecked,
        Cosign::Failed(why) => {
            return Err(discard(format!(
                "the signature of {} did not check out, so it was deleted: {why}",
                asset.name
            )))
        }
    };
    std::fs::rename(&part, &file).map_err(|e| {
        discard(format!(
            "could not name the download {}: {e}",
            file.display()
        ))
    })?;
    let _ = std::fs::rename(&bundle_part, &bundle);
    Ok(Downloaded {
        install_command: update::install_command(install, &file),
        file,
        bundle,
        signature,
    })
}

/// What cosign said.
pub(crate) enum Cosign {
    Verified,
    Missing,
    Failed(String),
}

/// Runs cosign, when it is installed, with `arguments`.
pub(crate) async fn cosign(arguments: Vec<String>) -> Cosign {
    let output = tokio::process::Command::new("cosign")
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .await;
    match output {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Cosign::Missing,
        Err(e) => Cosign::Failed(format!("cosign could not run: {e}")),
        Ok(output) if output.status.success() => Cosign::Verified,
        Ok(output) => {
            let text = String::from_utf8_lossy(&output.stderr);
            let last = text
                .lines()
                .rev()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("cosign refused it");
            Cosign::Failed(last.trim().to_string())
        }
    }
}

async fn send(http: &reqwest::Client, url: &str) -> Result<reqwest::Response, String> {
    if !update::download_url_ok(url) {
        return Err(format!("{url} is not one of AlwaysBot's release files"));
    }
    let answer = http
        .get(url)
        .send()
        .await
        .map_err(|e| format!("download failed: {e}"))?;
    if !answer.status().is_success() {
        return Err(format!(
            "download failed: GitHub answered {}",
            answer.status()
        ));
    }
    Ok(answer)
}

async fn small_body(answer: reqwest::Response) -> Result<Vec<u8>, String> {
    if answer
        .content_length()
        .is_some_and(|len| len > LARGEST_SMALL)
    {
        return Err("the answer is larger than expected".to_string());
    }
    let mut body = Vec::new();
    let mut stream = answer.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("download failed: {e}"))?;
        body.extend_from_slice(&chunk);
        if body.len() as u64 > LARGEST_SMALL {
            return Err("the answer is larger than expected".to_string());
        }
    }
    Ok(body)
}

async fn get_small(http: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    small_body(send(http, url).await?).await
}

async fn get_to_file(
    http: &reqwest::Client,
    url: &str,
    path: &Path,
    largest: u64,
) -> Result<(), String> {
    let answer = send(http, url).await?;
    let mut out = tokio::fs::File::create(path)
        .await
        .map_err(|e| format!("could not write {}: {e}", path.display()))?;
    let mut written = 0u64;
    let mut stream = answer.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("download failed: {e}"))?;
        written += chunk.len() as u64;
        if written > largest {
            return Err("the download is larger than expected".to_string());
        }
        out.write_all(&chunk)
            .await
            .map_err(|e| format!("could not write {}: {e}", path.display()))?;
    }
    out.flush()
        .await
        .map_err(|e| format!("could not write {}: {e}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_agent_says_only_the_program_and_version() {
        assert_eq!(
            user_agent(),
            format!("AlwaysBot/{}", env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn a_package_source_is_found_in_files_and_folders() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("sources.list.d");
        std::fs::create_dir(&folder).unwrap();
        let missing = dir.path().join("sources.list");
        let look = || package_source_in([missing.as_path(), folder.as_path()].into_iter());
        assert_eq!(look(), None);
        let text = format!("URIs: {}/apt\nSuites: beta\n", update::PACKAGES_URL);
        std::fs::write(folder.join("alwaysbot.sources.save"), &text).unwrap();
        assert_eq!(look(), None, "a backup is not in use");
        std::fs::write(folder.join("alwaysbot.sources"), &text).unwrap();
        assert_eq!(look(), Some(update::Channel::Beta));
    }

    #[tokio::test]
    async fn a_release_without_a_fitting_file_points_to_its_page() {
        let release = Release {
            version: Version::parse("9.0.0").unwrap(),
            tag: "v9.0.0".to_string(),
            page: "https://github.com/jaschadub/AlwaysBot/releases/tag/v9.0.0".to_string(),
            marked_prerelease: false,
            assets: Vec::new(),
        };
        let dir = tempfile::tempdir().unwrap();
        let error = download_and_verify(&release, &Install::Other, dir.path(), false, |_| {})
            .await
            .unwrap_err();
        assert!(error.contains(&release.page), "{error}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
