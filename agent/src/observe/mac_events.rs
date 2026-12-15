//! The system's Endpoint Security events on macOS, read by one `eslogger` for the whole machine.
//!
//! `eslogger` tells of every process on the machine, thousands of events a second while builds run. When every
//! session ran its own, a dozen sessions meant a dozen readers of the same stream, and on a busy machine they all fell
//! seconds behind (bugs.md, 2026-12-05). Now the first session that needs the events starts a reader (`mc-agent
//! observe-events`), which runs `eslogger` once and serves every session through a socket only this user can open:
//! each session says which processes it follows, and is sent only the events about them, plus a line now and then
//! with the stream's place and time. The reader ends itself a while after its last session has gone, and makes sure
//! its `eslogger` has ended.
//!
//! The socket's name carries a fingerprint of this file, so a session is only ever served by a reader that works
//! exactly as its own would; a build with other reading code starts a reader of its own.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

const EVENT_TYPES: [&str; 13] = ["exec", "fork", "exit", "open", "close", "create", "unlink", "rename", "truncate", "link", "setmode", "uipc_connect", "uipc_bind"];

/// How long the reader stays once its last session has gone: sessions often come one after another.
const IDLE: Duration = Duration::from_secs(30);

/// How often, at most, a session is told the stream's place when nothing in it is about its processes.
const TICK_EVERY: Duration = Duration::from_millis(10);

/// Lines held for a session that reads too slowly; past that its lines are dropped, and counted as lost.
const QUEUE: usize = 50_000;

/// `2026-11-11 15:13:15.373124+0100`, as the log writes it, in nanoseconds since 1970.
pub fn parse_time(text: &str) -> Option<u64> {
    let (date, rest) = text.split_once(' ')?;
    let zone_at = rest.rfind(['+', '-'])?;
    let (clock, zone) = rest.split_at(zone_at);
    let mut date = date.split('-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let (whole, fraction) = clock.split_once('.').unwrap_or((clock, ""));
    let mut clock = whole.split(':').map(|part| part.parse::<i64>().ok());
    let (hour, minute, second) = (clock.next()??, clock.next()??, clock.next()??);
    let nanoseconds = format!("{fraction:0<9}").get(..9)?.parse::<i64>().ok()?;
    let offset = {
        let digits = zone.get(1..5)?;
        let minutes = digits[..2].parse::<i64>().ok()? * 60 + digits[2..].parse::<i64>().ok()?;
        if zone.starts_with('-') { -minutes } else { minutes }
    };
    // Days since 1970 for a date of the usual calendar.
    let (year, month) = if month <= 2 { (year - 1, month + 9) } else { (year, month - 3) };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * month + 2) / 5 + day - 1;
    let days = era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468;
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second - offset * 60;
    u64::try_from(seconds * 1_000_000_000 + nanoseconds).ok()
}

/// One Endpoint Security event, as `eslogger` writes it, or only the stream's place (`kind` empty, `pid` 0).
pub struct Kernel {
    pub time_ns: u64,
    pub pid: u32,
    pub tid: u32,
    pub kind: String,
    pub body: Value,
    /// How many events the stream had lost by then, of those this session could have been sent.
    pub lost: u64,
}

pub fn parse_event(line: &str) -> Option<Kernel> {
    let mut entry: Value = serde_json::from_str(line).ok()?;
    let time_ns = parse_time(&entry["time"].as_str()?.replace('T', " ").replace('Z', "+0000"))?;
    let (kind, body) = entry["event"].as_object_mut()?.iter_mut().next().map(|(kind, body)| (kind.clone(), body.take()))?;
    Some(Kernel { time_ns, pid: entry["process"]["audit_token"]["pid"].as_u64()? as u32, tid: entry["thread"]["thread_id"].as_u64().unwrap_or(0) as u32, kind, body, lost: 0 })
}

/// The numbers that follow `key` in a line (`"pid":` → every pid it names), found without parsing it.
fn numbers_after<'a>(line: &'a str, key: &'a str) -> impl Iterator<Item = u64> + 'a {
    line.match_indices(key).filter_map(move |(at, _)| {
        let rest = &line[at + key.len()..];
        rest[..rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len())].parse().ok()
    })
}

/// What the reader takes from one line of `eslogger`, once for every session. A line is parsed in full only when it
/// tells of a process starting or ending, a small part of the stream; of the rest only the pids it names, its number
/// and its time are picked out (a full parse of each was more than a test build could do while the machine is busy,
/// bugs.md, 2026-11-26).
pub struct Line {
    /// The event's number among all the reader was sent: a jump means some were lost.
    pub number: u64,
    pub time_ns: u64,
    pids: Vec<u32>,
    /// A fork, exec or exit.
    process: Option<Kernel>,
}

pub fn read(line: &str) -> Option<Line> {
    let process_event = ["fork", "exec", "exit"].iter().any(|kind| line.contains(&format!(r#""event":{{"{kind}":"#)));
    let process = if process_event { parse_event(line) } else { None };
    let number = numbers_after(line, r#""global_seq_num":"#).next();
    let time = line.split_once(r#""time":""#).and_then(|(_, rest)| rest.split_once('"')).and_then(|(time, _)| parse_time(&time.replace('T', " ").replace('Z', "+0000")));
    let (number, time_ns) = match (number, time) {
        (Some(number), Some(time)) => (number, time),
        // A line the quick reading can't place is read in full.
        _ => {
            let entry: Value = serde_json::from_str(line).ok()?;
            (entry["global_seq_num"].as_u64().unwrap_or(0), parse_event(line)?.time_ns)
        }
    };
    let pids = numbers_after(line, r#""pid":"#).filter_map(|pid| u32::try_from(pid).ok()).collect();
    Some(Line { number, time_ns, pids, process })
}

/// Whether a session that follows `wanted` is sent this line: when it names a wanted process, as the one acting, its
/// parent or a child it made. `wanted` grows with what a wanted process starts and loses what ends.
pub fn wants(line: &Line, wanted: &mut HashSet<u32>) -> bool {
    let named = line.pids.iter().any(|pid| wanted.contains(pid));
    if let Some(event) = &line.process {
        match event.kind.as_str() {
            "fork" if wanted.contains(&event.pid) => {
                if let Some(child) = event.body["child"]["audit_token"]["pid"].as_u64() {
                    wanted.insert(child as u32);
                }
            }
            // A program started with posix_spawn has no fork event: it is wanted when its parent is.
            "exec" if named => {
                wanted.insert(event.pid);
            }
            "exit" => {
                wanted.remove(&event.pid);
            }
            _ => {}
        }
    }
    named
}

/// The place in the stream, as a session is told it: `T number time lost`.
fn tick(number: u64, time_ns: u64, lost: u64) -> String {
    format!("T {number} {time_ns} {lost}\n")
}

fn parse_tick(line: &str) -> Option<Kernel> {
    let mut words = line.strip_prefix("T ")?.split(' ').map(|word| word.parse::<u64>().ok());
    let (_number, time_ns, lost) = (words.next()??, words.next()??, words.next()??);
    Some(Kernel { time_ns, pid: 0, tid: 0, kind: String::new(), body: Value::Null, lost })
}

// ------------------------------------------------------------------------------------------------ where it is

/// This file's own text: a reader serves only sessions built from the same.
const SOURCE: &[u8] = include_bytes!("mac_events.rs");

const fn fingerprint(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut at = 0;
    while at < bytes.len() {
        hash ^= bytes[at] as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
        at += 1;
    }
    hash
}

/// This user's own temporary folder (only they can open it), whatever the environment says.
fn user_temp() -> PathBuf {
    let mut buffer = vec![0u8; 1024];
    // SAFETY: the buffer is ours and its length is given; the call writes at most that, ending with a zero.
    let size = unsafe { libc::confstr(libc::_CS_DARWIN_USER_TEMP_DIR, buffer.as_mut_ptr().cast(), buffer.len()) };
    if size > 1 && size <= buffer.len() {
        return PathBuf::from(OsStr::from_bytes(&buffer[..size - 1]));
    }
    std::env::temp_dir()
}

pub fn socket_path() -> PathBuf {
    user_temp().join(format!("mc-events-{:012x}.sock", fingerprint(SOURCE) >> 16))
}

// ------------------------------------------------------------------------------------------------ the reader

struct Client {
    wanted: HashSet<u32>,
    lines: SyncSender<String>,
    gone: Arc<AtomicBool>,
    /// The stream's lost count when the session came, and the session's own lines dropped since.
    lost_before: u64,
    dropped: u64,
    told: Instant,
}

/// Serves the machine's sessions until none has come for a while (`mc-agent observe-events SOCKET`). Returns at once
/// when another reader already serves.
pub fn serve(socket: &Path) -> io::Result<()> {
    let lock = File::options().create(true).truncate(false).write(true).open(socket.with_extension("lock"))?;
    // SAFETY: a plain call on a file we hold open. The kernel lets go of the lock when this process ends, however.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Ok(());
    }
    let _ = fs::remove_file(socket);
    // Made 0600 from the start: between a bind and a later chmod another user could connect, were the folder shared.
    // SAFETY: plain calls; only this process's file-creation mask changes, and it is put back at once.
    let mask = unsafe { libc::umask(0o177) };
    let bound = UnixListener::bind(socket);
    unsafe { libc::umask(mask) };
    let listener = bound?;
    fs::set_permissions(socket, fs::Permissions::from_mode(0o600))?;
    // A process group of its own: eslogger leaves out what its own group does, and no session's target is in it.
    let mut eslogger = Command::new("sudo").args(["-n", "/usr/bin/eslogger"]).args(EVENT_TYPES).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::inherit()).process_group(0).spawn()?;
    let output = eslogger.stdout.take().expect("piped");
    let clients: Arc<Mutex<Vec<Client>>> = Arc::default();
    let ended = Arc::new(AtomicBool::new(false));
    let lost = Arc::new(Mutex::new(0u64));
    {
        let (clients, ended, lost) = (clients.clone(), ended.clone(), lost.clone());
        std::thread::spawn(move || {
            hand_out(BufReader::new(output), &clients, &lost);
            ended.store(true, Ordering::SeqCst);
        });
    }
    listener.set_nonblocking(true)?;
    let mut idle_since = Some(Instant::now());
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                if let Err(error) = welcome(stream, &clients, *lost.lock().unwrap()) {
                    eprintln!("observe-events: a session couldn't be served: {error}");
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(20)),
            Err(error) => {
                eprintln!("observe-events: {error}");
                break;
            }
        }
        let mut clients = clients.lock().unwrap();
        clients.retain(|client| !client.gone.load(Ordering::SeqCst));
        idle_since = if clients.is_empty() { Some(idle_since.unwrap_or_else(Instant::now)) } else { None };
        if ended.load(Ordering::SeqCst) {
            eprintln!("observe-events: eslogger ended");
            break;
        }
        if idle_since.is_some_and(|since| since.elapsed() >= IDLE) {
            break;
        }
    }
    // No session can come any more; those still here are let go (their streams end), and eslogger ended for sure.
    let _ = fs::remove_file(socket);
    drop(listener);
    clients.lock().unwrap().clear();
    // A session that comes from here on starts a reader of its own at once, rather than wait out this one's end.
    drop(lock);
    if !end(&mut eslogger) {
        eprintln!("observe-events: eslogger (process group {}) didn't end", eslogger.id());
    }
    Ok(())
}

/// Takes in a new session: it is greeted, then reads `+pid` lines, the processes it follows.
fn welcome(stream: UnixStream, clients: &Arc<Mutex<Vec<Client>>>, lost: u64) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    let (lines, queued) = mpsc::sync_channel::<String>(QUEUE);
    let gone = Arc::new(AtomicBool::new(false));
    lines.try_send("H\n".into()).map_err(|_| io::Error::other("queue"))?;
    let writer = stream.try_clone()?;
    {
        let gone = gone.clone();
        std::thread::spawn(move || {
            let mut out = BufWriter::new(&writer);
            let mut write = || -> io::Result<()> {
                while let Ok(line) = queued.recv() {
                    out.write_all(line.as_bytes())?;
                    while let Ok(line) = queued.try_recv() {
                        out.write_all(line.as_bytes())?;
                    }
                    out.flush()?;
                }
                Ok(())
            };
            let _ = write();
            gone.store(true, Ordering::SeqCst);
            let _ = writer.shutdown(Shutdown::Both);
        });
    }
    let id = Arc::as_ptr(&gone) as usize;
    clients.lock().unwrap().push(Client { wanted: HashSet::new(), lines, gone: gone.clone(), lost_before: lost, dropped: 0, told: Instant::now() });
    let clients = clients.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(&stream).lines().map_while(Result::ok) {
            let Some(pid) = line.strip_prefix('+').and_then(|pid| pid.parse::<u32>().ok()) else { continue };
            if let Some(client) = clients.lock().unwrap().iter_mut().find(|client| Arc::as_ptr(&client.gone) as usize == id) {
                client.wanted.insert(pid);
            }
        }
        gone.store(true, Ordering::SeqCst);
        let _ = stream.shutdown(Shutdown::Both);
    });
    Ok(())
}

/// Reads `eslogger` to its end and hands each session what is about its processes.
fn hand_out(output: impl BufRead, clients: &Mutex<Vec<Client>>, lost: &Mutex<u64>) {
    let mut last_number: Option<u64> = None;
    for text in output.lines().map_while(Result::ok) {
        let Some(line) = read(&text) else { continue };
        let lost_now = {
            let mut lost = lost.lock().unwrap();
            if let Some(last) = last_number.replace(line.number) {
                *lost += line.number.saturating_sub(last + 1);
            }
            *lost
        };
        for client in clients.lock().unwrap().iter_mut() {
            let lost = lost_now - client.lost_before + client.dropped;
            if wants(&line, &mut client.wanted) {
                let mut sent = text.clone();
                sent.push('\n');
                if let Err(TrySendError::Full(_)) = client.lines.try_send(sent) {
                    client.dropped += 1;
                }
            } else if client.told.elapsed() >= TICK_EVERY && client.lines.try_send(tick(line.number, line.time_ns, lost)).is_ok() {
                client.told = Instant::now();
            }
        }
    }
}

/// Ends `eslogger` (it runs as root, so only root can signal it), first asked, then made to, and says whether its
/// whole process group is gone.
fn end(eslogger: &mut Child) -> bool {
    let group = eslogger.id() as libc::pid_t;
    // SAFETY: signal 0 sends nothing; it asks whether any process of the group is left. EPERM: one is, run as root.
    let group_gone = || unsafe { libc::kill(-group, 0) } == -1 && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
    for signal in ["-TERM", "-KILL"] {
        let quiet = |command: &mut Command| command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        let _ = quiet(Command::new("sudo").args(["-n", "/bin/kill", signal, "--", &format!("-{group}")]));
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            if !matches!(eslogger.try_wait(), Ok(None)) && group_gone() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    false
}

// ------------------------------------------------------------------------------------------------ a session's side

/// A session's share of the machine's events.
pub struct Events {
    stream: UnixStream,
    pub events: Receiver<Kernel>,
}

impl Events {
    /// Joins the machine's reader, starting it when there is none, and follows `wanted` and what they start.
    pub fn start(wanted: &[u32]) -> io::Result<Events> {
        let socket = socket_path();
        let until = Instant::now() + Duration::from_secs(10);
        let mut started: Option<Instant> = None;
        let stream = loop {
            if let Ok(mut stream) = UnixStream::connect(&socket) {
                // A reader that is closing down takes the call but never greets: then a new one is started.
                stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                let mut greeting = [0u8; 2];
                if stream.read_exact(&mut greeting).is_ok() && &greeting == b"H\n" {
                    stream.set_read_timeout(None)?;
                    break stream;
                }
            } else if started.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)) {
                start_reader(&socket)?;
                started = Some(Instant::now());
            }
            if Instant::now() >= until {
                return Err(io::Error::other("the machine's reader of the system's events didn't start"));
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let events = Events { stream: stream.try_clone()?, events: listen(stream)? };
        events.want(wanted)?;
        Ok(events)
    }

    /// Follows these processes too, and what they start from here on.
    pub fn want(&self, pids: &[u32]) -> io::Result<()> {
        let text: String = pids.iter().map(|pid| format!("+{pid}\n")).collect();
        (&self.stream).write_all(text.as_bytes())
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        // The reader and its eslogger are the machine's: leaving is all a session does.
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

fn listen(stream: UnixStream) -> io::Result<Receiver<Kernel>> {
    let (sender, events) = mpsc::channel();
    std::thread::spawn(move || {
        let mut lost = 0;
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            let event = match parse_tick(&line) {
                Some(tick) => {
                    lost = tick.lost;
                    tick
                }
                None => match parse_event(&line) {
                    Some(event) => Kernel { lost, ..event },
                    None => continue,
                },
            };
            if sender.send(event).is_err() {
                break;
            }
        }
    });
    Ok(events)
}

/// Starts the machine's reader: this same program, on its own, so it outlives the session that started it.
fn start_reader(socket: &Path) -> io::Result<()> {
    let log = File::create(socket.with_extension("log"))?;
    Command::new(std::env::current_exe()?).arg("observe-events").arg(socket).stdin(Stdio::null()).stdout(Stdio::null()).stderr(log).process_group(0).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_in_any_zone() {
        assert_eq!(parse_time("1970-01-01 00:00:00.000000+0000"), Some(0));
        assert_eq!(parse_time("1970-01-01 01:00:01.5+0100"), Some(1_500_000_000));
        assert_eq!(parse_time("2024-02-29 23:59:59.000001-0800"), Some(1_709_279_999_000_001_000));
        assert_eq!(parse_time("not a time"), None);
    }

    /// An event as `eslogger` writes it, cut to the fields the reader uses: `who` did `kind`, `parent` started it.
    pub fn es_line(number: u64, kind: &str, body: &str, who: u32, parent: u32) -> String {
        format!(
            r#"{{"event":{{"{kind}":{body}}},"time":"2026-12-05T21:31:04.082785130Z","thread":{{"thread_id":77}},"seq_num":0,"process":{{"audit_token":{{"euid":0,"pid":{who},"ruid":0}},"ppid":{parent},"parent_audit_token":{{"pid":{parent}}},"executable":{{"path":"\/bin\/x"}}}},"global_seq_num":{number}}}"#
        )
    }

    #[test]
    fn lines_of_other_processes_are_only_placed() {
        let mut wanted = HashSet::from([10]);
        let open = es_line(7, "open", r#"{"fflag":1,"file":{"path":"\/etc\/hosts"}}"#, 500, 1);
        let other = read(&open).unwrap();
        assert_eq!((other.number, other.time_ns), (7, parse_event(&open).unwrap().time_ns));
        assert!(other.process.is_none(), "not read in full");
        assert!(!wants(&other, &mut wanted));
        assert!(wants(&read(&es_line(8, "open", r#"{"fflag":1,"file":{"path":"\/etc\/hosts"}}"#, 10, 1)).unwrap(), &mut wanted));
        // A line the quick reading can't place is read in full.
        assert_eq!(read(&open.replace(r#""global_seq_num":7"#, r#""global_seq_num":"x""#)).unwrap().number, 0);
    }

    #[test]
    fn what_a_wanted_process_starts_is_wanted_until_it_ends() {
        let mut wanted = HashSet::from([10]);
        let mut sent = |number: u64, kind: &str, body: &str, who: u32, parent: u32| wants(&read(&es_line(number, kind, body, who, parent)).unwrap(), &mut wanted);
        assert!(!sent(1, "exec", r#"{"args":["x"],"target":{"executable":{"path":"\/bin\/x"}}}"#, 600, 1), "a start under another parent isn't ours");
        assert!(sent(2, "fork", r#"{"child":{"audit_token":{"pid":11}}}"#, 10, 1));
        // Started without a fork event of its own (posix_spawn): its parent is ours.
        assert!(sent(3, "exec", r#"{"args":["y"],"target":{"executable":{"path":"\/bin\/y"}}}"#, 12, 10));
        assert!(sent(4, "open", r#"{"fflag":1,"file":{"path":"\/a"}}"#, 12, 10));
        assert!(sent(5, "exit", r#"{"stat":0}"#, 11, 10), "its own end is sent");
        assert_eq!(wanted, HashSet::from([10, 12]), "a process that ended isn't wanted: its number may come back");
    }

    #[test]
    fn a_tick_reads_back() {
        let back = parse_tick(tick(9, 1_794_406_395_373_124_000, 3).trim_end()).unwrap();
        assert_eq!((back.time_ns, back.lost, back.pid, back.kind.as_str()), (1_794_406_395_373_124_000, 3, 0, ""));
        assert!(parse_tick("{\"event\":1}").is_none());
    }

    /// Two sessions share one reader: each gets the lines about its own processes and the stream's place, and what
    /// one reads slowly is lost for it alone.
    #[test]
    fn each_session_gets_what_is_about_its_own_processes() {
        let lines: Vec<String> = vec![
            es_line(1, "open", r#"{"fflag":1,"file":{"path":"\/a"}}"#, 10, 1),
            es_line(2, "open", r#"{"fflag":1,"file":{"path":"\/b"}}"#, 20, 1),
            // Two events never came: both sessions are told.
            es_line(5, "open", r#"{"fflag":1,"file":{"path":"\/c"}}"#, 30, 1),
        ];
        let clients = Mutex::new(Vec::new());
        let mut queues = Vec::new();
        for pid in [10, 20] {
            let (lines, queued) = mpsc::sync_channel(QUEUE);
            let told = Instant::now() - TICK_EVERY;
            clients.lock().unwrap().push(Client { wanted: HashSet::from([pid]), lines, gone: Arc::default(), lost_before: 0, dropped: 0, told });
            queues.push(queued);
        }
        let lost = Mutex::new(0);
        hand_out(io::Cursor::new(lines.join("\n")), &clients, &lost);
        assert_eq!(*lost.lock().unwrap(), 2);
        let got: Vec<Vec<String>> = queues.iter().map(|queue| queue.try_iter().collect()).collect();
        assert_eq!(got[0][0], format!("{}\n", lines[0]));
        assert!(got[0][1].starts_with("T 2 "), "{got:?}");
        assert_eq!(got[1][1], format!("{}\n", lines[1]));
        assert!(got[1][0].starts_with("T 1 "), "{got:?}");
        assert!(got.iter().all(|got| got.len() == 2), "the third line's place isn't told again so soon: {got:?}");
        assert_eq!(*clients.lock().unwrap().iter().map(|client| &client.dropped).max().unwrap(), 0);
    }
}
