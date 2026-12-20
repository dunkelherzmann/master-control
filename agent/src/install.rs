//! Installing the agent as a worker that starts with the user's desktop session and has admin rights (SPECIFICATION.md §6).
//!
//! - Linux: a systemd user service tied to the graphical session. The install first puts on the system what the
//!   program can't carry (`system_setup`): missing packages, a sudo rule for admin rights and a polkit rule
//!   so the system's password dialogs let the user through, asking for the password once. Cleanup takes the rules out.
//! - macOS: a launch agent in the user's desktop session, kept running by launchd. Admin rights come from sudo, as
//!   on Linux.
//! - Windows: a scheduled task at sign-in that runs with highest privileges, and a firewall rule that lets the
//!   master reach the worker's port on private networks. Must be run from an elevated prompt.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const SERVICE: &str = "master-control";
pub const TASK: &str = "Master Control";
pub const FIREWALL_RULE: &str = "Master Control worker";
pub const LAUNCH_AGENT: &str = "org.mastercontrol.worker";

/// Where the installed program lives.
pub fn installed_program() -> PathBuf {
    let home = crate::state::user_home();
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| home.join("AppData").join("Local")).join("Programs").join("Master Control").join("mc-agent.exe")
    } else {
        home.join(".local").join("bin").join("mc-agent")
    }
}

/// The systemd unit: started with the graphical session, so the worker has the screen, and restarted if it dies.
pub fn unit(program: &str, name: Option<&str>) -> String {
    let name = name.map(|name| format!(" --name {}", quoted(name))).unwrap_or_default();
    format!(
        "[Unit]\nDescription=Master Control worker\nPartOf=graphical-session.target\nAfter=graphical-session.target\n\n\
         [Service]\nExecStart={} serve --worker{name}\nRestart=on-failure\nRestartSec=2\n\n\
         [Install]\nWantedBy=graphical-session.target\n",
        quoted(program)
    )
}

/// The launch agent: started when the user signs in to the desktop, started again if it dies, its output in a log.
pub fn launch_agent(program: &str, name: Option<&str>, log: &str) -> String {
    let mut arguments = vec![program, "serve", "--worker"];
    if let Some(name) = name {
        arguments.extend(["--name", name]);
    }
    let arguments: String = arguments.iter().map(|argument| format!("        <string>{}</string>\n", xml(argument))).collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>{LAUNCH_AGENT}</string>
    <key>ProgramArguments</key>
    <array>
{arguments}    </array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
    <key>LimitLoadToSessionType</key><string>Aqua</string>
    <key>ProcessType</key><string>Interactive</string>
    <key>StandardOutPath</key><string>{log}</string>
    <key>StandardErrorPath</key><string>{log}</string>
</dict>
</plist>
"#,
        log = xml(log)
    )
}

#[cfg(target_os = "macos")]
fn launch_agent_file() -> PathBuf {
    crate::state::user_home().join("Library").join("LaunchAgents").join(format!("{LAUNCH_AGENT}.plist"))
}

/// The user's own launchd domain, where a desktop session's agents live.
#[cfg(target_os = "macos")]
fn launch_domain() -> String {
    // SAFETY: getuid has no arguments and cannot fail.
    format!("gui/{}", unsafe { libc::getuid() })
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The scheduled task: at this user's sign-in, in their desktop session, with highest privileges, never stopped for
/// running long or for being on battery, and without a console window (conhost's headless mode).
pub fn task(program: &str, user: &str, name: Option<&str>) -> String {
    let name = name.map(|name| format!(" --name \"{name}\"")).unwrap_or_default();
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Master Control worker: makes this machine available to its master.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <RestartOnFailure><Interval>PT1M</Interval><Count>10</Count></RestartOnFailure>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author"><Exec><Command>conhost.exe</Command><Arguments>{}</Arguments></Exec></Actions>
</Task>
"#,
        xml(&format!("--headless \"{program}\" serve --worker{name}")),
        user = xml(user),
    )
}

/// The name of Master Control's own signing identity on a Mac, made once by `scripts/mac-signing.sh make`.
pub const MAC_IDENTITY: &str = "Master Control Local";

/// Signs a program placed on a Mac as `identifier`, with Master Control's own identity when the keychain has it: macOS
/// then knows the program by that certificate, not by the hash of its bytes, and keeps the Accessibility and Screen
/// Recording given to it from one build to the next. Without it, or when it can't be used, the program is signed ad
/// hoc, and the line returned says so.
pub fn sign_mac(file: &Path, identifier: &str) -> Option<String> {
    let listing = Command::new("/usr/bin/security").args(["find-identity", "-p", "codesigning"]).output().map(|out| String::from_utf8_lossy(&out.stdout).into_owned()).unwrap_or_default();
    let identity = mac_identity(&listing);
    let codesign = |with: &str| Command::new("/usr/bin/codesign").args(["--force", "--sign", with, "--identifier", identifier]).arg(file).output().is_ok_and(|out| out.status.success());
    if identity.as_deref().is_some_and(codesign) {
        return None;
    }
    let _ = codesign("-");
    Some(format!(
        "{} is signed ad hoc{}: macOS forgets its Accessibility and Screen Recording at each update (make Master Control's signing identity once with scripts/mac-signing.sh make)",
        file.display(),
        if identity.is_some() { format!(" (\"{MAC_IDENTITY}\" couldn't sign it)") } else { String::new() }
    ))
}

/// The SHA-1 of the identity in `security find-identity -p codesigning`'s listing, whose lines read
/// `  1) <SHA-1> "<name>" (<status>)`.
pub fn mac_identity(listing: &str) -> Option<String> {
    let name = format!("\"{MAC_IDENTITY}\"");
    listing.lines().find(|line| line.contains(&name)).and_then(|line| line.split_whitespace().nth(1)).map(str::to_string)
}

/// The networks the Windows firewall rule lets the master in from. Private only, unless the machine's network is
/// marked Public and its owner chose to allow that too.
pub fn firewall_profiles(any_network: bool) -> &'static str {
    if any_network {
        "private,public"
    } else {
        "private"
    }
}

fn run(program: &str, args: &[&str]) -> io::Result<()> {
    let output = Command::new(program).args(args).output().map_err(|error| io::Error::other(format!("{program} couldn't be run: {error}")))?;
    if output.status.success() {
        Ok(())
    } else {
        let said = String::from_utf8_lossy(if output.stderr.is_empty() { &output.stdout } else { &output.stderr }).trim().to_string();
        Err(io::Error::other(format!("{program} {} failed: {said}", args.join(" "))))
    }
}

/// Puts this program in its place and sets it to start as a worker with the desktop session. Returns what was done,
/// line by line.
pub fn install(name: Option<&str>, any_network: bool) -> io::Result<Vec<String>> {
    let program = installed_program();
    let mut done = system_setup();
    let current = std::env::current_exe()?;
    if current != program {
        std::fs::create_dir_all(program.parent().expect("a folder"))?;
        // Stopped first: a running program's file can't be replaced on Windows.
        let _ = stop();
        // As a new file moved into place: on a Mac, writing over the old file leaves the system with a signature
        // that no longer fits, and it then kills the program as it starts. A copy cut out of the app also carries
        // the app's signature, which doesn't fit a file on its own: it gets one of its own.
        let mut name = program.file_name().unwrap_or_default().to_os_string();
        name.push(".new");
        let new = program.with_file_name(name);
        let failed = |what: &str, error: io::Error| io::Error::other(format!("the program couldn't be {what} {}: {error}", program.display()));
        std::fs::copy(&current, &new).map_err(|error| failed("copied to", error))?;
        let warning = if cfg!(target_os = "macos") { sign_mac(&new, "org.mastercontrol.mc-agent") } else { None };
        std::fs::rename(&new, &program).map_err(|error| failed("moved to", error))?;
        done.push(format!("copied the program to {}", program.display()));
        done.extend(warning);
    }
    let path = program.to_string_lossy().into_owned();
    #[cfg(target_os = "linux")]
    {
        // Linux has no rule to add: nothing here stands between the master and the worker's port.
        let _ = any_network;
        let folder = crate::state::user_home().join(".config").join("systemd").join("user");
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join(format!("{SERVICE}.service")), unit(&path, name))?;
        run("systemctl", &["--user", "daemon-reload"])?;
        run("systemctl", &["--user", "enable", SERVICE])?;
        run("systemctl", &["--user", "restart", SERVICE])?;
        done.push(format!("installed and started the user service {SERVICE} (starts with the desktop session)"));
        if let Some(note) = gnome_extension()? {
            done.push(note);
        }
    }
    #[cfg(windows)]
    {
        if !crate::platform::elevated() {
            return Err(io::Error::other("run the install from an elevated prompt: the task and the firewall rule need admin rights"));
        }
        let user = Command::new("whoami").output().map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string()).unwrap_or_default();
        let file = std::env::temp_dir().join("master-control-task.xml");
        // The task scheduler reads its XML as UTF-16 with a byte-order mark.
        let bytes: Vec<u8> = std::iter::once(0xfeffu16).chain(task(&path, &user, name).encode_utf16()).flat_map(u16::to_le_bytes).collect();
        std::fs::write(&file, bytes)?;
        let created = run("schtasks", &["/Create", "/TN", TASK, "/XML", &file.to_string_lossy(), "/F"]);
        let _ = std::fs::remove_file(&file);
        created?;
        done.push(format!("installed the task \"{TASK}\" (starts at sign-in, with highest privileges)"));
        let _ = run("netsh", &["advfirewall", "firewall", "delete", "rule", &format!("name={FIREWALL_RULE}")]);
        run("netsh", &["advfirewall", "firewall", "add", "rule", &format!("name={FIREWALL_RULE}"), "dir=in", "action=allow", &format!("program={path}"), "protocol=TCP", &format!("localport={}", crate::worker::WORKER_PORT), &format!("profile={}", firewall_profiles(any_network))])?;
        done.push(format!("added the firewall rule \"{FIREWALL_RULE}\": this program, TCP port {}, {}", crate::worker::WORKER_PORT, if any_network { "private and public networks" } else { "private networks only" }));
        run("schtasks", &["/Run", "/TN", TASK])?;
        done.push("started the worker".into());
    }
    #[cfg(target_os = "macos")]
    {
        // macOS has its own question for a program that listens on the network; there is no rule to add here.
        let _ = any_network;
        let file = launch_agent_file();
        std::fs::create_dir_all(file.parent().expect("a folder"))?;
        let log = crate::state::user_home().join("Library").join("Logs").join("master-control-worker.log");
        std::fs::write(&file, launch_agent(&path, name, &log.to_string_lossy()))?;
        // Taken out first, so a changed file is read again. launchd takes a moment to let go of the old one, and
        // refuses the new one ("Input/output error") until it has: wait for it, and try more than once.
        let service = format!("{}/{LAUNCH_AGENT}", launch_domain());
        let _ = run("launchctl", &["bootout", &service]);
        let mut loaded = Err(io::Error::other("launchd didn't take the worker"));
        for _ in 0..20 {
            if run("launchctl", &["print", &service]).is_err() {
                loaded = run("launchctl", &["bootstrap", &launch_domain(), &file.to_string_lossy()]);
                if loaded.is_ok() {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        loaded?;
        done.push(format!("installed and started the launch agent {LAUNCH_AGENT} (starts when you sign in)"));
        done.push("for the screen, the keyboard and the mouse, allow this program in System Settings > Privacy & Security: Screen Recording and Accessibility".into());
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = (name, path, any_network);
        return Err(io::Error::other("installing as a worker isn't built for this system yet"));
    }
    #[allow(unreachable_code)]
    Ok(done)
}

/// What a Linux desktop has to have that Master Control doesn't carry in its own file, and the package that brings
/// it with each package manager (apt, dnf, pacman, zypper). The program itself is static and needs no libraries; it
/// finds out for itself whether the session is X11 or GNOME on Wayland.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct Need {
    what: &'static str,
    packages: [&'static str; 4],
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const SUDO: Need = Need { what: "sudo (for admin rights)", packages: ["sudo"; 4] };
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const ACCESSIBILITY_BUS: Need = Need { what: "the accessibility bus (for what is inside windows)", packages: ["at-spi2-core"; 4] };
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const GSETTINGS: Need = Need { what: "gsettings (to switch on the GNOME Shell extension)", packages: ["libglib2.0-bin", "glib2", "glib2", "glib2-tools"] };

/// The package managers, in the order of `Need::packages`, with the command that installs without asking.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const MANAGERS: [(&str, &str); 4] = [
    ("apt-get", "DEBIAN_FRONTEND=noninteractive apt-get install -y"),
    ("dnf", "dnf install -y"),
    ("pacman", "pacman -S --needed --noconfirm"),
    ("zypper", "zypper --non-interactive install"),
];

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const SUDO_RULE: &str = "/etc/sudoers.d/master-control";
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const POLKIT_FOLDER: &str = "/etc/polkit-1/rules.d";
/// polkit reads the rules in this folder in name order; 49 comes before the system's own 50-default.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const POLKIT_RULE: &str = "/etc/polkit-1/rules.d/49-master-control.rules";
/// What marks a rule as written by Start, so Cleanup takes out only those and leaves one written by hand.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const MARK: &str = "Master Control's Start";

/// The sudo rule that gives `user` admin rights without a password.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn sudo_rule(user: &str) -> String {
    format!("# Written by {MARK}: {user} runs commands as root without a password. Its Cleanup takes it out.\n{user} ALL=(ALL) NOPASSWD: ALL\n")
}

/// The polkit rule that lets `user` do every admin action without the system's password dialog (pkexec, the
/// desktop's settings, installing software), as the sudo rule does for commands.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn polkit_rule(user: &str) -> String {
    format!(
        "// Master Control: written by {MARK}, so {user} does every admin action without being asked for a password. Its Cleanup takes it out.\npolkit.addRule(function(action, subject) {{\n    if (subject.user == \"{user}\") {{\n        return polkit.Result.YES;\n    }}\n}});\n"
    )
}

/// Whether a rule file holds what Start writes for `user`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn is_ours(text: &str, user: &str) -> bool {
    text == sudo_rule(user) || text == polkit_rule(user)
}

/// The commands that, run as root, install what is missing, give `rule_for` admin rights without a password and
/// let `polkit_for` through the system's password dialogs; None when nothing is to be done. `manager` is the index
/// into `MANAGERS` of the one this system has.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn root_script_with(missing: &[&Need], manager: Option<usize>, rule_for: Option<&str>, polkit_for: Option<&str>) -> Option<String> {
    let mut lines = Vec::new();
    if let (false, Some(manager)) = (missing.is_empty(), manager) {
        let mut packages: Vec<&str> = missing.iter().map(|need| need.packages[manager]).collect();
        packages.dedup();
        if manager == 0 {
            lines.push("apt-get update -q".to_string());
        }
        lines.push(format!("{} {}", MANAGERS[manager].1, packages.join(" ")));
    }
    if let Some(user) = rule_for {
        // Checked before it is put in place: a broken file in sudoers.d stops sudo for everyone.
        lines.push(format!("cat > {SUDO_RULE}.new <<'MASTER_CONTROL_RULE'\n{}MASTER_CONTROL_RULE", sudo_rule(user)));
        lines.push(format!("chmod 440 {SUDO_RULE}.new"));
        lines.push(format!("if command -v visudo >/dev/null; then visudo -cqf {SUDO_RULE}.new; fi"));
        lines.push(format!("mv {SUDO_RULE}.new {SUDO_RULE}"));
    }
    if let Some(user) = polkit_for {
        lines.push(format!("mkdir -p {POLKIT_FOLDER}"));
        lines.push(format!("cat > {POLKIT_RULE}.new <<'MASTER_CONTROL_RULE'\n{}MASTER_CONTROL_RULE", polkit_rule(user)));
        lines.push(format!("chmod 644 {POLKIT_RULE}.new"));
        lines.push(format!("mv {POLKIT_RULE}.new {POLKIT_RULE}"));
    }
    (!lines.is_empty()).then(|| format!("set -e\n{}\n", lines.join("\n")))
}

/// The commands that, run as root, take out the rules (path, still ours) that are Start's; None when none is.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn removal_script(rules: &[(&str, bool)]) -> Option<String> {
    let lines: Vec<String> = rules.iter().filter(|(_, ours)| *ours).map(|(path, _)| format!("rm -f {path}")).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// A root-only file's text: read directly, else through sudo when it asks no password.
#[cfg(target_os = "linux")]
fn read_as_root(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok().or_else(|| {
        let output = Command::new("sudo").args(["-n", "cat", path]).stdin(std::process::Stdio::null()).output().ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    })
}

/// Linux: whether the system's own password dialogs (polkit) let this user through without asking, because
/// Start's rule is in place. None where there is no polkit.
pub fn dialogs_without_password() -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        if !std::path::Path::new("/etc/polkit-1").is_dir() {
            return None;
        }
        Some(read_as_root(POLKIT_RULE).is_some_and(|text| text == polkit_rule(&crate::platform::user())))
    }
    #[cfg(not(target_os = "linux"))]
    None
}

/// Whether this user can run commands as root without a password (Linux, macOS), or the agent runs elevated (Windows).
pub fn admin_without_password() -> bool {
    if cfg!(windows) {
        return crate::platform::elevated();
    }
    crate::platform::elevated() || run("sudo", &["-n", "true"]).is_ok()
}

/// Whether Start and Cleanup leave the machine's own rules alone (sudo, polkit, firewall, packages): `MC_NO_SYSTEM_SETUP`,
/// for tests and for trying a build by hand. What one of them obeys, the other does too.
pub fn leaves_system_alone() -> bool {
    std::env::var_os("MC_NO_SYSTEM_SETUP").is_some()
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const LEFT_ALONE: &str = "left the system as it is (MC_NO_SYSTEM_SETUP is set)";

/// Takes out the sudo and polkit rules Start wrote (Linux; rules written by hand stay), unless it is to leave the system
/// alone. Says what it did.
pub fn remove_system_setup() -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        if leaves_system_alone() {
            return vec![LEFT_ALONE.into()];
        }
        let user = crate::platform::user();
        let rules: Vec<(&str, bool)> = [SUDO_RULE, POLKIT_RULE].iter().map(|path| (*path, read_as_root(path).is_some_and(|text| is_ours(&text, &user)))).collect();
        let Some(script) = removal_script(&rules) else { return Vec::new() };
        // SAFETY: geteuid has no arguments and cannot fail.
        let root = unsafe { libc::geteuid() } == 0;
        let removed = if root { run("sh", &["-c", &script]) } else { run("sudo", &["-n", "sh", "-c", &script]) };
        let what = rules.iter().filter(|(_, ours)| *ours).map(|(path, _)| *path).collect::<Vec<_>>().join(" and ");
        return vec![match removed {
            Ok(()) => format!("removed {what}"),
            Err(error) => format!("could NOT remove {what} ({error}); as root, run:\n{script}"),
        }];
    }
    #[allow(unreachable_code)]
    Vec::new()
}

/// A user name that can go into a sudo rule and a shell line as it is.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn plain_user_name(user: &str) -> bool {
    !user.is_empty() && user.len() <= 32 && user.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) && !user.starts_with('-')
}

#[cfg(target_os = "linux")]
fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|folder| folder.join(program).is_file()))
}

/// Linux: puts on the system what the program needs and can't carry (`Need`), and the sudo rule that gives this
/// user admin rights, as root: through sudo when it asks no password, else through the desktop's password prompt
/// (pkexec), else sudo in the terminal. Says what it did, or what is left for the user to do. `MC_NO_SYSTEM_SETUP`
/// leaves the system alone. Elsewhere it has nothing to do.
pub fn system_setup() -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        use std::io::IsTerminal;
        if leaves_system_alone() {
            return vec![LEFT_ALONE.into()];
        }
        let mut missing = Vec::new();
        if !on_path("sudo") {
            missing.push(&SUDO);
        }
        let bus = ["/usr/share/dbus-1/services/org.a11y.Bus.service", "/usr/libexec/at-spi-bus-launcher", "/usr/lib/at-spi-bus-launcher", "/usr/lib/at-spi2-core/at-spi-bus-launcher"];
        if !bus.iter().any(|file| std::path::Path::new(file).exists()) {
            missing.push(&ACCESSIBILITY_BUS);
        }
        if std::path::Path::new("/usr/bin/gnome-shell").exists() && !on_path("gsettings") {
            missing.push(&GSETTINGS);
        }
        let manager = MANAGERS.iter().position(|(program, _)| on_path(program));
        let user = crate::platform::user();
        // SAFETY: geteuid has no arguments and cannot fail.
        let root = unsafe { libc::geteuid() } == 0;
        let sudo_asks = !root && !(on_path("sudo") && run("sudo", &["-n", "true"]).is_ok());
        let rule_for = (sudo_asks && plain_user_name(&user)).then_some(user.as_str());
        // The system's own password dialogs go through polkit, which the sudo rule doesn't cover.
        let polkit_for = (dialogs_without_password() == Some(false) && plain_user_name(&user)).then_some(user.as_str());
        let mut done = Vec::new();
        if !missing.is_empty() && manager.is_none() {
            done.push(format!(
                "this system's package manager isn't one Master Control knows (apt, dnf, pacman, zypper): install {} yourself",
                missing.iter().map(|need| need.what).collect::<Vec<_>>().join("; ")
            ));
        }
        let Some(script) = root_script_with(&missing, manager, rule_for, polkit_for) else {
            done.push("the system has everything Master Control needs, and admin rights and the system's password dialogs work without a password".into());
            return done;
        };
        let graphical = std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();
        let ran = if root {
            Some(("as root", run("sh", &["-c", &script])))
        } else if !sudo_asks {
            Some(("through sudo", run("sudo", &["-n", "sh", "-c", &script])))
        } else if on_path("pkexec") && graphical {
            Some(("after the system asked for the password", run("pkexec", &["/bin/sh", "-c", &script])))
        } else if on_path("sudo") && std::io::stdin().is_terminal() {
            let status = Command::new("sudo").args(["sh", "-c", &script]).status();
            Some(("through sudo", status.and_then(|status| if status.success() { Ok(()) } else { Err(io::Error::other(format!("sudo ended with {status}"))) })))
        } else {
            None
        };
        let what = missing
            .iter()
            .map(|need| need.what)
            .chain(rule_for.map(|_| "a sudo rule (admin rights without a password)"))
            .chain(polkit_for.map(|_| "a polkit rule (the system's password dialogs let this user through)"))
            .collect::<Vec<_>>()
            .join("; ");
        match ran {
            Some((how, Ok(()))) => done.push(format!("set up, {how}: {what}")),
            Some((_, Err(error))) => done.push(format!("could NOT set up {what} ({error}); as root, run:\n{script}")),
            None => done.push(format!("{what} still to set up: as root, run:\n{script}")),
        }
        done
    }
    #[cfg(target_os = "macos")]
    {
        // The rule is put in by the person: macOS has no prompt a program can use for it.
        if admin_without_password() {
            vec!["admin rights: this user can use sudo without a password, so elevated commands work; the system's own password dialogs stay the person's".into()]
        } else {
            let user = crate::platform::user();
            vec![format!(
                "admin rights are NOT set up: sudo asks this user for a password. To grant them: echo '{user} ALL=(ALL) NOPASSWD: ALL' | sudo tee /etc/sudoers.d/master-control && sudo chmod 440 /etc/sudoers.d/master-control"
            )]
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    Vec::new()
}

/// Stops the installed worker, if it runs.
fn stop() -> io::Result<()> {
    if cfg!(target_os = "linux") {
        run("systemctl", &["--user", "stop", SERVICE])
    } else if cfg!(target_os = "macos") {
        #[cfg(target_os = "macos")]
        let _ = run("launchctl", &["bootout", &format!("{}/{LAUNCH_AGENT}", launch_domain())]);
        Ok(())
    } else if cfg!(windows) {
        let _ = run("schtasks", &["/End", "/TN", TASK]);
        // Ending the task ends conhost; the agent it started is ended too, but only the installed copy: this very
        // program has the same name and is running the install.
        let installed = installed_program().to_string_lossy().replace('\'', "''");
        let script = format!("Get-Process mc-agent -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -eq '{installed}' }} | Stop-Process -Force");
        let _ = run("powershell", &["-NoProfile", "-Command", &script]);
        std::thread::sleep(std::time::Duration::from_millis(800));
        Ok(())
    } else {
        Ok(())
    }
}

/// Puts the GNOME Shell extension that serves the screen, input and window list on Wayland in place and enables it,
/// on a machine with GNOME Shell. Says what was done, and when it starts working.
#[cfg(target_os = "linux")]
fn gnome_extension() -> io::Result<Option<String>> {
    use crate::desktop::gnome;
    let has_shell = std::path::Path::new("/usr/bin/gnome-shell").exists();
    if !has_shell {
        return Ok(None);
    }
    let folder = gnome::folder();
    std::fs::create_dir_all(&folder)?;
    let changed = std::fs::read_to_string(folder.join("extension.js")).ok().as_deref() != Some(gnome::EXTENSION);
    std::fs::write(folder.join("metadata.json"), gnome::METADATA)?;
    std::fs::write(folder.join("extension.js"), gnome::EXTENSION)?;
    // Enabled through its setting, which the shell reads at sign-in and watches while it runs.
    let enabled = Command::new("gsettings").args(["get", "org.gnome.shell", "enabled-extensions"]).output();
    let list = enabled.as_ref().ok().filter(|output| output.status.success()).map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string());
    let Some(list) = list else {
        return Ok(Some(format!(
            "put the GNOME Shell extension {} in place, but couldn't enable it (gsettings failed): enable it in the session with `gnome-extensions enable {}`",
            gnome::UUID,
            gnome::UUID
        )));
    };
    if let Some(new) = with_extension(&list, gnome::UUID) {
        run("gsettings", &["set", "org.gnome.shell", "enabled-extensions", &new])?;
    }
    let running = gnome::loaded_api().is_some();
    Ok(Some(match (running, changed) {
        (true, false) => format!("the GNOME Shell extension {} is in place and running", gnome::UUID),
        (true, true) => format!("updated the GNOME Shell extension {}: the shell runs the new one after the user next signs in", gnome::UUID),
        (false, _) => format!(
            "installed and enabled the GNOME Shell extension {} (screen, input and windows on Wayland): GNOME Shell loads it when the user next signs in",
            gnome::UUID
        ),
    }))
}

/// GNOME's list of enabled extensions (as `gsettings get` prints it) with one more; None when it is there already.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn with_extension(list: &str, uuid: &str) -> Option<String> {
    if list.contains(&format!("'{uuid}'")) {
        return None;
    }
    let names = list.trim().trim_start_matches("@as").trim().trim_start_matches('[').trim_end_matches(']').trim();
    Some(if names.is_empty() { format!("['{uuid}']") } else { format!("[{names}, '{uuid}']") })
}

/// Takes the worker out of the session's start-up and removes what the install added. The agent's own folder (its
/// pairing, token and logs) is the caller's to remove.
pub fn uninstall() -> io::Result<Vec<String>> {
    let mut done = Vec::new();
    let _ = stop();
    #[cfg(target_os = "linux")]
    {
        let _ = run("systemctl", &["--user", "disable", SERVICE]);
        let unit = crate::state::user_home().join(".config").join("systemd").join("user").join(format!("{SERVICE}.service"));
        if std::fs::remove_file(unit).is_ok() {
            let _ = run("systemctl", &["--user", "daemon-reload"]);
            done.push(format!("removed the user service {SERVICE}"));
        }
        let folder = crate::desktop::gnome::folder();
        if folder.exists() && std::fs::remove_dir_all(&folder).is_ok() {
            let uuid = crate::desktop::gnome::UUID;
            if let Ok(output) = Command::new("gsettings").args(["get", "org.gnome.shell", "enabled-extensions"]).output() {
                let list = String::from_utf8_lossy(&output.stdout).replace(&format!(", '{uuid}'"), "").replace(&format!("'{uuid}', "), "").replace(&format!("'{uuid}'"), "");
                let _ = run("gsettings", &["set", "org.gnome.shell", "enabled-extensions", list.trim()]);
            }
            done.push(format!("removed the GNOME Shell extension {uuid} (the shell lets go of it when the user next signs in)"));
        }
        done.extend(remove_system_setup());
    }
    #[cfg(target_os = "macos")]
    {
        if std::fs::remove_file(launch_agent_file()).is_ok() {
            done.push(format!("removed the launch agent {LAUNCH_AGENT}"));
        }
        // What the worker printed while it ran.
        let _ = std::fs::remove_file(crate::state::user_home().join("Library").join("Logs").join("master-control-worker.log"));
    }
    #[cfg(windows)]
    {
        if run("schtasks", &["/Delete", "/TN", TASK, "/F"]).is_ok() {
            done.push(format!("removed the task \"{TASK}\""));
        }
        if run("netsh", &["advfirewall", "firewall", "delete", "rule", &format!("name={FIREWALL_RULE}")]).is_ok() {
            done.push(format!("removed the firewall rule \"{FIREWALL_RULE}\""));
        }
    }
    let program = installed_program();
    if std::env::current_exe().ok().as_ref() != Some(&program) && std::fs::remove_file(&program).is_ok() {
        done.push(format!("removed {}", program.display()));
    }
    if done.is_empty() {
        done.push("nothing was installed".into());
    }
    Ok(done)
}

// ------------------------------------------------------------------------------------------------ the worker's permissions

/// What a worker has on this machine that its permissions depend on, read by [`permissions`].
#[derive(Clone, Debug, Default)]
pub struct Granted {
    /// Pictures and input work.
    pub desktop: bool,
    /// The desktop session: x11, wayland, windows, macos or none (`platform::session`).
    pub session: &'static str,
    /// Linux: GNOME Shell runs in the session, and whether it has loaded Master Control's extension.
    pub gnome_extension: Option<bool>,
    /// Commands run as root or admin without a password (Windows: the worker runs elevated, from its task).
    pub admin: bool,
    /// Linux: the system's own password dialogs (polkit) let the user through; None where there is no polkit.
    pub dialogs: Option<bool>,
    /// Windows: the firewall rule's networks (private, public); Some(None) when there is no rule, None when it
    /// couldn't be read.
    pub firewall: Option<Option<(bool, bool)>>,
}

const START: &str = "Press Start in the Master Control app (Worker)";

/// One line per permission the worker needs on `os` (as `std::env::consts::OS` names it): "NAME: on", or "NAME:
/// missing. What to do". macOS's lines come from its own report, not from here.
pub fn permission_lines(os: &str, granted: &Granted) -> Vec<String> {
    let mut lines = Vec::new();
    let on = |name: &str, detail: &str| if detail.is_empty() { format!("{name}: on") } else { format!("{name}: on ({detail})") };
    match os {
        "linux" => {
            lines.push(match (granted.desktop, granted.gnome_extension) {
                // On X11 the worker draws and types without the extension, loaded or not.
                (true, Some(true)) if granted.session == "wayland" => on("Screen and input", "GNOME Shell, through Master Control's extension"),
                (true, _) => on("Screen and input", granted.session),
                (false, Some(false)) => format!(
                    "Screen and input: missing. GNOME Shell hasn't loaded Master Control's extension: sign out and in again ({START} first if it never ran here)"
                ),
                (false, _) => "Screen and input: missing. The worker reaches no desktop: it starts with the graphical session, so sign in to the desktop (on Wayland, GNOME Shell only)".into(),
            });
            lines.push(if granted.admin {
                on("Admin rights without a password", "sudo")
            } else {
                format!("Admin rights without a password: missing. {START}: it adds a sudo rule, asking for your password once")
            });
            match granted.dialogs {
                Some(true) => lines.push(on("System password dialogs", "polkit lets this user through")),
                Some(false) => lines.push(format!("System password dialogs: missing. {START}: it adds a polkit rule, asking for your password once")),
                None => {}
            }
        }
        "windows" => {
            lines.push(if granted.admin {
                on("Highest privileges", &format!("the task \"{TASK}\""))
            } else {
                format!("Highest privileges: missing. The worker runs without admin rights: run the Master Control app as administrator and {}", lowercase_start(START))
            });
            match granted.firewall {
                Some(Some((_, true))) => lines.push(on("Firewall rule", "private and public networks")),
                Some(Some((true, false))) => lines.push(on(
                    "Firewall rule",
                    "private networks only: on a network Windows marks Public the master can't reach this worker; Start with public networks allowed covers it",
                )),
                Some(Some((false, false))) => lines.push(format!(
                    "Firewall rule: missing. The rule \"{FIREWALL_RULE}\" covers neither private nor public networks, so the master can't reach this worker: run the Master Control app as administrator and {}: it puts the rule in place again",
                    lowercase_start(START)
                )),
                Some(None) => lines.push(format!("Firewall rule: missing. The master can't reach this worker: run the Master Control app as administrator and {}: it adds the rule \"{FIREWALL_RULE}\"", lowercase_start(START))),
                None => {}
            }
        }
        _ => {}
    }
    lines
}

fn lowercase_start(text: &str) -> String {
    let mut characters = text.chars();
    characters.next().map(|first| first.to_lowercase().chain(characters).collect()).unwrap_or_default()
}

/// The worker's permissions on this machine, one line each (see [`permission_lines`]); `desktop` and `admin` as
/// `status` already found them. On macOS the lines of the worker's own program.
pub fn permissions(desktop: bool, admin: bool) -> Vec<String> {
    #[cfg(target_os = "macos")]
    {
        let _ = (desktop, admin);
        crate::desktop::permissions_report(false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        #[cfg(target_os = "linux")]
        let gnome_extension = crate::desktop::gnome::shell_runs().then(|| crate::desktop::gnome::loaded_api().is_some());
        #[cfg(not(target_os = "linux"))]
        let gnome_extension = None;
        let granted = Granted { desktop, session: crate::platform::session(), gnome_extension, admin, dialogs: dialogs_without_password(), firewall: firewall_networks() };
        permission_lines(std::env::consts::OS, &granted)
    }
}

/// Windows: the networks the worker's firewall rule covers, as PowerShell's `Get-NetFirewallRule` names them (its
/// profile names aren't translated, netsh's text is), read at most once a minute: PowerShell takes about a second to
/// start. None elsewhere, or when it can't be read.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn firewall_networks() -> Option<Option<(bool, bool)>> {
    #[cfg(windows)]
    {
        use std::sync::Mutex;
        use std::time::{Duration, Instant};
        static LAST: Mutex<Option<(Instant, Option<Option<(bool, bool)>>)>> = Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((when, networks)) = *last {
            if when.elapsed() < Duration::from_secs(60) {
                return networks;
            }
        }
        let script = format!("$rule = Get-NetFirewallRule -DisplayName '{FIREWALL_RULE}' -ErrorAction SilentlyContinue; if ($rule) {{ 'rule:' + (($rule | ForEach-Object {{ $_.Profile.ToString() }}) -join ',') }} else {{ 'none' }}");
        let output = Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).stdin(std::process::Stdio::null()).output().ok().filter(|output| output.status.success());
        let networks = output.and_then(|output| firewall_profiles_read(&String::from_utf8_lossy(&output.stdout)));
        *last = Some((Instant::now(), networks));
        networks
    }
    #[cfg(not(windows))]
    None
}

/// What the PowerShell line in [`firewall_networks`] printed: `none`, or `rule:` and each rule's profiles ("Any",
/// "Private, Public", "Domain, Private").
#[cfg_attr(not(windows), allow(dead_code))]
fn firewall_profiles_read(printed: &str) -> Option<Option<(bool, bool)>> {
    let printed = printed.trim();
    if printed == "none" {
        return Some(None);
    }
    let profiles = printed.strip_prefix("rule:")?;
    let has = |name: &str| profiles.split([',', ' ']).any(|profile| profile.eq_ignore_ascii_case(name) || profile.eq_ignore_ascii_case("Any"));
    Some(Some((has("Private"), has("Public"))))
}

/// The status of the worker running on this machine, asked over its loopback API with its own token (both in its
/// folder, `home`); None when no worker answers within `timeout`.
pub fn worker_status(home: &Path, timeout: std::time::Duration) -> Option<serde_json::Value> {
    let token = std::fs::read_to_string(home.join("token")).ok()?;
    let port = std::fs::read_to_string(home.join("agent.json")).ok().and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok()).and_then(|file| file["port"].as_u64()).unwrap_or(crate::DEFAULT_PORT as u64);
    let response = ureq::get(&format!("http://127.0.0.1:{port}/v1/status")).set("Authorization", &format!("Bearer {}", token.trim())).timeout(timeout).call().ok()?;
    serde_json::from_str(&response.into_string().ok()?).ok()
}

/// The permission lines in a worker's status; empty when it has none (a worker older than them).
pub fn status_permissions(status: &serde_json::Value) -> Vec<String> {
    status["permissions"].as_array().map(|lines| lines.iter().filter_map(|line| line.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_mac_identity_is_found_by_its_name_alone() {
        let listing = "\nPolicy: Code Signing\n  Matching identities\n  1) 1111111111111111111111111111111111111111 \"Master Control Local Old\" (CSSMERR_TP_NOT_TRUSTED)\n  2) BA5AC8C017275E37AF1C5EBD7554ADD6E691DDB3 \"Master Control Local\" (CSSMERR_TP_NOT_TRUSTED)\n     2 identities found\n";
        assert_eq!(super::mac_identity(listing).as_deref(), Some("BA5AC8C017275E37AF1C5EBD7554ADD6E691DDB3"));
        assert_eq!(super::mac_identity("     0 identities found\n"), None);
    }

    use super::*;

    #[test]
    fn linux_set_up_installs_what_is_missing_and_the_sudo_rule() {
        assert_eq!(root_script_with(&[], Some(0), None, None), None, "nothing to do");
        let apt = root_script_with(&[&ACCESSIBILITY_BUS, &GSETTINGS], Some(0), None, None).unwrap();
        assert!(apt.contains("apt-get update") && apt.contains("apt-get install -y at-spi2-core libglib2.0-bin"), "{apt}");
        let dnf = root_script_with(&[&SUDO, &GSETTINGS], Some(1), Some("herb"), None).unwrap();
        assert!(dnf.contains("dnf install -y sudo glib2"), "{dnf}");
        assert!(dnf.contains("> /etc/sudoers.d/master-control.new") && dnf.contains("\nherb ALL=(ALL) NOPASSWD: ALL\n"), "{dnf}");
        let (check, place) = (dnf.find("visudo -cqf").unwrap(), dnf.find("mv /etc/sudoers.d/master-control.new").unwrap());
        assert!(check < place && dnf.starts_with("set -e"), "the rule is checked before it is put in place: {dnf}");
        let rule_only = root_script_with(&[&SUDO], None, Some("herb"), None).unwrap();
        assert!(!rule_only.contains("install"), "no package manager: only the rule: {rule_only}");
    }

    #[test]
    fn linux_set_up_puts_the_polkit_rule_in_place_for_the_user() {
        let rule = polkit_rule("herb");
        assert!(rule.contains("subject.user == \"herb\"") && rule.contains("return polkit.Result.YES;"), "{rule}");
        assert!(rule.starts_with("// Master Control"), "it says whose it is: {rule}");
        let script = root_script_with(&[], Some(0), None, Some("herb")).unwrap();
        assert!(script.starts_with("set -e"), "{script}");
        assert!(script.contains(&format!("mkdir -p {POLKIT_FOLDER}")), "{script}");
        assert!(script.contains(&format!("> {POLKIT_RULE}.new")) && script.contains(&rule), "the rule is written as it is: {script}");
        let (written, placed) = (script.find(&format!("> {POLKIT_RULE}.new")).unwrap(), script.find(&format!("mv {POLKIT_RULE}.new {POLKIT_RULE}")).unwrap());
        assert!(written < placed && script.contains(&format!("chmod 644 {POLKIT_RULE}.new")), "{script}");
        assert_eq!(root_script_with(&[], Some(0), None, None), None, "nothing to do");
        let both = root_script_with(&[], None, Some("herb"), Some("herb")).unwrap();
        assert!(both.contains(SUDO_RULE) && both.contains(POLKIT_RULE), "{both}");
    }

    #[test]
    fn cleanup_takes_out_only_rules_that_are_still_ours() {
        let script = removal_script(&[(SUDO_RULE, true), (POLKIT_RULE, false)]).unwrap();
        assert!(script.contains(&format!("rm -f {SUDO_RULE}")) && !script.contains(POLKIT_RULE), "{script}");
        assert_eq!(removal_script(&[(SUDO_RULE, false), (POLKIT_RULE, false)]), None);
        assert!(is_ours(&sudo_rule("herb"), "herb") && is_ours(&polkit_rule("herb"), "herb"));
        assert!(!is_ours("herb ALL=(ALL) NOPASSWD: ALL\n", "herb"), "a rule someone wrote by hand stays");
        assert!(plain_user_name("herb") && plain_user_name("first.last") && !plain_user_name("a b") && !plain_user_name("x'y") && !plain_user_name("-r"));
    }

    #[test]
    fn a_linux_worker_names_each_permission_and_what_to_do() {
        let all = Granted { desktop: true, session: "wayland", gnome_extension: Some(true), admin: true, dialogs: Some(true), firewall: None };
        assert_eq!(
            permission_lines("linux", &all),
            ["Screen and input: on (GNOME Shell, through Master Control's extension)", "Admin rights without a password: on (sudo)", "System password dialogs: on (polkit lets this user through)"]
        );
        let none = Granted { desktop: false, gnome_extension: Some(false), admin: false, dialogs: Some(false), ..all.clone() };
        let lines = permission_lines("linux", &none);
        assert!(lines[0].starts_with("Screen and input: missing. GNOME Shell hasn't loaded") && lines[0].contains("sign out and in again"), "{lines:?}");
        assert!(lines[1].starts_with("Admin rights without a password: missing. Press Start") && lines[1].contains("sudo rule"), "{lines:?}");
        assert!(lines[2].starts_with("System password dialogs: missing. Press Start") && lines[2].contains("polkit rule"), "{lines:?}");
        let x11 = Granted { desktop: true, session: "x11", gnome_extension: None, dialogs: None, ..all.clone() };
        assert_eq!(permission_lines("linux", &x11), ["Screen and input: on (x11)", "Admin rights without a password: on (sudo)"], "no polkit, no line");
        let gnome_x11 = Granted { desktop: true, session: "x11", gnome_extension: Some(false), dialogs: None, ..all.clone() };
        assert_eq!(permission_lines("linux", &gnome_x11)[0], "Screen and input: on (x11)", "GNOME on X11 needs no extension");
        let no_desktop = Granted { desktop: false, session: "none", gnome_extension: None, ..all };
        assert!(permission_lines("linux", &no_desktop)[0].starts_with("Screen and input: missing. The worker reaches no desktop"));
    }

    #[test]
    fn a_windows_worker_names_its_privileges_and_its_firewall_rule() {
        let all = Granted { desktop: true, session: "windows", admin: true, firewall: Some(Some((true, true))), ..Granted::default() };
        assert_eq!(permission_lines("windows", &all), ["Highest privileges: on (the task \"Master Control\")", "Firewall rule: on (private and public networks)"]);
        let private = permission_lines("windows", &Granted { firewall: Some(Some((true, false))), ..all.clone() });
        assert!(private[1].starts_with("Firewall rule: on (private networks only") && !private[1].contains("missing"), "{private:?}");
        let none = permission_lines("windows", &Granted { admin: false, firewall: Some(None), ..all.clone() });
        assert!(none[0].starts_with("Highest privileges: missing.") && none[0].contains("as administrator and press Start"), "{none:?}");
        assert!(none[1].starts_with("Firewall rule: missing.") && none[1].contains("\"Master Control worker\""), "{none:?}");
        let domain = permission_lines("windows", &Granted { firewall: Some(Some((false, false))), ..all.clone() });
        assert!(domain[1].starts_with("Firewall rule: missing. The rule \"Master Control worker\" covers neither") && domain[1].contains("in place again"), "{domain:?}");
        assert_eq!(permission_lines("windows", &Granted { firewall: None, ..all }).len(), 1, "a rule that couldn't be read isn't reported");
        assert!(permission_lines("macos", &Granted::default()).is_empty() && permission_lines("freebsd", &Granted::default()).is_empty());
    }

    #[test]
    fn the_firewall_rules_networks_are_read_from_their_profile_names() {
        assert_eq!(firewall_profiles_read("none\r\n"), Some(None));
        assert_eq!(firewall_profiles_read("rule:Private, Public\r\n"), Some(Some((true, true))));
        assert_eq!(firewall_profiles_read("rule:Private"), Some(Some((true, false))));
        assert_eq!(firewall_profiles_read("rule:Any"), Some(Some((true, true))));
        assert_eq!(firewall_profiles_read("rule:Domain"), Some(Some((false, false))));
        assert_eq!(firewall_profiles_read("rule:Domain, Private,Public"), Some(Some((true, true))), "two rules of that name");
        assert_eq!(firewall_profiles_read("Get-NetFirewallRule : not recognised"), None);
    }

    #[test]
    fn a_workers_status_gives_its_permission_lines() {
        let status = serde_json::json!({"permissions": ["Admin rights without a password: on (sudo)", 3]});
        assert_eq!(status_permissions(&status), ["Admin rights without a password: on (sudo)"]);
        assert!(status_permissions(&serde_json::json!({"version": "0.1"})).is_empty(), "an older worker has none");
        let nobody = std::env::temp_dir().join(format!("mc-no-worker-{}", std::process::id()));
        assert!(worker_status(&nobody, std::time::Duration::from_millis(200)).is_none(), "no token, no worker");
    }

    #[test]
    fn an_extension_is_added_to_gnomes_list_once() {
        assert_eq!(with_extension("@as []", "a@b").as_deref(), Some("['a@b']"));
        assert_eq!(with_extension("['ding@x', 'dock@y']\n", "a@b").as_deref(), Some("['ding@x', 'dock@y', 'a@b']"));
        assert_eq!(with_extension("['ding@x', 'a@b']", "a@b"), None);
    }

    #[test]
    fn the_service_starts_the_worker_with_the_desktop_session() {
        let text = unit("/home/a b/.local/bin/mc-agent", Some("test \"rig\""));
        assert!(text.contains("ExecStart=\"/home/a b/.local/bin/mc-agent\" serve --worker --name \"test \\\"rig\\\"\"\n"), "{text}");
        assert!(text.contains("WantedBy=graphical-session.target") && text.contains("Restart=on-failure"));
        assert!(unit("/x/mc-agent", None).contains("ExecStart=\"/x/mc-agent\" serve --worker\n"));
    }

    #[test]
    fn the_launch_agent_starts_the_worker_at_sign_in_and_keeps_it_running() {
        let text = launch_agent("/Users/a & b/.local/bin/mc-agent", Some("studio <mac>"), "/Users/a & b/Library/Logs/w.log");
        assert!(text.contains("<key>Label</key><string>org.mastercontrol.worker</string>"));
        assert!(text.contains("        <string>/Users/a &amp; b/.local/bin/mc-agent</string>\n        <string>serve</string>\n        <string>--worker</string>\n        <string>--name</string>\n        <string>studio &lt;mac&gt;</string>\n"), "{text}");
        assert!(text.contains("<key>RunAtLoad</key><true/>") && text.contains("<key>LimitLoadToSessionType</key><string>Aqua</string>") && text.contains("<key>SuccessfulExit</key><false/>"));
        assert!(text.contains("<string>/Users/a &amp; b/Library/Logs/w.log</string>"));
        assert!(!launch_agent("/x/mc-agent", None, "/x/w.log").contains("--name"));
    }

    #[test]
    fn the_firewall_rule_is_for_private_networks_unless_told_otherwise() {
        assert_eq!((firewall_profiles(false), firewall_profiles(true)), ("private", "private,public"));
    }

    #[test]
    fn the_task_runs_at_sign_in_with_highest_privileges_and_no_window() {
        let text = task(r"C:\Users\A & B\mc-agent.exe", r"PC\A & B", None);
        assert!(text.contains("<RunLevel>HighestAvailable</RunLevel>") && text.contains("<LogonTrigger>") && text.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(text.contains(r"<UserId>PC\A &amp; B</UserId>"), "{text}");
        assert!(text.contains(r"<Command>conhost.exe</Command><Arguments>--headless &quot;C:\Users\A &amp; B\mc-agent.exe&quot; serve --worker</Arguments>"), "{text}");
        assert!(text.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>") && text.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
    }
}
