//! Observation on macOS, without administrator rights.
//!
//! The target runs under a sandbox profile that forbids nothing and asks the system to report what it allows: every
//! program started, every file opened for reading or changed, every network connection and every service looked up,
//! by the target and by everything it starts. The reports come back through the system log (`log stream`), each with
//! the pid that did it. Exits come from the kernel's process events, which also tell how each process ended.
//!
//! What this source doesn't give: how many bytes were read or written, calls that failed, the address behind a
//! connection (only its port), and system calls. A program that sets up a sandbox of its own (a browser, an App
//! Sandbox app) can't start inside this one.
//!
//! With administrator rights (sudo without a password) processes and files come from the system's Endpoint Security
//! events instead, read from `eslogger`: every start with its arguments, every exit with how it ended, files with
//! renames told as renames, in one ordered stream that numbers its events, so a gap shows what was lost. Of the
//! sandbox's reports only network connections and services are then used, and the sandbox can be left out for a
//! target that has its own. The profile stays the full one: a report that is the only one a process ever makes
//! often never arrives (seen on macOS 27.2), while the same report among others does.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mc_core::{Class, Event, Store};
use serde_json::{json, Value};

use super::mac_events::{parse_time, Events, Kernel};
use super::{covers, Request};

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_stop(_signal: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

const SANDBOX: &str = "/usr/bin/sandbox-exec";

/// Everything is allowed; the rules after the first only add a report. The last rule that matches wins.
const PROFILE: &str = "(version 1)
(allow default)
(allow file-read-data (with report))
(allow file-write* (with report))
(allow process-exec* (with report))
(allow process-fork (with report))
(allow network-outbound (with report))
(allow network-bind (with report))
(allow network-inbound (with report))
(allow mach-lookup (with report))
";

fn now_ns() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos() as u64)
}

// ------------------------------------------------------------------------------------------------ reports

/// One line of the sandbox's reports: who was allowed to do what.
#[derive(Debug, PartialEq)]
struct Report {
    time_ns: u64,
    name: String,
    pid: u32,
    op: String,
    what: String,
}

/// `Sandbox: cat(9451) allow file-read-data /tmp/a.txt` → the name, the pid, the operation and what it was done to.
fn parse_message(message: &str) -> Option<(String, u32, String, String)> {
    let body = message.strip_prefix("Sandbox: ")?;
    let at = body.find(") allow ")?;
    let (who, rest) = (&body[..at], &body[at + ") allow ".len()..]);
    let open = who.rfind('(')?;
    let pid = who[open + 1..].parse().ok()?;
    let (op, what) = rest.split_once(' ').unwrap_or((rest, ""));
    Some((who[..open].to_string(), pid, op.to_string(), what.trim_end().to_string()))
}

/// A file as an event names it: one that exists, or a name in a folder for one about to.
fn named(place: &Value) -> String {
    match place["existing_file"]["path"].as_str().or_else(|| place["path"].as_str()) {
        Some(path) => path.to_string(),
        None => format!("{}/{}", place["new_path"]["dir"]["path"].as_str().unwrap_or_default().trim_end_matches('/'), place["new_path"]["filename"].as_str().unwrap_or_default()),
    }
}

fn is_folder(file: &Value) -> bool {
    file["stat"]["st_mode"].as_u64().is_some_and(|mode| mode & 0o170000 == 0o040000)
}

fn parse_line(line: &str) -> Option<Report> {
    let entry: Value = serde_json::from_str(line).ok()?;
    let (name, pid, op, what) = parse_message(entry["eventMessage"].as_str()?)?;
    Some(Report { time_ns: parse_time(entry["timestamp"].as_str()?)?, name, pid, op, what })
}

// ------------------------------------------------------------------------------------------------ the system's view

struct Seen {
    parent: u32,
    name: String,
    started_ns: u64,
    /// Ended, and waiting for its parent to take its status.
    zombie: bool,
    stopped: bool,
}

fn text_of(characters: &[libc::c_char]) -> String {
    let bytes: Vec<u8> = characters.iter().take_while(|&&character| character != 0).map(|&character| character as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// What the system knows of a running process. None once it is gone.
fn look(pid: u32) -> Option<Seen> {
    // SAFETY: the structure is plain data the call fills; its size is given.
    let info = unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        (libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast::<c_void>(), size) == size).then_some(info)?
    };
    let name = Some(text_of(&info.pbi_name)).filter(|name| !name.is_empty()).unwrap_or_else(|| text_of(&info.pbi_comm));
    let started_ns = info.pbi_start_tvsec * 1_000_000_000 + info.pbi_start_tvusec * 1_000;
    Some(Seen { parent: info.pbi_ppid, name, started_ns, zombie: info.pbi_status == libc::SZOMB, stopped: info.pbi_status == libc::SSTOP })
}

fn children(pid: u32) -> Vec<u32> {
    let mut pids = [0 as libc::c_int; 2048];
    // SAFETY: the buffer is ours and its size in bytes is given. What the call doesn't fill stays zero.
    unsafe { libc::proc_listchildpids(pid as libc::pid_t, pids.as_mut_ptr().cast::<c_void>(), std::mem::size_of_val(&pids) as libc::c_int) };
    pids.iter().filter(|&&pid| pid > 0).map(|&pid| pid as u32).collect()
}

/// The program a process runs and the arguments it was started with.
fn arguments(pid: u32) -> Option<(String, Vec<String>)> {
    let mut buffer = vec![0u8; 1 << 20];
    let mut size = buffer.len();
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as libc::c_int];
    // SAFETY: the buffer is ours and `size` holds its length; the call writes at most that and sets what it wrote.
    if unsafe { libc::sysctl(name.as_mut_ptr(), 3, buffer.as_mut_ptr().cast::<c_void>(), &mut size, std::ptr::null_mut(), 0) } != 0 {
        return None;
    }
    buffer.truncate(size);
    let count = i32::from_ne_bytes(buffer.get(..4)?.try_into().ok()?) as usize;
    let rest = &buffer[4..];
    let path_end = rest.iter().position(|&byte| byte == 0)?;
    let program = String::from_utf8_lossy(&rest[..path_end]).into_owned();
    let start = path_end + rest[path_end..].iter().position(|&byte| byte != 0)?;
    let argv: Vec<String> = rest[start..].split(|&byte| byte == 0).take(count).map(|argument| String::from_utf8_lossy(argument).into_owned()).collect();
    (argv.len() == count).then_some((program, argv))
}

fn signal_name(signal: i32) -> String {
    let names = ["", "SIGHUP", "SIGINT", "SIGQUIT", "SIGILL", "SIGTRAP", "SIGABRT", "SIGEMT", "SIGFPE", "SIGKILL", "SIGBUS", "SIGSEGV", "SIGSYS", "SIGPIPE", "SIGALRM", "SIGTERM"];
    names.get(signal as usize).filter(|name| !name.is_empty()).map_or_else(|| format!("signal {signal}"), |name| name.to_string())
}

fn is_crash(signal: i32) -> bool {
    matches!(signal, libc::SIGILL | libc::SIGTRAP | libc::SIGABRT | libc::SIGEMT | libc::SIGFPE | libc::SIGBUS | libc::SIGSEGV | libc::SIGSYS)
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether two names are one process's: the system cuts long names short in some places.
fn same_name(a: &str, b: &str) -> bool {
    a == b || (a.len().min(b.len()) >= 15 && (a.starts_with(b) || b.starts_with(a)))
}

/// The real path of a file or folder that may not exist yet: reports carry real paths (`/private/tmp`, not `/tmp`).
fn real_path(path: &str) -> String {
    let path = Path::new(path);
    if let Ok(real) = path.canonicalize() {
        return real.to_string_lossy().into_owned();
    }
    match (path.parent().and_then(|parent| parent.canonicalize().ok()), path.file_name()) {
        (Some(parent), Some(name)) => parent.join(name).to_string_lossy().into_owned(),
        _ => path.to_string_lossy().into_owned(),
    }
}

/// Where the program of a command line is, the way the shell would find it.
fn find_program(request: &Request) -> Option<PathBuf> {
    let program = &request.argv[0];
    let usable = |path: PathBuf| path.is_file().then_some(path);
    if program.contains('/') {
        let folder = request.cwd.as_deref().map_or_else(PathBuf::new, PathBuf::from);
        return usable(folder.join(program));
    }
    let search = request.env.iter().rev().find(|(name, _)| name == "PATH").map(|(_, value)| value.clone()).or_else(|| std::env::var("PATH").ok()).unwrap_or_else(|| "/usr/bin:/bin".into());
    search.split(':').filter(|folder| !folder.is_empty()).find_map(|folder| usable(Path::new(folder).join(program)))
}

// ------------------------------------------------------------------------------------------------ the recorder

/// A child a process was reported making, not yet matched to the child's pid.
struct Fork {
    time_ns: u64,
    /// The program, when the child was started in one step with it.
    program: Option<String>,
}

struct Process {
    name: String,
    parent: Option<u32>,
    /// Still running, as far as the kernel has told.
    live: bool,
    /// Its start has been written.
    introduced: bool,
    /// Its exit has been written.
    ended: bool,
    started_ns: u64,
    last_ns: u64,
    forks: VecDeque<Fork>,
    last_was_fork: bool,
}

/// A process that ended by a fault, waiting for the system's report on it.
struct Crash {
    pid: u32,
    name: String,
    signal: String,
    time_ns: u64,
    until: Instant,
}

fn reports_folder() -> PathBuf {
    crate::state::user_home().join("Library").join("Logs").join("DiagnosticReports")
}

/// The system's report on a crash of this process, if it has been written: where it is, and the stack of the
/// thread that crashed, innermost frame first, as `file!function+0x12`.
fn crash_report(name: &str, pid: u32, since_ns: u64) -> Option<(PathBuf, Vec<String>)> {
    let folder = reports_folder();
    let since = UNIX_EPOCH + Duration::from_nanos(since_ns.saturating_sub(2_000_000_000));
    for entry in fs::read_dir(folder).ok()?.flatten() {
        let file = entry.file_name().to_string_lossy().into_owned();
        if !file.starts_with(&format!("{name}-")) || !file.ends_with(".ips") || !entry.metadata().and_then(|file| file.modified()).is_ok_and(|written| written >= since) {
            continue;
        }
        // One line that says what the report is, then the report itself.
        let Ok(text) = fs::read_to_string(entry.path()) else { continue };
        let Some(report) = text.split_once('\n').and_then(|(_, body)| serde_json::from_str::<Value>(body).ok()) else { continue };
        if report["pid"].as_u64() != Some(u64::from(pid)) {
            continue;
        }
        let images = report["usedImages"].as_array().cloned().unwrap_or_default();
        let crashed = report["threads"].as_array().and_then(|threads| threads.iter().find(|thread| thread["triggered"] == true))?;
        let stack = crashed["frames"]
            .as_array()?
            .iter()
            .map(|frame| {
                let image = frame["imageIndex"].as_u64().and_then(|index| images.get(index as usize)).and_then(|image| image["name"].as_str()).unwrap_or("?");
                match frame["symbol"].as_str() {
                    Some(symbol) => format!("{image}!{:#}+{:#x}", rustc_demangle::demangle(symbol), frame["symbolLocation"].as_u64().unwrap_or(0)),
                    None => format!("{image}+{:#x}", frame["imageOffset"].as_u64().unwrap_or(0)),
                }
            })
            .collect();
        return Some((entry.path(), stack));
    }
    None
}

struct Recorder {
    store: Store,
    pending: Vec<Event>,
    request: Request,
    processes: HashMap<u32, Process>,
    /// Other programs' pids seen in the reports, and the pids of our own markers.
    ignored: HashSet<u32>,
    arguments: HashMap<u32, (String, Vec<String>)>,
    queue: libc::c_int,
    reported: HashSet<(String, String)>,
    written: u64,
    root: u32,
    root_has_run: bool,
    /// Processes and files come from the system's events; the sandbox's reports only add network and services.
    by_events: bool,
    /// The time of the last system event taken in.
    clock: u64,
    lost: u64,
    /// What a stop has ended (or found ended already) itself, without waiting for the events to tell.
    ended_by_stop: HashSet<u32>,
    /// How the target itself ended.
    outcome: Value,
    /// Crashes whose report from the system is still awaited.
    crashes: Vec<Crash>,
    /// Crashes caught as they happened, with the stack read then: by process.
    caught: Option<Receiver<(u32, Vec<String>)>>,
    stacks: HashMap<u32, Vec<String>>,
    /// The target is started by the sandbox's launcher, whose own start is not the target's.
    through_launcher: bool,
}

impl Recorder {
    // One argument for each field of the event that differs from call to call.
    #[allow(clippy::too_many_arguments)]
    fn event(&mut self, time_ns: u64, pid: u32, class: Class, op: &str, subject: &str, args: Value, result: &str) {
        let mut event = Event::new(time_ns, pid, class, op, subject);
        event.process = self.processes.get(&pid).map(|process| process.name.clone()).unwrap_or_default();
        event.args = args;
        event.result = result.to_string();
        self.pending.push(event);
    }

    fn problem(&mut self, time_ns: u64, pid: u32, kind: &str, subject: &str, args: Value) {
        // Once per kind and subject: a program that writes a stray file a thousand times has one problem.
        if self.reported.insert((kind.to_string(), subject.to_string())) {
            self.event(time_ns, pid, Class::Problem, kind, subject, args, "");
        }
    }

    fn flush(&mut self) {
        let request = &self.request;
        self.pending.retain(|event| request.keeps(event));
        if self.pending.is_empty() {
            return;
        }
        if let Err(error) = self.store.insert(&self.pending) {
            eprintln!("observe-run: events were lost: {error}");
        } else {
            self.written += self.pending.len() as u64;
        }
        self.pending.clear();
    }

    /// A change to a file or folder: checked against what the session guards and what it allows.
    fn changed(&mut self, time_ns: u64, pid: u32, op: &str, path: &str) {
        if !path.starts_with('/') {
            return;
        }
        if self.request.guard.iter().any(|guarded| covers(guarded, path)) {
            self.problem(time_ns, pid, "guard_broken", path, json!({ "op": op }));
        } else if !self.request.allow.is_empty() && !self.request.allow.iter().any(|allowed| covers(allowed, path)) && !covers("/dev", path) {
            self.problem(time_ns, pid, "write_outside_allowed", path, json!({ "op": op }));
        }
    }

    /// Asks the kernel to tell when this process starts another, becomes another program, or ends. False when it is
    /// already gone.
    fn watch(&self, pid: u32) -> bool {
        let change = libc::kevent {
            ident: pid as usize,
            filter: libc::EVFILT_PROC,
            flags: libc::EV_ADD,
            fflags: libc::NOTE_EXIT | libc::NOTE_EXITSTATUS | libc::NOTE_FORK | libc::NOTE_EXEC,
            data: 0,
            udata: std::ptr::null_mut(),
        };
        // SAFETY: one change is handed in and no events are asked for.
        unsafe { libc::kevent(self.queue, &change, 1, std::ptr::null_mut(), 0, std::ptr::null()) == 0 }
    }

    fn live(&self) -> Vec<u32> {
        self.processes.iter().filter(|(_, process)| process.live).map(|(&pid, _)| pid).collect()
    }

    /// Whether `pid` is still the process the session knew by it, and not ended: once a process has ended its number
    /// can be given to another program, which a stop must never touch. The target is our own child, whose number
    /// stays ours until its status is taken.
    fn still_ours(&self, pid: u32) -> bool {
        let Some(seen) = look(pid) else { return false };
        if seen.zombie {
            return false;
        }
        pid == self.root || self.processes.get(&pid).is_some_and(|process| process.started_ns.abs_diff(seen.started_ns) < 2_000_000_000)
    }

    /// Ends everything of the session that is still running, without waiting for the system's events to tell: each
    /// process is first frozen, so it can start nothing more, then what it had already started is looked up and
    /// frozen too, until nothing new turns up; then all are killed and each death is confirmed by the system itself.
    /// The events run seconds behind on a busy machine, so a process started just before the stop may not be known
    /// from them yet: this finds it all the same. Returns the target's status when it was taken here.
    fn end_all(&mut self) -> Option<libc::c_int> {
        let mut frozen: Vec<u32> = Vec::new();
        loop {
            let found: Vec<u32> = self.live().into_iter().filter(|pid| !self.ended_by_stop.contains(pid) && !frozen.contains(pid)).collect();
            if found.is_empty() {
                break;
            }
            for &pid in &found {
                if self.still_ours(pid) {
                    // SAFETY: a plain call on a process just checked to be ours.
                    unsafe { libc::kill(pid as libc::pid_t, libc::SIGSTOP) };
                    frozen.push(pid);
                } else {
                    // Ended already: its end comes through the events, or is told once they have caught up.
                    self.ended_by_stop.insert(pid);
                }
            }
            // A signal takes effect as the process next runs; what it starts until then is still to be found.
            let until = Instant::now() + Duration::from_millis(500);
            while Instant::now() < until && found.iter().any(|&pid| look(pid).is_some_and(|seen| !seen.stopped && !seen.zombie)) {
                std::thread::sleep(Duration::from_millis(2));
            }
            for &pid in &found {
                for child in children(pid) {
                    // An ended entry is another process's whose number was given again.
                    if self.processes.get(&child).is_some_and(|known| !known.ended) || self.ignored.contains(&child) {
                        continue;
                    }
                    self.ended_by_stop.remove(&child);
                    let seen = look(child);
                    let now = now_ns();
                    let process = Process {
                        name: seen.as_ref().map(|seen| seen.name.clone()).unwrap_or_default(),
                        parent: Some(pid),
                        live: true,
                        introduced: false,
                        ended: false,
                        started_ns: seen.map_or(now, |seen| seen.started_ns),
                        last_ns: now,
                        forks: VecDeque::new(),
                        last_was_fork: false,
                    };
                    self.processes.insert(child, process);
                }
            }
        }
        for &pid in &frozen {
            // SAFETY: a plain call on a frozen process of ours.
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
        }
        let mut status = None;
        let mut waiting = frozen.clone();
        let until = Instant::now() + Duration::from_secs(2);
        while !waiting.is_empty() && Instant::now() < until {
            waiting.retain(|&pid| {
                if pid != self.root {
                    return self.still_ours(pid);
                }
                let mut taken = 0;
                // SAFETY: asks about our own child without waiting; the status is a local.
                match unsafe { libc::waitpid(pid as libc::pid_t, &mut taken, libc::WNOHANG) } {
                    0 => true,
                    got if got == pid as libc::pid_t => {
                        status = Some(taken);
                        false
                    }
                    // Taken already.
                    _ => false,
                }
            });
            if !waiting.is_empty() {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        if !waiting.is_empty() {
            eprintln!("observe-run: these didn't end when killed: {waiting:?}");
        }
        self.ended_by_stop.extend(frozen);
        status
    }

    /// Ends the session once the system's event reader has gone mid-session. Nothing tells of the processes' ends any
    /// more, so a number known only from the events may by now be another program's: only what is confirmed ours is
    /// killed (`end_all`), and every end is written now. Returns the target's status, if known.
    fn end_without_events(&mut self, status: Option<libc::c_int>, reap: impl FnOnce() -> Option<libc::c_int>) -> Option<libc::c_int> {
        let status = self.end_all().or(status).or_else(reap);
        for pid in self.live() {
            self.exited(pid, if pid == self.root { status } else { None }, now_ns());
        }
        status
    }

    /// Takes in a process found running, and whatever it has started in the meantime.
    fn adopt(&mut self, pid: u32, parent: u32) {
        if self.processes.contains_key(&pid) || self.ignored.contains(&pid) {
            return;
        }
        let seen = look(pid);
        let now = now_ns();
        let process = Process {
            name: seen.as_ref().map(|seen| seen.name.clone()).unwrap_or_default(),
            parent: Some(parent),
            live: self.watch(pid),
            introduced: false,
            ended: false,
            started_ns: seen.map_or(now, |seen| seen.started_ns),
            last_ns: now,
            forks: VecDeque::new(),
            last_was_fork: false,
        };
        self.processes.insert(pid, process);
        if let Some(found) = arguments(pid) {
            self.arguments.insert(pid, found);
        }
        self.scan(pid);
    }

    fn scan(&mut self, pid: u32) {
        for child in children(pid) {
            self.adopt(child, pid);
        }
    }

    /// The fork of `parent` that made a child called `name`, taken off its list.
    fn claim(&mut self, parent: u32, name: &str) -> Option<Fork> {
        let process = self.processes.get_mut(&parent)?;
        let at = process
            .forks
            .iter()
            .position(|fork| fork.program.as_deref().is_some_and(|program| same_name(file_name(program), name)))
            .or_else(|| process.forks.iter().position(|fork| fork.program.is_none()))?;
        process.forks.remove(at)
    }

    /// The arguments a process was seen running `program` with.
    fn arguments_for(&self, pid: u32, program: &str) -> Value {
        match self.arguments.get(&pid) {
            Some((path, argv)) if file_name(path) == file_name(program) => json!({ "argv": argv }),
            _ => json!({}),
        }
    }

    /// Writes a process's start, and the program it was started with when its parent's reports told.
    fn introduce(&mut self, pid: u32, no_later_than: u64) {
        let Some(process) = self.processes.get(&pid) else { return };
        if process.introduced {
            return;
        }
        let (parent, name, started) = (process.parent, process.name.clone(), process.started_ns);
        let fork = parent.and_then(|parent| self.claim(parent, &name));
        let time = fork.as_ref().map_or(started, |fork| fork.time_ns).min(no_later_than);
        self.event(time, pid, Class::Process, "start", "", json!({ "parent": parent }), "ok");
        if let Some(program) = fork.and_then(|fork| fork.program) {
            let args = self.arguments_for(pid, &program);
            self.event(time + 1, pid, Class::Process, "exec", &program, args, "ok");
        }
        if let Some(process) = self.processes.get_mut(&pid) {
            process.introduced = true;
            process.started_ns = time;
        }
    }

    /// A pid the reports name that isn't known yet: ours when it descends from the target.
    fn recognise(&mut self, report: &Report) -> bool {
        if let Some(seen) = look(report.pid) {
            if self.processes.contains_key(&seen.parent) {
                self.adopt(report.pid, seen.parent);
                return true;
            }
            // Running, and its parent isn't ours — unless the parent is gone and it was handed to the system.
            if seen.parent != 1 {
                return false;
            }
        }
        // It ended before it was seen running, or lost its parent: the parent's report of making it tells.
        let made_it = |process: &Process| {
            process.forks.iter().filter(|fork| fork.time_ns <= report.time_ns).find_map(|fork| match &fork.program {
                Some(program) => same_name(file_name(program), &report.name).then_some((0, fork.time_ns)),
                None => same_name(&process.name, &report.name).then_some((1, fork.time_ns)),
            })
        };
        let Some((parent, _)) = self.processes.iter().filter_map(|(&pid, process)| made_it(process).map(|order| (pid, order))).min_by_key(|&(_, order)| order) else {
            return false;
        };
        let process = Process {
            name: report.name.clone(),
            parent: Some(parent),
            live: self.watch(report.pid),
            introduced: false,
            ended: false,
            started_ns: report.time_ns,
            last_ns: report.time_ns,
            forks: VecDeque::new(),
            last_was_fork: false,
        };
        self.processes.insert(report.pid, process);
        self.scan(report.pid);
        true
    }

    fn report(&mut self, report: Report) {
        let pid = report.pid;
        if self.ignored.contains(&pid) {
            return;
        }
        if self.by_events {
            // Who is who is known from the system's events; the reports only add what those don't tell.
            let known = self.processes.contains_key(&pid);
            let op = match report.op.as_str() {
                _ if !known || report.what.is_empty() => return,
                "network-outbound" => "connect",
                "network-bind" => "bind",
                "network-inbound" => "accept",
                "mach-lookup" => return self.event(report.time_ns, pid, Class::Ipc, "lookup", &report.what, json!({}), "ok"),
                _ => return,
            };
            let address = report.what.strip_prefix("remote:").or_else(|| report.what.strip_prefix("local:")).unwrap_or(&report.what);
            return self.event(report.time_ns, pid, Class::Network, op, address, json!({}), "ok");
        }
        if !self.processes.contains_key(&pid) && !self.recognise(&report) {
            self.ignored.insert(pid);
            return;
        }
        if let Some(process) = self.processes.get_mut(&pid) {
            // A child started in one step with its program is reported under its parent, with the parent's name.
            if !(report.op == "process-exec*" && process.last_was_fork) {
                process.name = report.name.clone();
            }
            process.last_ns = process.last_ns.max(report.time_ns);
        }
        self.introduce(pid, report.time_ns.saturating_sub(1));
        let time = report.time_ns;
        let was_fork = std::mem::replace(&mut self.processes.get_mut(&pid).expect("known").last_was_fork, report.op == "process-fork");
        match report.op.as_str() {
            "process-fork" => self.processes.get_mut(&pid).expect("known").forks.push_back(Fork { time_ns: time, program: None }),
            "process-exec*" => {
                let process = self.processes.get_mut(&pid).expect("known");
                match process.forks.back_mut().filter(|fork| was_fork && fork.program.is_none()) {
                    Some(fork) => fork.program = Some(report.what),
                    None => {
                        // The target itself is started by the sandbox's own launcher: its first program is ours.
                        let args = if pid == self.root && !std::mem::replace(&mut self.root_has_run, true) {
                            json!({ "argv": self.request.argv })
                        } else {
                            self.arguments_for(pid, &report.what)
                        };
                        self.event(time, pid, Class::Process, "exec", &report.what, args, "ok");
                        // Known at once, not only when its next report comes: it may end before that.
                        self.processes.get_mut(&pid).expect("known").name = file_name(&report.what).to_string();
                    }
                }
            }
            // Every program opens this as it loads; it says nothing about the program.
            _ if report.what == "/dev/dtracehelper" => {}
            "file-read-data" => self.event(time, pid, Class::File, "read", &report.what, json!({}), "ok"),
            "file-write-create" => {
                let op = if Path::new(&report.what).is_dir() { "create_dir" } else { "write" };
                self.event(time, pid, Class::File, op, &report.what, json!({ "created": true }), "ok");
                self.changed(time, pid, op, &report.what);
            }
            "file-write-data" => {
                self.event(time, pid, Class::File, "write", &report.what, json!({}), "ok");
                self.changed(time, pid, "write", &report.what);
            }
            "file-write-unlink" => {
                self.event(time, pid, Class::File, "delete", &report.what, json!({}), "ok");
                self.changed(time, pid, "delete", &report.what);
            }
            op if op.starts_with("file-write-") => {
                let op = format!("set_{}", &op["file-write-".len()..]).replace('-', "_");
                self.event(time, pid, Class::File, &op, &report.what, json!({}), "ok");
                self.changed(time, pid, &op, &report.what);
            }
            // Made a socket, with nowhere to go yet.
            "network-outbound" | "network-bind" | "network-inbound" if report.what.is_empty() => {}
            "network-outbound" | "network-bind" | "network-inbound" => {
                let op = match report.op.as_str() {
                    "network-outbound" => "connect",
                    "network-bind" => "bind",
                    _ => "accept",
                };
                let address = report.what.strip_prefix("remote:").or_else(|| report.what.strip_prefix("local:")).unwrap_or(&report.what);
                self.event(time, pid, Class::Network, op, address, json!({}), "ok");
            }
            "mach-lookup" => self.event(time, pid, Class::Ipc, "lookup", &report.what, json!({}), "ok"),
            other => self.event(time, pid, Class::Api, other, &report.what, json!({}), "ok"),
        }
    }

    /// One of the system's events: taken in when it is about the target or something it started.
    fn kernel(&mut self, event: Kernel) {
        self.lost = self.lost.max(event.lost);
        self.clock = self.clock.max(event.time_ns);
        let (pid, time, body) = (event.pid, event.time_ns, &event.body);
        if !self.processes.contains_key(&pid) || self.processes[&pid].ended {
            return;
        }
        let path = |value: &Value| value["path"].as_str().unwrap_or_default().to_string();
        let before = self.pending.len();
        match event.kind.as_str() {
            "fork" => {
                let Some(child) = body["child"]["audit_token"]["pid"].as_u64().map(|child| child as u32) else { return };
                // Found already by a stop, which ended it before this event came: its start is written now. An entry
                // that has ended is another process's, whose number was given again: this is a new one.
                if let Some(known) = self.processes.get_mut(&child).filter(|known| !known.ended) {
                    known.started_ns = time;
                    self.introduce(child, time);
                    return;
                }
                self.ended_by_stop.remove(&child);
                let name = self.processes[&pid].name.clone();
                let process = Process { name, parent: Some(pid), live: true, introduced: true, ended: false, started_ns: time, last_ns: time, forks: VecDeque::new(), last_was_fork: false };
                self.processes.insert(child, process);
                self.event(time, child, Class::Process, "start", "", json!({ "parent": pid }), "ok");
            }
            "exec" => {
                let program = path(&body["target"]["executable"]);
                // The target is started through the sandbox's launcher; that step is ours, not the target's.
                if pid == self.root && !self.root_has_run && self.through_launcher && program == SANDBOX {
                    return;
                }
                let argv = if pid == self.root && !std::mem::replace(&mut self.root_has_run, true) { json!(self.request.argv) } else { body["args"].clone() };
                self.event(time, pid, Class::Process, "exec", &program, json!({ "argv": argv }), "ok");
                self.processes.get_mut(&pid).expect("known").name = file_name(&program).to_string();
            }
            "exit" => {
                let status = body["stat"].as_i64().map(|status| status as libc::c_int);
                self.exited(pid, status, time);
            }
            // Every program opens this as it loads; it says nothing about the program.
            "open" | "close" if body["file"]["path"] == "/dev/dtracehelper" || body["target"]["path"] == "/dev/dtracehelper" => {}
            // Opened to read. What is opened to write is told when it is closed, and only if it was written.
            "open" if body["fflag"].as_u64().is_some_and(|flags| flags & 2 == 0) => self.event(time, pid, Class::File, "read", &path(&body["file"]), json!({}), "ok"),
            "close" if body["modified"] == true => {
                let file = path(&body["target"]);
                self.event(time, pid, Class::File, "write", &file, json!({}), "ok");
                self.changed(time, pid, "write", &file);
            }
            "open" | "close" => {}
            "create" => {
                let file = named(&body["destination"]);
                let folder = is_folder(&body["destination"]["existing_file"]) || Path::new(&file).is_dir();
                let op = if folder { "create_dir" } else { "write" };
                self.event(time, pid, Class::File, op, &file, json!({ "created": true }), "ok");
                self.changed(time, pid, op, &file);
            }
            "rename" => {
                let (from, to) = (path(&body["source"]), named(&body["destination"]));
                self.event(time, pid, Class::File, "rename", &from, json!({ "to": to }), "ok");
                self.changed(time, pid, "rename", &from);
                self.changed(time, pid, "rename", &to);
            }
            "unlink" | "truncate" => {
                let file = path(&body["target"]);
                let op = match event.kind.as_str() {
                    "truncate" => "truncate",
                    _ if is_folder(&body["target"]) => "delete_dir",
                    _ => "delete",
                };
                self.event(time, pid, Class::File, op, &file, json!({}), "ok");
                self.changed(time, pid, op, &file);
            }
            "link" => {
                let made = format!("{}/{}", path(&body["target_dir"]).trim_end_matches('/'), body["target_filename"].as_str().unwrap_or_default());
                self.event(time, pid, Class::File, "link", &made, json!({ "from": path(&body["source"]) }), "ok");
                self.changed(time, pid, "link", &made);
            }
            "setmode" => {
                let file = path(&body["target"]);
                self.event(time, pid, Class::File, "set_mode", &file, json!({ "mode": format!("{:o}", body["mode"].as_u64().unwrap_or(0) & 0o7777) }), "ok");
                self.changed(time, pid, "set_mode", &file);
            }
            "uipc_connect" => self.event(time, pid, Class::Network, "connect", &path(&body["file"]), json!({}), "ok"),
            "uipc_bind" => {
                let socket = format!("{}/{}", path(&body["dir"]).trim_end_matches('/'), body["filename"].as_str().unwrap_or_default());
                self.event(time, pid, Class::Network, "bind", &socket, json!({}), "ok");
            }
            _ => {}
        }
        for written in &mut self.pending[before..] {
            if written.pid == pid {
                written.tid = event.tid;
            }
        }
    }

    /// Writes the crashes whose report has come, and those that have waited long enough without one. With `all`,
    /// every one that is left: the session is ending.
    fn tell_crashes(&mut self, all: bool) {
        if let Some(caught) = &self.caught {
            self.stacks.extend(caught.try_iter());
        }
        for crash in std::mem::take(&mut self.crashes) {
            // Caught as it happened: the stack is here already, and nothing is waited for. The system's report is
            // named too when it happens to be there.
            if let Some(stack) = self.stacks.remove(&crash.pid) {
                let report = crash_report(&crash.name, crash.pid, crash.time_ns).map(|(report, _)| report.to_string_lossy().into_owned());
                self.problem(crash.time_ns, crash.pid, "crash", &crash.name, json!({ "signal": crash.signal, "at": stack.first(), "stack": stack, "report": report }));
                continue;
            }
            match crash_report(&crash.name, crash.pid, crash.time_ns) {
                Some((report, stack)) => {
                    let args = json!({ "signal": crash.signal, "at": stack.first(), "stack": stack, "report": report.to_string_lossy() });
                    self.problem(crash.time_ns, crash.pid, "crash", &crash.name, args);
                }
                None if all || Instant::now() >= crash.until => {
                    // Seen on macOS 27.2: a program that crashes again and again gets a report for the first crash
                    // and then none for a good while, whatever is removed from the reports folder; the same program
                    // under another name gets one at once.
                    let why = format!("macOS wrote no crash report for {}: it leaves them out for a program that has crashed repeatedly. A copy of the program under another name gets one", crash.name);
                    self.problem(crash.time_ns, crash.pid, "crash", &crash.name, json!({ "signal": crash.signal, "no_stack_because": why }));
                }
                None => self.crashes.push(crash),
            }
        }
    }

    /// A process ended. `status` is what the kernel said of how, when it said.
    fn exited(&mut self, pid: u32, status: Option<libc::c_int>, time_ns: u64) -> Value {
        let Some(process) = self.processes.get_mut(&pid) else { return Value::Null };
        process.live = false;
        if std::mem::replace(&mut process.ended, true) {
            return Value::Null;
        }
        let name = process.name.clone();
        let how = match status {
            Some(status) if libc::WIFEXITED(status) => json!({ "exit_code": libc::WEXITSTATUS(status) }),
            Some(status) => {
                let signal = libc::WTERMSIG(status);
                if is_crash(signal) {
                    // Told once the system's own report of the crash is there, which has the way to it; or without,
                    // if none comes in a few seconds.
                    // The report comes within a couple of seconds, when it comes at all.
                    self.crashes.push(Crash { pid, name: name.clone(), signal: signal_name(signal), time_ns, until: Instant::now() + Duration::from_secs(4) });
                }
                json!({ "signal": signal_name(signal) })
            }
            None => json!({}),
        };
        self.event(time_ns, pid, Class::Process, "exit", "", how.clone(), if status.is_some() { "ok" } else { "unknown" });
        self.arguments.remove(&pid);
        if pid == self.root && status.is_some() {
            self.outcome = how.clone();
        }
        how
    }

    /// Takes what the kernel has to tell about the processes, waiting a moment when there is nothing.
    fn kernel_events(&mut self, wait: Duration) -> Option<Value> {
        let mut outcome = None;
        // SAFETY: the events are plain data the call fills, at most as many as the array holds.
        let mut events: [libc::kevent; 64] = unsafe { std::mem::zeroed() };
        let timeout = libc::timespec { tv_sec: wait.as_secs() as libc::time_t, tv_nsec: wait.subsec_nanos() as libc::c_long };
        let count = unsafe { libc::kevent(self.queue, std::ptr::null(), 0, events.as_mut_ptr(), events.len() as libc::c_int, &timeout) };
        for event in events.iter().take(count.max(0) as usize) {
            let pid = event.ident as u32;
            if event.fflags & libc::NOTE_FORK != 0 {
                self.scan(pid);
            }
            if event.fflags & libc::NOTE_EXEC != 0 {
                if let Some(found) = arguments(pid) {
                    self.arguments.insert(pid, found);
                }
            }
            if event.fflags & libc::NOTE_EXIT != 0 {
                // What it started in its last moment would otherwise be found only through the reports.
                self.scan(pid);
                let mut status = event.data as libc::c_int;
                if pid == self.root {
                    // Our own child: taking its status also lets the system forget it.
                    // SAFETY: waits for our own child, which has ended; status is a local.
                    unsafe { libc::waitpid(pid as libc::pid_t, &mut status, 0) };
                }
                let how = self.exited(pid, Some(status), now_ns());
                if pid == self.root {
                    outcome = Some(how);
                }
            }
        }
        outcome
    }

    /// Writes what is still owed once nothing more can come: starts of processes the reports never named, and the
    /// ends of those only the reports knew.
    fn finish(&mut self) {
        let mut pids: Vec<u32> = self.processes.keys().copied().collect();
        pids.sort_unstable();
        for pid in pids {
            self.introduce(pid, u64::MAX);
            let last = self.processes[&pid].last_ns;
            self.exited(pid, None, last + 1);
        }
    }
}

// ------------------------------------------------------------------------------------------------ the log

struct Log {
    child: Child,
    reports: Receiver<Report>,
}

impl Log {
    fn start() -> io::Result<Log> {
        let mut child = Command::new("/usr/bin/log")
            .args(["stream", "--style", "ndjson", "--predicate", r#"sender == "Sandbox" AND eventMessage CONTAINS " allow ""#])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let output = child.stdout.take().expect("piped");
        let (sender, reports) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if let Some(report) = parse_line(&line) {
                    if sender.send(report).is_err() {
                        break;
                    }
                }
            }
        });
        Ok(Log { child, reports })
    }
}

impl Drop for Log {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Starts programs that do nothing and waits for the event of one's start: everything before it has arrived by
/// then. Events that come first are handed to `each`. False when none came in time.
fn settle(events: &Events, wait: Duration, each: impl FnMut(Kernel)) -> io::Result<bool> {
    let start = || {
        let mut child = Command::new("/usr/bin/true").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        child.wait()?;
        Ok(child.id())
    };
    await_marker(&events.events, wait, MARKER_EVERY, start, |event, markers| event.kind == "exec" && markers.contains(&event.pid), each)
        .map_err(|error| if error.kind() == io::ErrorKind::BrokenPipe { io::Error::other("the system's event reader ended") } else { error })
}

/// How long a stop may take before the session is written up with what has come: well inside `observe_stop`'s 15 s.
const STOP_WAIT: Duration = Duration::from_secs(10);

/// Whether this user may become root without being asked: what the system's events need.
fn has_root() -> bool {
    std::env::var_os("MC_OBSERVE_WITHOUT_ROOT").is_none()
        && Command::new("sudo").args(["-n", "true"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success())
}

/// Runs a program that does nothing under the same profile, and returns its pid: when its report arrives, the log has
/// delivered everything that happened before it.
fn marker() -> io::Result<u32> {
    let mut child = Command::new(SANDBOX).args(["-p", PROFILE, "/usr/bin/true"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    let pid = child.id();
    if !child.wait()?.success() {
        return Err(io::Error::other("a program can't be started under a reporting sandbox here (is Master Control itself running inside a sandbox?)"));
    }
    Ok(pid)
}

/// Starts reading the sandbox's reports and waits until they come through: the log takes a moment to start
/// delivering, and nothing may be started before it does.
fn start_log(ignored: &mut HashSet<u32>) -> Result<Log, String> {
    let log = Log::start().map_err(|error| format!("the system log couldn't be read: {error}"))?;
    let start = || {
        let pid = marker()?;
        ignored.insert(pid);
        Ok(pid)
    };
    match await_marker(&log.reports, Duration::from_secs(8), MARKER_EVERY, start, |report, markers| markers.contains(&report.pid), |_| {}) {
        Ok(true) => Ok(log),
        Ok(false) => Err("the system log delivered none of the sandbox's reports in time".into()),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Err("the system log stopped; reading it needs an administrator account".into()),
        Err(error) => Err(error.to_string()),
    }
}

/// How often a new marker is started while none has come through.
const MARKER_EVERY: Duration = Duration::from_millis(300);

/// Starts a marker program now and every `every` until what `events` brings shows one of them (`is_marker`, given
/// every marker started so far), or `wait` has passed; what comes before is handed to `each`. When a marker comes
/// through, everything before its start has. Any marker counts, not only the newest: on a busy machine the events
/// come more than `every` late, and waiting for the newest alone never ended (bugs.md, 2026-11-26). An error of
/// kind `BrokenPipe` means the source ended.
fn await_marker<T>(events: &Receiver<T>, wait: Duration, every: Duration, mut start: impl FnMut() -> io::Result<u32>, is_marker: impl Fn(&T, &HashSet<u32>) -> bool, mut each: impl FnMut(T)) -> io::Result<bool> {
    let until = Instant::now() + wait;
    let mut markers = HashSet::new();
    loop {
        markers.insert(start()?);
        let next = (Instant::now() + every).min(until);
        loop {
            match events.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(event) if is_marker(&event, &markers) => return Ok(true),
                Ok(event) => each(event),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return Err(io::Error::new(io::ErrorKind::BrokenPipe, "the source ended")),
            }
        }
        if Instant::now() >= until {
            return Ok(false);
        }
    }
}

fn write_state(directory: &Path, state: &Value) {
    let _ = crate::jobs::write_whole(&directory.join("state.json"), state.to_string().as_bytes());
}

/// Runs the session whose request is in `directory`. Returns when the target and everything it started have ended.
pub fn run(directory: &Path) -> io::Result<()> {
    let mut request: Request = serde_json::from_slice(&fs::read(directory.join("request.json"))?).map_err(io::Error::other)?;
    let store = Store::open(&directory.join("events.sqlite")).map_err(io::Error::other)?;
    let failed = |error: String| {
        write_state(directory, &json!({ "state": "failed", "error": error }));
        Ok(())
    };
    if request.syscalls == "full" {
        return failed("every system call can't be recorded on macOS; leave syscalls off".into());
    }
    let attach = request.attach;
    let program = match attach {
        // A program that is already running: nothing to find, nothing to start.
        Some(pid) => {
            if look(pid).is_none() {
                return failed(format!("there is no running program with the process id {pid}"));
            }
            PathBuf::new()
        }
        None => match find_program(&request) {
            Some(program) => program,
            None => return failed(format!("the command couldn't be started: there is no program {}", request.argv[0])),
        },
    };
    for path in request.allow.iter_mut().chain(request.guard.iter_mut()) {
        *path = real_path(path);
    }
    // SAFETY: the handler only sets an atomic flag; the structure is zeroed and then filled as sigaction expects.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_stop as extern "C" fn(libc::c_int) as usize;
        libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut());
        libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut());
    }

    // From here on, a fatal crash of anything this process starts is handed to it first, with the stack.
    #[cfg(target_arch = "aarch64")]
    let caught = if attach.is_none() { super::mac_crash::listen() } else { None };
    #[cfg(not(target_arch = "aarch64"))]
    let caught: Option<Receiver<(u32, Vec<String>)>> = None;
    // With admin rights the system's own events are the source; without, or when they don't come, the sandbox's
    // reports are.
    // Why the system's events aren't the source although this user may become root: told in the answer.
    let mut events_error = None;
    // This process (what it starts: the target, the markers), and a program followed from outside with everything it
    // has started so far, however deep; what they start later is followed as it starts (`mac_events::wants`). The
    // walk is made again once the events come, for what was started while the reader got going.
    let walk = || {
        let (mut below, mut seen): (Vec<u32>, Vec<u32>) = (attach.into_iter().collect(), vec![std::process::id()]);
        while let Some(pid) = below.pop() {
            if !seen.contains(&pid) {
                seen.push(pid);
                below.extend(children(pid));
            }
        }
        seen
    };
    let events = if has_root() {
        let ready = Events::start(&walk()).and_then(|events| {
            if !settle(&events, Duration::from_secs(8), |_| {})? {
                return Err(io::Error::other("none of the system's events arrived in time"));
            }
            events.want(&walk())?;
            Ok(events)
        });
        match ready {
            Ok(events) => Some(events),
            Err(error) => {
                eprintln!("observe-run: the system's events can't be read ({error}); using the sandbox's reports");
                events_error = Some(format!("the system's events couldn't be read: {error}"));
                None
            }
        }
    } else {
        None
    };
    if events.is_none() && attach.is_some() {
        return failed(events_error.clone().unwrap_or_else(|| "following a program that is already running needs admin rights on macOS (sudo without a password)".into()));
    }
    if events.is_none() && request.self_sandboxed {
        return failed(events_error.clone().unwrap_or_else(|| "a program with a sandbox of its own can only be watched with admin rights on macOS (sudo without a password)".into()));
    }
    let mut ignored = HashSet::new();
    // A sandbox can only be put around a program as it starts: one that is already running is watched from
    // outside alone.
    let log = if request.self_sandboxed || attach.is_some() {
        None
    } else {
        match start_log(&mut ignored) {
            Ok(log) => Some(log),
            Err(error) => return failed(error),
        }
    };

    let mut command = match &log {
        Some(_) => {
            let mut command = Command::new(SANDBOX);
            command.args(["-p", PROFILE]).arg(&program);
            command
        }
        None => Command::new(&program),
    };
    command
        .args(request.argv.get(1..).unwrap_or_default())
        .envs(request.env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .stdout(File::create(directory.join("stdout.log"))?)
        .stderr(File::create(directory.join("stderr.log"))?);
    if let Some(cwd) = &request.cwd {
        command.current_dir(cwd);
    }
    let started = now_ns();
    let child = match attach {
        Some(pid) => pid,
        None => match command.spawn() {
            Ok(child) => child.id(),
            Err(error) => return failed(format!("the command couldn't be started: {error}")),
        },
    };
    // SAFETY: a plain call; the descriptor is ours until the process ends.
    let queue = unsafe { libc::kqueue() };
    let mut recorder = Recorder {
        store,
        pending: Vec::new(),
        request,
        processes: HashMap::new(),
        ignored,
        arguments: HashMap::new(),
        queue,
        reported: HashSet::new(),
        written: 0,
        root: child,
        root_has_run: attach.is_some(),
        by_events: events.is_some(),
        clock: 0,
        lost: 0,
        ended_by_stop: HashSet::new(),
        outcome: Value::Null,
        crashes: Vec::new(),
        caught,
        stacks: HashMap::new(),
        through_launcher: log.is_some(),
    };
    let root = Process {
        name: file_name(&program.to_string_lossy()).to_string(),
        parent: Some(std::process::id()),
        live: true,
        introduced: true,
        ended: false,
        started_ns: started,
        last_ns: started,
        forks: VecDeque::new(),
        last_was_fork: false,
    };
    recorder.processes.insert(child, root);
    if attach.is_some() {
        // The program and what it has already started, as they are now; what they start from here on comes from
        // the system's events.
        let mut found = vec![(child, None)];
        let mut at = 0;
        while at < found.len() {
            let parent = found[at].0;
            found.extend(children(parent).into_iter().map(|pid| (pid, Some(parent))));
            at += 1;
        }
        for (pid, parent) in found {
            let seen = look(pid);
            let (path, argv) = arguments(pid).unwrap_or_default();
            let name = seen.as_ref().map(|seen| seen.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| file_name(&path).to_string());
            let process = Process { name, parent, live: true, introduced: true, ended: false, started_ns: started, last_ns: started, forks: VecDeque::new(), last_was_fork: false };
            recorder.processes.insert(pid, process);
            recorder.event(started, pid, Class::Process, "attach", &path, json!({ "argv": argv, "parent": parent.or(seen.map(|seen| seen.parent)) }), "ok");
        }
    } else {
        recorder.event(started, child, Class::Process, "start", "", json!({ "parent": std::process::id() }), "ok");
    }
    recorder.flush();
    let reap = || {
        let mut status = 0;
        // SAFETY: asks about our own child without waiting; status is a local.
        (unsafe { libc::waitpid(child as libc::pid_t, &mut status, libc::WNOHANG) } == child as libc::pid_t).then_some(status)
    };
    if events.is_none() && !recorder.watch(child) {
        // Gone already: only a program that can't run at all ends this fast.
        std::thread::sleep(Duration::from_millis(50));
        recorder.exited(child, reap(), now_ns());
    }
    write_state(directory, &json!({ "state": "running", "pid": child, "tracer": std::process::id() }));

    let mut stopped = false;
    let mut stop_by: Option<Instant> = None;
    let mut root_status = None;
    let mut events_gone = false;
    let mut held: VecDeque<Report> = VecDeque::new();
    loop {
        if STOP.swap(false, Ordering::SeqCst) {
            stopped = true;
        }
        if stopped && attach.is_some() {
            // A program that was running before the session goes on running after it.
            break;
        }
        if stopped {
            match events.as_ref().filter(|_| !events_gone) {
                Some(events) => {
                    let by = *stop_by.get_or_insert_with(|| Instant::now() + STOP_WAIT);
                    // Enough is kept for the sandbox's last reports and the write-up.
                    let events_by = by - Duration::from_secs(2);
                    if let Some(status) = recorder.end_all() {
                        root_status = Some(status);
                    }
                    // What happened up to now, the ends just made included, has come once a marker started now has.
                    let mut late = Vec::new();
                    let settled = settle(events, events_by.saturating_duration_since(Instant::now()), |event| late.push(event)).unwrap_or(false);
                    for event in late {
                        recorder.kernel(event);
                    }
                    // Something the events told of only now, started before the stop by a process that had already
                    // ended (so no lookup found it), is ended in another round, while there is time.
                    let unended = recorder.live().iter().any(|pid| !recorder.ended_by_stop.contains(pid));
                    if !(unended && Instant::now() < events_by) {
                        if !settled {
                            eprintln!("observe-run: the system's events didn't catch up with the stop in time; ends they didn't tell are written as unknown");
                        }
                        for pid in recorder.live() {
                            recorder.exited(pid, if pid == child { root_status } else { None }, now_ns());
                        }
                    }
                }
                // The event reader ended mid-session: nothing tells of the processes' ends any more, so a pid known
                // only from the events may by now belong to another program. Only what is confirmed ours is killed,
                // and every end is written now.
                None if events.is_some() => root_status = recorder.end_without_events(root_status, reap),
                None => {
                    for pid in recorder.live() {
                        // SAFETY: a plain call. A pid that is already gone is refused harmlessly: the kernel tells of
                        // each end at once here, so a live pid is still the process it was.
                        unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
                    }
                }
            }
        }
        let round_until = Instant::now() + Duration::from_millis(20);
        match &events {
            // At most 20 ms a round, however busy the stream: it tells its place every few milliseconds, and a round
            // that lasted until it fell quiet never got back to the stop (an attached session stopped then came back
            // `lost`, killed at `observe_stop`'s 15 s).
            Some(events) if !events_gone => loop {
                let wait = round_until.saturating_duration_since(Instant::now());
                match if recorder.pending.is_empty() { events.events.recv_timeout(wait) } else { events.events.try_recv().map_err(|_| RecvTimeoutError::Timeout) } {
                    Ok(event) => recorder.kernel(event),
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => {
                        eprintln!("observe-run: the system's event reader ended; only the target's own end is known from here on");
                        events_gone = true;
                        break;
                    }
                }
                if recorder.pending.len() >= 512 || Instant::now() >= round_until {
                    break;
                }
            },
            Some(_) => {
                // Nothing tells of the processes any more: the target's own end is all there is to wait for.
                std::thread::sleep(Duration::from_millis(20));
                if let Some(status) = reap() {
                    recorder.exited(child, Some(status), now_ns());
                    for pid in recorder.live() {
                        recorder.exited(pid, None, now_ns());
                    }
                }
            }
            None => {
                recorder.kernel_events(Duration::from_millis(20));
            }
        }
        if let Some(log) = &log {
            while let Ok(report) = log.reports.try_recv() {
                held.push_back(report);
            }
            // With the system's events, a report waits until those have passed its moment, so the process it names
            // is known; never long, though, in case nothing else is happening on the machine.
            let now = now_ns();
            while held.front().is_some_and(|report| !recorder.by_events || report.time_ns <= recorder.clock || now.saturating_sub(report.time_ns) > 500_000_000) {
                recorder.report(held.pop_front().expect("checked"));
            }
        }
        recorder.tell_crashes(false);
        recorder.flush();
        if !recorder.live().is_empty() {
            continue;
        }
        // Everything known has ended. With the system's events nothing more is waited for: they are one ordered
        // stream, so whatever a known process did, the starts of its children included, came before its own end, and
        // what comes after is about processes that ended or were never ours, which `kernel` leaves out (bugs.md,
        // 2026-12-06). The sandbox's reports are another stream, which runs behind: what it still holds may name a
        // process nobody saw.
        if let Some(log) = &log {
            if let Ok(pid) = marker() {
                recorder.ignored.insert(pid);
                let wait = stop_by.map_or(Duration::from_secs(5), |by| by.saturating_duration_since(Instant::now()).clamp(Duration::from_millis(500), Duration::from_secs(5)));
                let until = Instant::now() + wait;
                while let Ok(report) = log.reports.recv_timeout(until.saturating_duration_since(Instant::now())) {
                    if report.pid == pid {
                        break;
                    }
                    held.push_back(report);
                }
            }
            for report in held.drain(..) {
                recorder.report(report);
            }
        }
        if recorder.live().is_empty() {
            break;
        }
    }
    // The system writes its report on a crash a moment after it; the session waits for it, up to a few seconds.
    while !recorder.crashes.is_empty() && recorder.crashes.iter().any(|crash| Instant::now() < crash.until) {
        recorder.tell_crashes(false);
        std::thread::sleep(Duration::from_millis(100));
    }
    recorder.tell_crashes(true);
    // Our own child: taking its status lets the system forget it. It is also the last word on how the target
    // ended, should the event that told of its end have been lost on the way, or have come before the end was
    // complete: the system can tell of an exit a moment before the status can be taken, so it is waited for.
    let reaped = if attach.is_some() {
        None
    } else {
        let until = Instant::now() + Duration::from_secs(2);
        loop {
            let mut status = 0;
            // SAFETY: asks about our own child without waiting; status is a local.
            let taken = unsafe { libc::waitpid(child as libc::pid_t, &mut status, libc::WNOHANG) };
            if taken == child as libc::pid_t {
                break Some(status);
            }
            // Below zero: already taken, by the kernel's own end event.
            if taken < 0 || Instant::now() > until {
                break None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    if !(stopped && attach.is_some()) {
        recorder.finish();
    }
    if let (true, Some(status)) = (recorder.outcome.is_null(), reaped.or(root_status)) {
        recorder.outcome = if libc::WIFEXITED(status) { json!({ "exit_code": libc::WEXITSTATUS(status) }) } else { json!({ "signal": signal_name(libc::WTERMSIG(status)) }) };
    }
    if recorder.outcome.is_null() && reaped.or(root_status).is_none() && stopped && attach.is_none() {
        // A stopped session whose target nothing has told the end of: it is ended now, and its own status read, so
        // the answer is what really happened, not a guess.
        // SAFETY: plain calls on our own child; a pid that is already gone is refused harmlessly.
        unsafe { libc::kill(child as libc::pid_t, libc::SIGKILL) };
        let until = Instant::now() + Duration::from_secs(1);
        loop {
            let mut status = 0;
            // SAFETY: asks about our own child without waiting; status is a local.
            let taken = unsafe { libc::waitpid(child as libc::pid_t, &mut status, libc::WNOHANG) };
            if taken == child as libc::pid_t {
                recorder.outcome = if libc::WIFEXITED(status) { json!({ "exit_code": libc::WEXITSTATUS(status) }) } else { json!({ "signal": signal_name(libc::WTERMSIG(status)) }) };
            }
            if taken != 0 || Instant::now() > until {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    recorder.flush();
    let source = if recorder.by_events { "system events" } else { "sandbox reports" };
    let mut state = json!({ "state": if stopped { "stopped" } else { "exited" }, "pid": child, "events": recorder.written, "source": source });
    if recorder.by_events {
        state["events_lost"] = json!(recorder.lost);
    }
    if let Some(error) = events_error {
        state["source_error"] = json!(error);
    }
    if attach.is_some() {
        state["attached"] = json!(true);
    }
    drop(events);
    drop(log);
    if let Some(how) = recorder.outcome.as_object() {
        for (name, value) in how {
            state[name] = value.clone();
        }
    }
    write_state(directory, &state);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observe::mac_events::parse_event;

    fn recorder(root: u32) -> Recorder {
        let request: Request = serde_json::from_value(json!({"argv": ["x"], "cwd": null, "env": [], "syscalls": "off", "allow": [], "guard": []})).unwrap();
        let mut recorder = Recorder {
            store: Store::in_memory().unwrap(),
            pending: Vec::new(),
            request,
            processes: HashMap::new(),
            ignored: HashSet::new(),
            arguments: HashMap::new(),
            queue: -1,
            reported: HashSet::new(),
            written: 0,
            root,
            root_has_run: true,
            by_events: true,
            clock: 0,
            lost: 0,
            ended_by_stop: HashSet::new(),
            outcome: Value::Null,
            crashes: Vec::new(),
            caught: None,
            stacks: HashMap::new(),
            through_launcher: false,
        };
        let started_ns = look(root).map_or(0, |seen| seen.started_ns);
        recorder.processes.insert(root, Process { name: "x".into(), parent: Some(1), live: true, introduced: true, ended: false, started_ns, last_ns: 0, forks: VecDeque::new(), last_was_fork: false });
        recorder
    }

    /// An event as `eslogger` writes it, cut to the fields the recorder uses: `who` did `kind`.
    fn event(number: u64, kind: &str, body: &str, who: u32) -> Kernel {
        let line = format!(
            r#"{{"event":{{"{kind}":{body}}},"time":"2026-12-05T21:31:04.082785130Z","thread":{{"thread_id":77}},"process":{{"audit_token":{{"pid":{who}}},"ppid":1}},"global_seq_num":{number}}}"#
        );
        parse_event(&line).unwrap()
    }

    #[test]
    fn once_every_known_process_has_ended_later_system_events_add_nothing() {
        let mut recorder = recorder(10);
        let open = r#"{"fflag":1,"file":{"path":"\/etc\/hosts"}}"#;
        recorder.kernel(event(1, "fork", r#"{"child":{"audit_token":{"pid":11}}}"#, 10));
        recorder.kernel(event(2, "open", open, 11));
        recorder.kernel(event(3, "exit", r#"{"stat":0}"#, 11));
        recorder.kernel(event(4, "exit", r#"{"stat":0}"#, 10));
        assert!(recorder.live().is_empty());
        let ops: Vec<(u32, String)> = recorder.pending.iter().map(|event| (event.pid, event.op.clone())).collect();
        assert_eq!(ops, [(11, "start".to_string()), (11, "read".to_string()), (11, "exit".to_string()), (10, "exit".to_string())]);
        // What a stream that runs behind still brings: the ended processes again, a start by one of them, a
        // program never ours, a start under an ended parent.
        recorder.kernel(event(5, "open", open, 11));
        recorder.kernel(event(6, "fork", r#"{"child":{"audit_token":{"pid":13}}}"#, 10));
        recorder.kernel(event(7, "exit", r#"{"stat":9}"#, 10));
        recorder.kernel(event(8, "exec", r#"{"args":["y"],"target":{"executable":{"path":"\/bin\/y"}}}"#, 12));
        recorder.kernel(event(9, "open", open, 500));
        assert_eq!(recorder.pending.len(), ops.len(), "nothing more is written: {:?}", recorder.pending);
        assert_eq!(recorder.processes.len(), 2, "and nothing more is followed");
        assert!(recorder.live().is_empty());
    }

    /// A stop ends what the target started even when the system's events haven't told of it yet, confirms each end
    /// itself, and leaves alone a process that only has the number of one that ended.
    #[test]
    fn a_stop_ends_what_the_events_have_not_told_of_yet_and_nothing_else() {
        // The target has started two programs that sleep; the session knows only the target.
        let mut target = Command::new("/bin/sh").args(["-c", "/bin/sleep 60 & /bin/sleep 61 & wait"]).stdin(Stdio::null()).spawn().unwrap();
        let root = target.id();
        let until = Instant::now() + Duration::from_secs(10);
        while children(root).len() < 2 {
            assert!(Instant::now() < until, "the target didn't start its programs");
            std::thread::sleep(Duration::from_millis(10));
        }
        let started = children(root);
        // Another program, not ours, runs under a number the session knew for one of its own that has ended.
        let mut stranger = Command::new("/bin/sleep").arg("62").spawn().unwrap();
        let mut recorder = recorder(root);
        let process = Process { name: "old".into(), parent: Some(root), live: true, introduced: true, ended: false, started_ns: 1, last_ns: 0, forks: VecDeque::new(), last_was_fork: false };
        recorder.processes.insert(stranger.id(), process);

        let began = Instant::now();
        let status = recorder.end_all();
        assert!(began.elapsed() < Duration::from_secs(2), "{:?}", began.elapsed());
        assert_eq!(status.map(|status| libc::WTERMSIG(status)), Some(libc::SIGKILL), "the target's own status, taken");
        for pid in &started {
            // A child handed to the system once its parent died is taken by it at once; until then it is a zombie.
            assert!(look(*pid).is_none_or(|seen| seen.zombie), "{pid} ended");
            assert!(recorder.processes.contains_key(pid) && recorder.ended_by_stop.contains(pid), "{pid} known and ended by the stop");
        }
        assert!(stranger.try_wait().unwrap().is_none(), "the stranger runs on");
        assert!(recorder.ended_by_stop.contains(&stranger.id()), "and is taken as ended");
        let _ = stranger.kill();
        let _ = stranger.wait();
        // Its fork event comes later: the start is written then, once.
        let child = started[0];
        recorder.kernel(event(1, "fork", &format!(r#"{{"child":{{"audit_token":{{"pid":{child}}}}}}}"#), root));
        recorder.kernel(event(2, "fork", &format!(r#"{{"child":{{"audit_token":{{"pid":{child}}}}}}}"#), root));
        let starts = recorder.pending.iter().filter(|event| event.pid == child && event.op == "start").count();
        assert_eq!(starts, 1);
        // Its status was taken by the stop: this only tells the type so.
        let _ = target.wait();
    }

    /// A number given again to a new child of the target, after the process that had it ended, is a new process: its
    /// start is written, its events are kept, and a stop ends it.
    #[test]
    fn a_number_given_again_to_a_new_child_is_a_new_process() {
        let mut target = Command::new("/bin/sh").args(["-c", "/bin/sleep 60 & wait"]).stdin(Stdio::null()).spawn().unwrap();
        let root = target.id();
        let until = Instant::now() + Duration::from_secs(10);
        while children(root).is_empty() {
            assert!(Instant::now() < until, "the target didn't start its program");
            std::thread::sleep(Duration::from_millis(10));
        }
        let child = children(root)[0];
        let mut recorder = recorder(root);
        // The number was an earlier child's, which has ended.
        recorder.kernel(event(1, "fork", &format!(r#"{{"child":{{"audit_token":{{"pid":{child}}}}}}}"#), root));
        recorder.kernel(event(2, "exit", r#"{"stat":0}"#, child));
        // The new child under the same number: through the events, then by the stop's lookup.
        recorder.kernel(event(3, "fork", &format!(r#"{{"child":{{"audit_token":{{"pid":{child}}}}}}}"#), root));
        let starts = recorder.pending.iter().filter(|event| event.pid == child && event.op == "start").count();
        assert_eq!(starts, 2, "its start is written: {:?}", recorder.pending);
        assert!(recorder.live().contains(&child), "it is followed");
        recorder.kernel(event(4, "open", r#"{"fflag":1,"file":{"path":"\/etc\/hosts"}}"#, child));
        assert!(recorder.pending.iter().any(|event| event.pid == child && event.op == "read"), "its events are kept");
        // A stop's lookup finds it too when the events haven't told of it: the old entry is ended.
        recorder.kernel(event(5, "exit", r#"{"stat":0}"#, child));
        recorder.ended_by_stop.insert(child);
        let status = recorder.end_all();
        std::thread::sleep(Duration::from_millis(200));
        let gone = look(child).is_none_or(|seen| seen.zombie);
        let _ = Command::new("/bin/kill").args(["-9", &child.to_string()]).status();
        assert!(gone, "the stop ended it");
        assert_eq!(status.map(|status| libc::WTERMSIG(status)), Some(libc::SIGKILL));
        let _ = target.wait();
    }

    /// The Reviewer's case on #76: the event reader ended mid-session, and a number the session knew from the events
    /// now belongs to another program. The stop must leave that one alone, still end the target, and leave nothing live.
    #[test]
    fn a_stop_after_the_event_reader_ended_kills_only_what_is_ours() {
        let mut target = Command::new("/bin/sleep").arg("60").stdin(Stdio::null()).spawn().unwrap();
        let root = target.id();
        let mut stranger = Command::new("/bin/sleep").arg("62").spawn().unwrap();
        let mut recorder = recorder(root);
        let process = Process { name: "old".into(), parent: Some(root), live: true, introduced: true, ended: false, started_ns: 1, last_ns: 0, forks: VecDeque::new(), last_was_fork: false };
        recorder.processes.insert(stranger.id(), process);

        let status = recorder.end_without_events(None, || None);
        // A signal lands as the process next runs.
        std::thread::sleep(Duration::from_millis(200));
        let ran_on = stranger.try_wait().unwrap().is_none();
        let _ = stranger.kill();
        let _ = stranger.wait();
        assert!(ran_on, "the stranger runs on");
        assert!(recorder.live().is_empty(), "every end is written: {:?}", recorder.live());
        let status = status.or_else(|| target.try_wait().unwrap().map(std::os::unix::process::ExitStatusExt::into_raw));
        assert_eq!(status.map(|status| libc::WTERMSIG(status)), Some(libc::SIGKILL), "the target was killed");
    }

    #[test]
    fn a_report_line_is_read() {
        let line = r#"{"timestamp":"2026-11-11 15:13:15.373124+0100","eventMessage":"Sandbox: cat(9451) allow file-read-data /private/tmp/a file.txt","processID":0}"#;
        let report = parse_line(line).unwrap();
        assert_eq!((report.name.as_str(), report.pid, report.op.as_str(), report.what.as_str()), ("cat", 9451, "file-read-data", "/private/tmp/a file.txt"));
        // 2026-11-11 14:13:15 UTC.
        assert_eq!(report.time_ns, 1_794_406_395_373_124_000);
        assert_eq!(parse_message("Sandbox: My App (beta)(12) allow process-fork"), Some(("My App (beta)".into(), 12, "process-fork".into(), String::new())));
        assert_eq!(parse_message("Sandbox: nc(7) allow network-outbound remote:*:9").unwrap().3, "remote:*:9");
        assert_eq!(parse_message("1 duplicate report for Sandbox: sh(9450) allow file-read-data /bin/sh"), None);
        assert_eq!(parse_message("Sandbox: WindowManager(1159) deny(1) syscall-unix 494"), None);
    }

    #[test]
    fn a_marker_that_arrives_after_newer_ones_were_started_still_counts() {
        // Events run 700 ms behind, longer than the wait between markers: the first marker's event comes when
        // the third has been started.
        let (sender, events) = mpsc::channel();
        let mut next = 0;
        let start = || {
            next += 1;
            let (sender, pid) = (sender.clone(), next);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(700));
                let _ = sender.send(pid);
            });
            Ok(pid)
        };
        let mut before = Vec::new();
        let arrived = await_marker(&events, Duration::from_secs(3), Duration::from_millis(300), start, |pid, markers| markers.contains(pid), |other| before.push(other));
        assert!(arrived.unwrap());
        assert!(before.is_empty(), "{before:?}");
        // None comes: false at the end of the wait. A reader that ended: an error.
        let (_quiet, nothing) = mpsc::channel::<u32>();
        assert!(!await_marker(&nothing, Duration::from_millis(400), Duration::from_millis(100), || Ok(1), |pid, markers| markers.contains(pid), |_| {}).unwrap());
        let (gone, ended) = mpsc::channel::<u32>();
        drop(gone);
        assert!(await_marker(&ended, Duration::from_secs(1), Duration::from_millis(100), || Ok(1), |pid, markers| markers.contains(pid), |_| {}).is_err());
    }

    #[test]
    fn names_cut_short_still_match() {
        assert!(same_name("mc-test-target", "mc-test-target"));
        assert!(same_name("com.apple.WebKit.Networking", "com.apple.WebKi"));
        assert!(!same_name("cat", "ca"));
    }
}
