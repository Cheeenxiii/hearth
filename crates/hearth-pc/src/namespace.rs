//! The mount namespace of the engine and of every program it starts.
#![allow(unsafe_code)]

use std::fs;
use std::io;

use anyhow::Context as _;
use rustix::process::{getgid, getuid};
use rustix::thread::{UnshareFlags, unshare_unsafe};

/// Moves the process into mount and user namespaces of its own, where it may
/// mount file systems and keeps its user and group. The programs it starts
/// cannot: a program executed by a user other than root starts without
/// capabilities. For the same reason they cannot follow what `/proc` shows of
/// the engine, its open directories included.
///
/// The process must have a single thread.
pub fn enter() -> anyhow::Result<()> {
    let (user, group) = (getuid().as_raw(), getgid().as_raw());
    // SAFETY: neither flag unshares the file descriptors or the memory of the
    // process, which is what the function asks to be careful with.
    unsafe { unshare_unsafe(UnshareFlags::NEWUSER | UnshareFlags::NEWNS) }
        .map_err(io::Error::from)
        .context("cannot create the game's namespaces")?;
    // An unprivileged process may only map its group once it gives up
    // changing its supplementary groups.
    for (file, content) in [
        ("setgroups", "deny".to_owned()),
        ("uid_map", format!("{user} {user} 1")),
        ("gid_map", format!("{group} {group} 1")),
    ] {
        fs::write(format!("/proc/self/{file}"), content)
            .with_context(|| format!("cannot write the {file} of the game's namespace"))?;
    }
    Ok(())
}
