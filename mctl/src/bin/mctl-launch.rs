//! The Mac's launcher in front of the master: installed as `~/.local/opt/master-control/mctl`, it starts the real
//! program, `~/.local/opt/master-control/lib/mctl`, as its child, and waits for it.
//!
//! Why: macOS ties Accessibility and Screen Recording to the program it holds responsible, and a program signed ad
//! hoc is known by the hash of its bytes, so every new build of the master used to lose both. An app that starts its
//! MCP servers as programs of their own (the Claude app does) makes this launcher the one macOS asks about, and a
//! child is judged by its parent's permissions. The launcher's bytes stay the same from build to build, so the two
//! permissions it is given once stay given. `scripts/place.sh` puts it in place again only when this file changes:
//! keep it small, and change it only when it must.
//!
//! Since whatever it starts gets those permissions, it starts one program only: at a fixed place under the account's
//! own home folder (from the user database, never from the environment or the arguments), a plain file and not a
//! link, owned by this user and writable by no one else, in folders that are the same.

#[cfg(target_os = "macos")]
fn main() {
    use std::process::{exit, Command};
    let program = match mac::program() {
        Ok(program) => program,
        Err(why) => {
            eprintln!("mctl: the launcher won't start the master: {why}. Install Master Control again (scripts/place.sh mac).");
            exit(126)
        }
    };
    let status = Command::new(&program).args(std::env::args_os().skip(1)).status().unwrap_or_else(|error| {
        eprintln!("mctl: {} can't be started: {error}. Install Master Control again (scripts/place.sh mac).", program.display());
        exit(127)
    });
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        exit(128 + signal);
    }
    exit(status.code().unwrap_or(1))
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("mctl-launch is for macOS only");
    std::process::exit(2)
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::CStr;
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};

    /// The one program the launcher starts, once it has passed every check.
    pub fn program() -> Result<PathBuf, String> {
        // SAFETY: getuid can't fail; getpwuid's answer is read at once, before any other call could replace it.
        let (uid, home) = unsafe {
            let uid = libc::getuid();
            let entry = libc::getpwuid(uid);
            if entry.is_null() || (*entry).pw_dir.is_null() {
                return Err("this account has no home folder in the user database".into());
            }
            (uid, PathBuf::from(CStr::from_ptr((*entry).pw_dir).to_string_lossy().into_owned()))
        };
        let program = home.join(".local/opt/master-control/lib/mctl");
        trusted(&program, uid, &[home.join(".local/opt/master-control"), home.join(".local/opt/master-control/lib")])?;
        Ok(program)
    }

    /// The program is a plain file (not a link), owned by `uid` and writable by no one else, and so is each folder.
    pub fn trusted(program: &Path, uid: u32, folders: &[PathBuf]) -> Result<(), String> {
        for (path, folder) in folders.iter().map(|f| (f.as_path(), true)).chain([(program, false)]) {
            let meta = std::fs::symlink_metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
            let kind_ok = if folder { meta.file_type().is_dir() } else { meta.file_type().is_file() };
            if !kind_ok {
                return Err(format!("{} isn't a plain {} (a link is refused)", path.display(), if folder { "folder" } else { "file" }));
            }
            if meta.uid() != uid {
                return Err(format!("{} belongs to another user", path.display()));
            }
            if meta.mode() & 0o022 != 0 {
                return Err(format!("{} can be written by others", path.display()));
            }
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        #[test]
        fn only_a_plain_file_of_this_user_that_no_one_else_can_write_is_started() {
            let root = std::env::temp_dir().join(format!("mctl-launch-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let lib = root.join("lib");
            std::fs::create_dir_all(&lib).unwrap();
            for folder in [&root, &lib] {
                std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            let program = lib.join("mctl");
            std::fs::write(&program, "x").unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            let uid = unsafe { libc::getuid() };
            let folders = [root.clone(), lib.clone()];
            assert_eq!(trusted(&program, uid, &folders), Ok(()));
            assert!(trusted(&program, uid + 1, &folders).unwrap_err().contains("another user"));
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o775)).unwrap();
            assert!(trusted(&program, uid, &folders).unwrap_err().contains("written by others"));
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::set_permissions(&lib, std::fs::Permissions::from_mode(0o777)).unwrap();
            assert!(trusted(&program, uid, &folders).unwrap_err().contains("written by others"));
            std::fs::set_permissions(&lib, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::rename(&program, lib.join("real")).unwrap();
            std::os::unix::fs::symlink(lib.join("real"), &program).unwrap();
            assert!(trusted(&program, uid, &folders).unwrap_err().contains("a link is refused"));
            std::fs::remove_dir_all(&root).unwrap();
        }
    }
}
