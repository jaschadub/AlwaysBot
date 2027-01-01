//! The jail around a skill's script: `alwaysbot skills jail`, started for
//! each command, takes away what the user did not give the skill and then
//! becomes the script. The rules hold for everything it starts and cannot
//! be taken back.
//!
//! - **Files** (Landlock): programs and system files to read, the skill's
//!   own files, and the folders the user named. Nothing else, so not the
//!   home folder.
//! - **Network** (Landlock and seccomp): one TCP port on this computer,
//!   AlwaysBot's proxy, which passes connections on to the skill's web
//!   sites only. No other kind of socket can be made, so neither a name
//!   lookup, the session bus nor another program's socket is a way out.

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use landlock::{
    path_beneath_rules, Access, AccessFs, AccessNet, CompatLevel, Compatible, NetPort, Ruleset,
    RulesetAttr, RulesetCreatedAttr, RulesetStatus, Scope, ABI,
};
use seccompiler::{
    SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule,
};

/// Starts the line that says why the jail did not close.
pub const REFUSED: &str = "skill jail: ";

/// What any script needs to read.
const READABLE: [&str; 13] = [
    "/usr",
    "/bin",
    "/sbin",
    "/lib",
    "/lib32",
    "/lib64",
    "/etc",
    "/opt",
    "/nix/store",
    "/proc",
    "/dev/zero",
    "/dev/random",
    "/dev/urandom",
];

/// The version of Landlock these rules were tried with. Older kernels get
/// as many of them as they know, but never without files and TCP.
const TRIED: ABI = ABI::V6;

#[derive(Debug, Clone, Default, clap::Args)]
pub struct Bounds {
    /// Folders to read
    #[arg(long)]
    pub read: Vec<PathBuf>,
    /// Folders to read and change
    #[arg(long)]
    pub write: Vec<PathBuf>,
    /// The proxy's port, the only one to connect to
    #[arg(long)]
    pub proxy_port: Option<u16>,
}

fn close(bounds: &Bounds) -> Result<()> {
    let read = AccessFs::from_read(TRIED);
    let all = AccessFs::from_all(TRIED);
    let mut rules = Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::from_all(ABI::V1))?
        .handle_access(AccessNet::from_all(ABI::V4))?
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(all)?
        .scope(Scope::from_all(TRIED))?
        .create()?
        .add_rules(path_beneath_rules(READABLE, read))?
        .add_rules(path_beneath_rules(["/dev/null"], all))?
        .add_rules(path_beneath_rules(&bounds.read, read))?
        .add_rules(path_beneath_rules(&bounds.write, all))?;
    if let Some(port) = bounds.proxy_port {
        rules = rules.add_rule(NetPort::new(port, AccessNet::ConnectTcp))?;
    }
    let status = rules.restrict_self()?;
    if status.ruleset == RulesetStatus::NotEnforced || !status.no_new_privs {
        bail!("Landlock is off");
    }
    only_tcp()
}

/// Lets sockets be made for TCP only. Landlock says where TCP may go, and
/// has no say in the rest.
fn only_tcp() -> Result<()> {
    const DOMAIN: u8 = 0;
    const KIND: u8 = 1;
    let when = |argument: u8, how: SeccompCmpOp, value: i32| -> Result<SeccompCondition> {
        Ok(SeccompCondition::new(
            argument,
            SeccompCmpArgLen::Dword,
            how,
            value as u64,
        )?)
    };
    // Refused: any domain that is neither IPv4 nor IPv6, and any kind that
    // is not a stream (the flags beside the kind are left out).
    let other_domain = SeccompRule::new(vec![
        when(DOMAIN, SeccompCmpOp::Ne, libc::AF_INET)?,
        when(DOMAIN, SeccompCmpOp::Ne, libc::AF_INET6)?,
    ])?;
    let mut rules = vec![other_domain];
    for kind in (0..16).filter(|kind| *kind != libc::SOCK_STREAM) {
        rules.push(SeccompRule::new(vec![when(
            KIND,
            SeccompCmpOp::MaskedEq(0xf),
            kind,
        )?])?);
    }
    // MPTCP is a stream too, which Landlock's TCP rules do not cover.
    const PROTOCOL: u8 = 2;
    rules.push(SeccompRule::new(vec![when(
        PROTOCOL,
        SeccompCmpOp::Eq,
        libc::IPPROTO_MPTCP,
    )?])?);
    rules.push(SeccompRule::new(vec![when(
        PROTOCOL,
        SeccompCmpOp::Eq,
        libc::IPPROTO_SCTP,
    )?])?);
    let mut refused = vec![
        (libc::SYS_socket, rules),
        // It can make sockets of its own.
        (libc::SYS_io_uring_setup, Vec::new()),
    ];
    // Some kernels answer to a second set of numbers, those of the x32 ABI.
    if cfg!(target_arch = "x86_64") {
        const X32: i64 = 0x4000_0000;
        let same: Vec<_> = refused
            .iter()
            .map(|(number, _)| (number | X32, Vec::new()))
            .collect();
        refused.extend(same);
    }
    let filter = SeccompFilter::new(
        refused.into_iter().collect(),
        SeccompAction::Allow,
        SeccompAction::Errno(libc::EACCES as u32),
        std::env::consts::ARCH.try_into()?,
    )?;
    let program: seccompiler::BpfProgram = filter.try_into()?;
    seccompiler::apply_filter(&program)?;
    Ok(())
}

/// Closes the jail and turns into `program`. Returns only when that failed.
pub fn run(bounds: &Bounds, program: &Path, args: &[String]) -> Result<()> {
    if let Err(why) = close(bounds) {
        eprintln!(
            "{REFUSED}the sandbox for skills could not be set up ({why}), so nothing was run; \
             it needs Linux 6.7 or newer with Landlock"
        );
        bail!("the jail did not close");
    }
    Err(Command::new(program).args(args).exec())
        .with_context(|| format!("could not start {}", program.display()))
}
