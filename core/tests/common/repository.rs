//! The version the repository gives, worked out here again from VERSION and git, for the tests of what the programs say.
use std::path::Path;
use std::process::Command;

pub fn version() -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let base = std::fs::read_to_string(root.join("VERSION")).unwrap();
    let git = |a: &[&str]| {
        let out = Command::new("git").args(a).current_dir(&root).output().ok().filter(|o| o.status.success())?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|s| !s.is_empty())
    };
    let count = git(&["log", "-1", "--format=%H", "--", "VERSION"]).and_then(|since| git(&["rev-list", "--count", &format!("{since}..HEAD")]));
    format!("{}.{}", base.trim(), count.unwrap_or_else(|| "0".into()))
}
