//! The jail around the browser: `alwaysbot search browser-jail`, started by
//! the lookup helper, takes away what the browser does not need and then
//! becomes the browser. Landlock's rules hold for it and everything it
//! starts and cannot be taken back.

use std::os::fd::AsFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use alwaysbot_core::browser;
use anyhow::{bail, Context, Result};
use command_fds::{CommandFdExt, FdMapping};
use landlock::{
    path_beneath_rules, Access, AccessFs, AccessNet, CompatLevel, Compatible, NetPort, Ruleset,
    RulesetAttr, RulesetCreatedAttr, RulesetStatus, Scope, ABI,
};

/// Starts the line that says why the jail did not close.
pub const REFUSED: &str = "browser jail: ";

/// What any program needs to read: programs, libraries, fonts,
/// certificates, and the kernel's own files. The home folder is not here.
const READABLE: [&str; 12] = [
    "/usr",
    "/bin",
    "/sbin",
    "/lib",
    "/lib32",
    "/lib64",
    "/etc",
    "/opt",
    "/nix/store",
    "/dev",
    "/sys",
    "/var/cache/fontconfig",
];
/// Where writing is needed besides the profile. The browser's own sandbox
/// sets itself up through `/proc/self`; what belongs to other programs
/// there stays closed to a jailed one.
const WRITABLE: [&str; 2] = ["/proc", "/dev/null"];

/// The version of Landlock these rules were tried with. Older kernels get
/// as many of them as they know.
const TRIED: ABI = ABI::V6;

/// The folder of the browser itself, when it is not in a readable place. A
/// home folder, or anything it lies in, is never opened up for it.
fn program_folder(program: &Path) -> Result<PathBuf> {
    let real = program
        .canonicalize()
        .with_context(|| format!("there is no program {}", program.display()))?;
    let folder = real.parent().unwrap_or(Path::new("/")).to_path_buf();
    let depth = folder.components().count();
    if depth < 2 || (folder.starts_with("/home") && depth < 4) || folder == Path::new("/root") {
        bail!(
            "{} lies right in a home folder; move the browser into a folder of its own",
            real.display()
        );
    }
    Ok(folder)
}

/// Closes the jail around this program.
fn close(program: &Path, profile: &Path, proxy_port: u16) -> Result<()> {
    let read = AccessFs::from_read(TRIED);
    let all = AccessFs::from_all(TRIED);
    // Without the file rules there is no jail, so those are a must; the
    // rest came with later kernels.
    let status = Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::from_all(ABI::V1))?
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(all)?
        .handle_access(AccessNet::BindTcp)?
        .handle_access(AccessNet::ConnectTcp)?
        .scope(Scope::from_all(TRIED))?
        .create()?
        .add_rules(path_beneath_rules(READABLE, read))?
        .add_rules(path_beneath_rules([program_folder(program)?], read))?
        .add_rules(path_beneath_rules(WRITABLE, all))?
        .add_rules(path_beneath_rules([profile], all))?
        .add_rule(NetPort::new(proxy_port, AccessNet::ConnectTcp))?
        .restrict_self()?;
    if status.ruleset == RulesetStatus::NotEnforced || !status.no_new_privs {
        bail!("Landlock is off");
    }
    Ok(())
}

/// Closes the jail and turns into the browser. Returns only when that
/// failed. The browser is spoken to on this program's standard input and
/// output, which become its debugging pipe (descriptors 3 and 4).
pub fn run(program: &Path, profile: &Path, proxy_port: u16) -> Result<()> {
    if let Err(why) = close(program, profile, proxy_port) {
        eprintln!(
            "{REFUSED}the sandbox for the browser could not be set up ({why}), so it was not \
             started; it needs Linux with Landlock, like Symbiont"
        );
        bail!("the jail did not close");
    }
    let mut command = Command::new(program);
    command
        .args(browser::arguments(profile, proxy_port))
        .fd_mappings(vec![
            FdMapping {
                parent_fd: std::io::stdin().as_fd().try_clone_to_owned()?,
                child_fd: 3,
            },
            FdMapping {
                parent_fd: std::io::stdout().as_fd().try_clone_to_owned()?,
                child_fd: 4,
            },
        ])?
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    Err(command.exec()).with_context(|| format!("could not start {}", program.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_jail_shuts_out_the_home_folder_and_the_network() {
        let home = tempfile::tempdir().unwrap();
        let profile = tempfile::tempdir().unwrap();
        let secret = home.path().join("secret");
        std::fs::write(&secret, "x").unwrap();
        let bind = || std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (proxy, other) = (bind(), bind());
        let port = |l: &std::net::TcpListener| l.local_addr().unwrap().port();
        let (proxy_port, other_port) = (port(&proxy), port(&other));
        let profile_folder = profile.path().canonicalize().unwrap();
        // The rules hold for the thread that sets them.
        let jailed = std::thread::spawn(move || {
            if let Err(why) = close(Path::new("/bin/sh"), &profile_folder, proxy_port) {
                eprintln!("not checked, this system has no Landlock: {why}");
                return;
            }
            assert!(std::fs::read(&secret).is_err());
            assert!(std::fs::write(secret.with_file_name("new"), "x").is_err());
            assert!(std::fs::read_dir("/").is_err());
            assert!(std::fs::write("/etc/alwaysbot-test", "x").is_err());
            assert!(std::fs::read("/etc/passwd").is_ok());
            std::fs::write(profile_folder.join("own"), "x").unwrap();
            assert!(std::net::TcpStream::connect(("127.0.0.1", proxy_port)).is_ok());
            // Kernels before 6.7 leave the network to the proxy alone.
            let error = std::net::TcpStream::connect(("127.0.0.1", other_port)).err();
            assert!(error.is_none_or(|e| e.kind() == std::io::ErrorKind::PermissionDenied));
        });
        jailed.join().unwrap();
    }

    #[test]
    fn the_home_folder_is_not_opened_for_a_browser_in_it() {
        assert_eq!(
            program_folder(Path::new("/bin/sh")).unwrap(),
            Path::new("/bin/sh")
                .canonicalize()
                .unwrap()
                .parent()
                .unwrap()
        );
        assert!(program_folder(Path::new("/nonexistent/chrome")).is_err());
        assert!(READABLE
            .iter()
            .chain(&WRITABLE)
            .all(|path| !path.starts_with("/home") && *path != "/" && *path != "/root"));
    }
}
