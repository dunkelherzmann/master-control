//! The Mac's launcher in front of the master: installed as `mctl`, it starts the real program, `lib/mctl` beside it,
//! as its child, and waits for it.
//!
//! Why: macOS ties Accessibility and Screen Recording to the program it holds responsible, and a program signed ad
//! hoc is known by the hash of its bytes, so every new build of the master used to lose both. An app that starts its
//! MCP servers as programs of their own (the Claude app does) makes this launcher the one macOS asks about, and a
//! child is judged by its parent's permissions. The launcher's bytes stay the same from build to build, so the two
//! permissions it is given once stay given. `scripts/place.sh` puts it in place again only when this file changes:
//! keep it small, and change it only when it must.

use std::path::PathBuf;
use std::process::{exit, Command};

fn main() {
    let own = std::env::current_exe().unwrap_or_else(|error| {
        eprintln!("mctl: the launcher can't find itself: {error}");
        exit(127)
    });
    let program: PathBuf = own.parent().map(|folder| folder.join("lib").join("mctl")).unwrap_or_default();
    // The real program reports this launcher as the one to give the permissions to, and registers it, not itself.
    let status = Command::new(&program).args(std::env::args_os().skip(1)).env("MC_LAUNCHER", &own).status().unwrap_or_else(|error| {
        eprintln!("mctl: {} can't be started: {error}. Install Master Control again (scripts/place.sh mac).", program.display());
        exit(127)
    });
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        exit(128 + signal);
    }
    exit(status.code().unwrap_or(1))
}
