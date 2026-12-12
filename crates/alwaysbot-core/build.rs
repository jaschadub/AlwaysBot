//! Builds the list of character packs that ship inside the program: every
//! folder in the repository's `characters/` folder, with its manifest and
//! pictures.

use std::fmt::Write as _;
use std::path::Path;
use std::{env, fs};

fn main() {
    build_id();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../characters");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut code = String::from("pub(crate) const BUILT_IN: &[(&str, PackFiles)] = &[\n");
    let mut packs: Vec<_> = fs::read_dir(&root)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    packs.sort();
    for pack in packs.iter().filter(|path| path.is_dir()) {
        println!("cargo:rerun-if-changed={}", pack.display());
        let id = pack
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let _ = writeln!(code, "    ({id:?}, &[");
        let mut files: Vec<_> = fs::read_dir(pack)
            .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
            .unwrap_or_default();
        files.sort();
        // Only what the pet needs: the manifest and pictures. Read-me,
        // license and preview files stay in the repository.
        let wanted = |path: &Path| {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            let upper = name.to_ascii_uppercase();
            path.is_file()
                && !upper.starts_with("README")
                && !upper.starts_with("LICENSE")
                && !upper.starts_with("PREVIEW")
        };
        for file in files.iter().filter(|path| wanted(path)) {
            println!("cargo:rerun-if-changed={}", file.display());
            let name = file
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            let full = file.canonicalize().unwrap_or_else(|_| file.clone());
            let _ = writeln!(
                code,
                "        ({name:?}, include_bytes!({:?})),",
                full.display().to_string()
            );
        }
        code.push_str("    ]),\n");
    }
    code.push_str("];\n");
    let out =
        Path::new(&env::var("OUT_DIR").expect("OUT_DIR is set by cargo")).join("characters.rs");
    fs::write(out, code).expect("the build folder is writable");
}

/// Which build this is: the commit it was built from and when, so that two
/// builds published under one version can be told apart. A release build
/// takes the commit from `ALWAYSBOT_COMMIT` or `GITHUB_SHA` and the time
/// from `SOURCE_DATE_EPOCH` when they are set; otherwise git and the clock.
fn build_id() {
    println!("cargo:rerun-if-env-changed=ALWAYSBOT_COMMIT");
    println!("cargo:rerun-if-env-changed=GITHUB_SHA");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let git = repo.join(".git");
    // A new commit or checkout builds the id again.
    if git.join("HEAD").exists() {
        println!("cargo:rerun-if-changed={}", git.join("HEAD").display());
        if let Ok(head) = fs::read_to_string(git.join("HEAD")) {
            if let Some(branch) = head.trim().strip_prefix("ref: ") {
                println!("cargo:rerun-if-changed={}", git.join(branch).display());
            }
        }
    }
    // ALWAYSBOT_COMMIT wins: the release builds the Mac app from the Mac
    // branch, whose commit is not the tag's GITHUB_SHA.
    let commit = ["ALWAYSBOT_COMMIT", "GITHUB_SHA"]
        .iter()
        .filter_map(|name| env::var(name).ok())
        .find(|sha| !sha.trim().is_empty())
        .or_else(|| {
            std::process::Command::new("git")
                .args(["rev-parse", "HEAD"])
                .current_dir(&repo)
                .output()
                .ok()
                .filter(|out| out.status.success())
                .and_then(|out| String::from_utf8(out.stdout).ok())
        })
        .map(|sha| sha.trim().chars().take(10).collect::<String>())
        .filter(|sha| sha.chars().all(|c| c.is_ascii_hexdigit()) && !sha.is_empty())
        .unwrap_or_default();
    let seconds = env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|epoch| epoch.trim().parse::<u64>().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs())
        });
    println!("cargo:rustc-env=ALWAYSBOT_COMMIT={commit}");
    let built = rfc3339(seconds);
    // UTC, said so: a build made in the evening west of Greenwich would
    // otherwise seem to come from tomorrow.
    let when = format!("{} {} UTC", &built[..10], &built[11..16]);
    let id = if commit.is_empty() {
        format!("built {when}")
    } else {
        format!("commit {commit}, built {when}")
    };
    println!("cargo:rustc-env=ALWAYSBOT_BUILT={built}");
    println!("cargo:rustc-env=ALWAYSBOT_BUILD_ID={id}");
}

/// Seconds since 1970 as an RFC 3339 time in UTC.
fn rfc3339(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}
