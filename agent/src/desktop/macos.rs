//! macOS: pictures with the system's own `screencapture`, input with Core Graphics events, windows from the window
//! server's list, the clipboard with `pbcopy` and `pbpaste`. Positions are in points, as macOS counts them; a picture
//! of a dense display has more pixels than points, and the tools account for that.
//!
//! Two permissions, which only the user can grant in System Settings > Privacy & Security: Screen Recording (to see
//! other apps' windows in pictures, and their titles) and Accessibility (to send input and raise windows).

// The Objective-C helper's macros test a setting newer compilers don't know; that is theirs to fix.
#![allow(unexpected_cfgs)]

use std::ffi::c_void;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Instant;

use objc::runtime::Object;

use super::{Button, Desktop, DesktopError, Image, Key, Rect, Result, VirtualDesktop, WindowInfo, WindowState};

type Id = *mut Object;

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
struct Point {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CgRect {
    origin: Point,
    width: f64,
    height: f64,
}

// How the runtime describes these structures, so messages answering them are sent the right way.
unsafe impl objc::Encode for Point {
    fn encode() -> objc::Encoding {
        unsafe { objc::Encoding::from_str("{CGPoint=dd}") }
    }
}

unsafe impl objc::Encode for CgRect {
    fn encode() -> objc::Encoding {
        unsafe { objc::Encoding::from_str("{CGRect={CGPoint=dd}{CGSize=dd}}") }
    }
}

#[link(name = "AppKit", kind = "framework")]
extern "C" {}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGEventSourceSecondsSinceLastEventType(state: i32, kind: u32) -> f64;
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn CGMainDisplayID() -> u32;
    fn CGDisplayBounds(display: u32) -> CgRect;
    fn CGEventCreate(source: *const c_void) -> *mut c_void;
    fn CGEventGetLocation(event: *mut c_void) -> Point;
    fn CGEventCreateMouseEvent(source: *const c_void, kind: u32, at: Point, button: u32) -> *mut c_void;
    fn CGEventCreateKeyboardEvent(source: *const c_void, key: u16, down: bool) -> *mut c_void;
    fn CGEventCreateScrollWheelEvent(source: *const c_void, units: u32, wheels: u32, wheel1: i32, ...) -> *mut c_void;
    fn CGEventKeyboardSetUnicodeString(event: *mut c_void, length: usize, units: *const u16);
    fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventPost(tap: u32, event: *mut c_void);
    fn CGEventPostToPid(pid: i32, event: *mut c_void);
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> Id;
    fn AXUIElementCreateApplication(pid: i32) -> *mut c_void;
    fn AXUIElementCopyAttributeValue(element: *mut c_void, attribute: Id, value: *mut Id) -> i32;
    fn AXUIElementPerformAction(element: *mut c_void, action: Id) -> i32;
    fn AXUIElementSetAttributeValue(element: *mut c_void, attribute: Id, value: Id) -> i32;
    fn AXUIElementIsAttributeSettable(element: *mut c_void, attribute: Id, settable: *mut u8) -> i32;
    fn AXValueCreate(kind: u32, value: *const c_void) -> *mut c_void;
    fn AXUIElementCopyElementAtPosition(application: *mut c_void, x: f32, y: f32, element: *mut *mut c_void) -> i32;
    fn CFEqual(one: *const c_void, other: *const c_void) -> u8;
    fn AXUIElementSetMessagingTimeout(element: *mut c_void, seconds: f32) -> i32;
    fn AXValueGetValue(value: *const c_void, kind: u32, into: *mut c_void) -> bool;
    fn CFRelease(object: *const c_void);
}

const SHIFT: u64 = 0x2_0000;
const CONTROL: u64 = 0x4_0000;
const OPTION: u64 = 0x8_0000;
const COMMAND: u64 = 0x10_0000;

/// What has to be remembered between one tool call and the next: the modifier keys held, and the last click, so a
/// second click soon after in the same place is sent as the second of a double click.
struct Held {
    modifiers: u64,
    last_click: Option<(Instant, Point, Button, i64)>,
}

static HELD: Mutex<Held> = Mutex::new(Held { modifiers: 0, last_click: None });

pub struct MacDesktop;

/// Whether pictures can show other apps, and whether input can be sent.
pub fn permissions() -> (bool, bool) {
    // SAFETY: plain calls with no arguments.
    unsafe { (CGPreflightScreenCaptureAccess(), AXIsProcessTrusted()) }
}

/// The process macOS asks about for this one's permissions: the app (or program) that started it, unless that one
/// gave up the responsibility, as the Claude app does for the servers it starts. A private libSystem call, looked up
/// when needed so a macOS without it only loses this answer; None then.
fn responsible_pid() -> Option<libc::pid_t> {
    // SAFETY: the name is a zero-ended string; the symbol, when found, has this signature in every macOS that has it.
    unsafe {
        let symbol = libc::dlsym(libc::RTLD_DEFAULT, c"responsibility_get_pid_responsible_for_pid".as_ptr());
        if symbol.is_null() {
            return None;
        }
        let call: extern "C" fn(libc::pid_t) -> libc::pid_t = std::mem::transmute(symbol);
        Some(call(libc::getpid())).filter(|pid| *pid > 0)
    }
}

/// What to give the permissions to: the program macOS holds responsible for this process, or its app when it is
/// one. A program put there by Master Control's launcher (`mctl-launch`) is that launcher.
pub fn permissions_holder() -> String {
    // SAFETY: plain calls; the buffer is as long as the length passed.
    let path = unsafe {
        let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        let length = match responsible_pid() {
            Some(pid) => libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32),
            None => 0,
        };
        String::from_utf8_lossy(&buffer[..length.max(0) as usize]).into_owned()
    };
    let path = if path.is_empty() { std::env::current_exe().map(|own| own.display().to_string()).unwrap_or_default() } else { path };
    holder_of(&path)
}

/// The app a program is inside (System Settings lists apps), or the program itself.
fn holder_of(path: &str) -> String {
    match path.find(".app/Contents/") {
        Some(end) => path[..end + 4].to_string(),
        None => path.to_string(),
    }
}

/// The three permissions Master Control needs on a Mac, in order: Accessibility (input and reading windows), Screen
/// Recording (pictures of other apps), Full Disk Access (observation's system events). Local Network has no check
/// and no prompt of its own: macOS asks the first time a worker is reached.
const NEEDED: [(&str, &str); 3] = [("Accessibility", "Accessibility"), ("Screen Recording", "Screen & System Audio Recording"), ("Full Disk Access", "Full Disk Access")];

/// One line per permission: on, or missing and where to switch it on for `holder`.
fn permission_lines(granted: [bool; 3], holder: &str) -> Vec<String> {
    NEEDED
        .iter()
        .zip(granted)
        .map(|((name, pane), on)| if on { format!("{name}: on") } else { format!("{name}: missing. In System Settings > Privacy & Security > {pane}, switch on {holder} (add it with + if it isn't listed)") })
        .collect()
}

/// Whether this process may read what only Full Disk Access opens: the account's own permissions database.
fn full_disk_access() -> bool {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    std::fs::File::open(home.join("Library/Application Support/com.apple.TCC/TCC.db")).is_ok()
}

/// What macOS has given the program answering for this process.
pub fn granted() -> [bool; 3] {
    let (screen, input) = permissions();
    [input, screen, full_disk_access()]
}

/// The permissions, one line each, as `granted` finds them.
pub fn permission_report() -> Vec<String> {
    permission_lines(granted(), &permissions_holder())
}

/// Whether Full Disk Access's settings page is to be opened now: the first time it is missing, not at every Start
/// (`asked`, a mark in the agent's folder, says it was; Cleanup takes it away with the folder).
fn first_time(asked: &std::path::Path) -> bool {
    if asked.exists() {
        return false;
    }
    let _ = asked.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(asked, b"Master Control opened Full Disk Access's settings page once; Start doesn't open it again.\n");
    true
}

/// Asks for every permission still missing: Accessibility and Screen Recording through macOS's own prompts; Full
/// Disk Access has none, so the first time it is missing its settings page opens with the app shown in Finder beside
/// it, to drag into the list. Returns a line per permission.
pub fn ask_permissions() -> Vec<String> {
    let [input, screen, disk] = granted();
    if !input {
        // SAFETY: a dictionary of one constant key to an NSNumber, both alive for the call (toll-free bridged).
        unsafe {
            let yes: Id = msg_send![class!(NSNumber), numberWithBool: true];
            let options: Id = msg_send![class!(NSDictionary), dictionaryWithObject: yes forKey: text("AXTrustedCheckOptionPrompt")];
            AXIsProcessTrustedWithOptions(options as *const c_void);
        }
    }
    if !screen {
        // SAFETY: a plain call with no arguments; it shows macOS's prompt once per program.
        unsafe { CGRequestScreenCaptureAccess() };
    }
    let holder = permissions_holder();
    if !disk && first_time(&crate::default_home().join("asked-full-disk-access")) {
        let quiet = std::process::Stdio::null;
        let _ = std::process::Command::new("open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles").stdout(quiet()).stderr(quiet()).status();
        let _ = std::process::Command::new("open").arg("-R").arg(&holder).stdout(quiet()).stderr(quiet()).status();
    }
    permission_lines([input, screen, disk], &holder)
}

/// What to do about the permissions macOS hasn't given: which program to switch on, and in which panes.
pub fn permission_advice(permissions: &[&str]) -> String {
    let panes: Vec<String> = permissions.iter().map(|permission| format!("System Settings > Privacy & Security > {permission}")).collect();
    format!(
        "In {}, switch on {} (add it with + if it isn't listed), then start it again (an MCP server: restart the app that started it)",
        panes.join(" and in "),
        permissions_holder()
    )
}

fn needs(permission: &str, what: &str) -> DesktopError {
    DesktopError::not_supported(format!(
        "macOS hasn't given {} the {permission} permission, which {what} needs. {}.",
        permissions_holder(),
        permission_advice(&[permission])
    ))
}

fn text(string: &str) -> Id {
    let bytes = std::ffi::CString::new(string.replace('\0', "")).expect("no zero bytes");
    // SAFETY: the bytes are a zero-ended string that outlives the call; the returned object is autoreleased.
    unsafe { msg_send![class!(NSString), stringWithUTF8String: bytes.as_ptr()] }
}

fn string_of(object: Id) -> String {
    if object.is_null() {
        return String::new();
    }
    // SAFETY: the object is an NSString from the window list or an accessibility attribute.
    unsafe {
        let bytes: *const std::os::raw::c_char = msg_send![object, UTF8String];
        if bytes.is_null() { String::new() } else { std::ffi::CStr::from_ptr(bytes).to_string_lossy().into_owned() }
    }
}

/// Runs something inside an autorelease pool, so the objects AppKit hands out are freed when it ends.
fn pooled<T>(act: impl FnOnce() -> T) -> T {
    // SAFETY: a pool made and drained on the same thread around the work.
    unsafe {
        let pool: Id = msg_send![class!(NSAutoreleasePool), new];
        let result = act();
        let _: () = msg_send![pool, drain];
        result
    }
}

fn post(event: *mut c_void) -> Result<()> {
    if event.is_null() {
        return Err(DesktopError::failed("macOS: the event couldn't be made"));
    }
    // SAFETY: the event was just made and is released after it is posted. 0: where hardware events enter.
    unsafe {
        CGEventPost(0, event);
        CFRelease(event);
    }
    Ok(())
}

/// Hands an event to one app only: nothing else on the machine sees it, and the real keyboard and pointer are left
/// as they are.
fn post_to(pid: u32, event: *mut c_void) -> Result<()> {
    if event.is_null() {
        return Err(DesktopError::failed("macOS: the event couldn't be made"));
    }
    // SAFETY: the event was just made and is released after it is posted.
    unsafe {
        CGEventPostToPid(pid as i32, event);
        CFRelease(event);
    }
    Ok(())
}

/// Text as key events, each character riding on one whatever the keyboard layout, handed to `send`.
fn send_text(text: &str, send: &dyn Fn(*mut c_void) -> Result<()>) -> Result<()> {
    for character in text.chars() {
        match character {
            '\r' => continue,
            '\n' | '\t' => {
                let code = if character == '\n' { 36 } else { 48 };
                for down in [true, false] {
                    // SAFETY: plain values; the event is released by `send`.
                    unsafe {
                        let event = CGEventCreateKeyboardEvent(std::ptr::null(), code, down);
                        if !event.is_null() {
                            CGEventSetFlags(event, 0);
                        }
                        send(event)?;
                    }
                }
            }
            _ => {
                let mut units = [0u16; 2];
                let units = character.encode_utf16(&mut units);
                for down in [true, false] {
                    // SAFETY: the units outlive the call that copies them into the event.
                    unsafe {
                        let event = CGEventCreateKeyboardEvent(std::ptr::null(), 0, down);
                        if !event.is_null() {
                            CGEventKeyboardSetUnicodeString(event, units.len(), units.as_ptr());
                            CGEventSetFlags(event, 0);
                        }
                        send(event)?;
                    }
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    Ok(())
}

/// Makes sure keys handed to the window's app go to this window: it must be the one the app would type into, or
/// become it, without coming to the front.
fn keyboard_stays_in(window: &WindowInfo) -> Result<()> {
    pooled(|| unsafe {
        in_window(window, |ours| {
            let app = AXUIElementCreateApplication(window.pid as i32);
            if app.is_null() {
                return Ok(());
            }
            AXUIElementSetMessagingTimeout(app, 3.0);
            let is_ours = || {
                let focused = attribute(app, "AXFocusedWindow");
                let same = !focused.is_null() && CFEqual(focused as *const c_void, ours as *const c_void) != 0;
                if !focused.is_null() {
                    CFRelease(focused as *const c_void);
                }
                same
            };
            let mut same = is_ours();
            if !same {
                // Made the app's own main window, which is not the same as coming to the front: the app stays
                // behind whatever the user is working in.
                let yes: Id = msg_send![class!(NSNumber), numberWithBool: objc::runtime::YES];
                AXUIElementSetAttributeValue(ours, text("AXMain"), yes);
                for _ in 0..10 {
                    std::thread::sleep(std::time::Duration::from_millis(30));
                    same = is_ours();
                    if same {
                        break;
                    }
                }
            }
            // An app that names no window as its own at all still types into the one it has.
            let none_named = {
                let focused = attribute(app, "AXFocusedWindow");
                let none = focused.is_null();
                if !none {
                    CFRelease(focused as *const c_void);
                }
                none
            };
            CFRelease(app);
            if same || none_named {
                Ok(())
            } else {
                Err(DesktopError { code: "focus_refused", message: format!("another window of that app has its keyboard and \"{}\" didn't take it, so nothing was sent", window.title) })
            }
        })
    })
}

/// The key that types a character on a US keyboard, or a named key, as macOS numbers them.
pub fn key_code(key: Key) -> Option<u16> {
    Some(match key {
        Key::Char(character) => {
            const KEYS: &str = "asdfhgzxcv\u{0}bqweryt123465=97-80]ou[ip\u{0}lj'k;\\,/nm.";
            let wanted = character.to_ascii_lowercase();
            match wanted {
                '`' => 50,
                _ => KEYS.chars().position(|known| known == wanted && known != '\0')? as u16,
            }
        }
        Key::Enter => 36,
        Key::Tab => 48,
        Key::Space => 49,
        Key::Backspace => 51,
        Key::Escape => 53,
        Key::Meta => 55,
        Key::Shift => 56,
        Key::CapsLock => 57,
        Key::Alt => 58,
        Key::Ctrl => 59,
        Key::Home => 115,
        Key::PageUp => 116,
        Key::Delete => 117,
        Key::End => 119,
        Key::PageDown => 121,
        Key::Left => 123,
        Key::Right => 124,
        Key::Down => 125,
        Key::Up => 126,
        Key::F(number) => *[122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90].get(usize::from(number).checked_sub(1)?)?,
        // No such keys on a Mac keyboard.
        Key::Insert | Key::PrintScreen | Key::Menu => return None,
    })
}

fn modifier_flag(key: Key) -> u64 {
    match key {
        Key::Shift => SHIFT,
        Key::Ctrl => CONTROL,
        Key::Alt => OPTION,
        Key::Meta => COMMAND,
        _ => 0,
    }
}

/// The flags a real Mac keyboard puts on a key's own events: the arrows, Home, End, Page Up and Down, Forward Delete,
/// Help and the F keys carry "Fn" (the arrows also "keypad"). macOS's own shortcuts are stored with them: Mission
/// Control's Control-Right ("Move right a space") is Control and Fn, so an arrow sent without Fn is not that shortcut.
const SECONDARY_FN: u64 = 0x80_0000;
const NUMERIC_PAD: u64 = 0x20_0000;

fn own_flags(key: Key) -> u64 {
    match key {
        Key::Left | Key::Right | Key::Up | Key::Down => SECONDARY_FN | NUMERIC_PAD,
        Key::Home | Key::End | Key::PageUp | Key::PageDown | Key::Delete | Key::F(_) => SECONDARY_FN,
        _ => 0,
    }
}

impl MacDesktop {
    pub fn open() -> Result<MacDesktop> {
        Ok(MacDesktop)
    }

    fn may_send_input(&self) -> Result<()> {
        if permissions().1 { Ok(()) } else { Err(needs("Accessibility", "sending keys and clicks")) }
    }
}

impl Desktop for MacDesktop {
    fn bounds(&self) -> Result<Rect> {
        // SAFETY: plain calls. The main display: the one with the menu bar, whose corner is 0,0.
        let bounds = unsafe { CGDisplayBounds(CGMainDisplayID()) };
        if bounds.width < 1.0 {
            return Err(DesktopError::not_supported("macOS: there is no display in this session"));
        }
        Ok(Rect { x: bounds.origin.x as i32, y: bounds.origin.y as i32, width: bounds.width as u32, height: bounds.height as u32 })
    }

    fn capture(&self, area: Rect) -> Result<Image> {
        if !permissions().0 {
            return Err(needs("Screen Recording", "taking pictures of the screen"));
        }
        let file = std::env::temp_dir().join(format!("mc-capture-{}-{:?}.png", std::process::id(), std::thread::current().id()).replace(['(', ')'], ""));
        // -x: no sound. -R: this rectangle, in points. The picture has the display's real pixels.
        let taken = Command::new("/usr/sbin/screencapture")
            .args(["-x", "-t", "png", "-R", &format!("{},{},{},{}", area.x, area.y, area.width, area.height)])
            .arg(&file)
            .status()
            .map_err(|error| DesktopError::failed(format!("macOS: screencapture couldn't be run: {error}")))?;
        let bytes = std::fs::read(&file);
        let _ = std::fs::remove_file(&file);
        let bytes = bytes.ok().filter(|_| taken.success()).ok_or_else(|| DesktopError::failed("macOS: no picture was taken"))?;
        let failed = |error: &dyn std::fmt::Display| DesktopError::failed(format!("macOS: the picture couldn't be read: {error}"));
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().map_err(|error| failed(&error))?;
        let mut pixels = vec![0; reader.output_buffer_size().ok_or_else(|| failed(&"it is too large"))?];
        let info = reader.next_frame(&mut pixels).map_err(|error| failed(&error))?;
        let step = match (info.color_type, info.bit_depth) {
            (png::ColorType::Rgba, png::BitDepth::Eight) => 4,
            (png::ColorType::Rgb, png::BitDepth::Eight) => 3,
            (kind, depth) => return Err(failed(&format!("{kind:?} at {depth:?} isn't handled"))),
        };
        let rgb = pixels.chunks_exact(step).flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect();
        Ok(Image { width: info.width, height: info.height, rgb })
    }

    fn windows(&self) -> Result<Vec<WindowInfo>> {
        pooled(|| unsafe {
            // 1 | 16: windows on screen, without the desktop's own. Front to back.
            let list = CGWindowListCopyWindowInfo(1 | 16, 0);
            if list.is_null() {
                return Err(DesktopError::failed("macOS: the window list couldn't be read"));
            }
            let front_pid = front_app_pid();
            let count: usize = msg_send![list, count];
            let mut windows: Vec<WindowInfo> = Vec::new();
            let mut dialogs: Vec<usize> = Vec::new();
            // Which of the front app's windows has the keyboard is the app's to say. Without an answer, it is taken
            // to be its frontmost window of a real size: a browser's suggestions list and other helper windows sit
            // in front of the window they belong to.
            let focused_number = focused_window_of(front_pid);
            for index in 0..count {
                let entry: Id = msg_send![list, objectAtIndex: index];
                let value = |key: &str| -> Id { msg_send![entry, objectForKey: text(key)] };
                let number = |object: Id| -> f64 { if object.is_null() { 0.0 } else { msg_send![object, doubleValue] } };
                // Layer 0 is where ordinary windows live; the menu bar, the Dock and overlays are on others. Layer 8
                // is where the system puts the dialogs it shows on an app's behalf (a permission prompt, an alert).
                let layer = number(value("kCGWindowLayer"));
                if layer != 0.0 && layer != SYSTEM_DIALOG_LAYER {
                    continue;
                }
                let bounds = value("kCGWindowBounds");
                let part = |key: &str| -> f64 { if bounds.is_null() { 0.0 } else { number(msg_send![bounds, objectForKey: text(key)]) } };
                let frame = Rect { x: part("X") as i32, y: part("Y") as i32, width: part("Width") as u32, height: part("Height") as u32 };
                if frame.width < 2 || frame.height < 2 {
                    continue;
                }
                let pid = number(value("kCGWindowOwnerPID")) as i32;
                let id = number(value("kCGWindowNumber")) as u64;
                // Decided once the whole list is known: see below.
                let focused = false;
                windows.push(WindowInfo {
                    id,
                    // Other apps' titles come only with the Screen Recording permission; empty without it.
                    title: string_of(value("kCGWindowName")),
                    app: string_of(value("kCGWindowOwnerName")),
                    pid: pid.max(0) as u32,
                    frame,
                    focused,
                    minimized: false,
                });
                if layer == SYSTEM_DIALOG_LAYER {
                    dialogs.push(windows.len() - 1);
                }
            }
            CFRelease(list as *const c_void);
            // A system dialog has no title of its own: its question stands in, so it can be named and waited for.
            // Its place is the dialog itself, without the shadow the window list counts.
            for index in dialogs {
                if let Some((question, frame)) = dialog_seen(&windows[index]) {
                    if windows[index].title.is_empty() {
                        windows[index].title = question;
                    }
                    windows[index].frame = frame;
                }
            }
            // The window the app named, when it is in the list; otherwise the app's frontmost window of a real
            // size, and failing that its frontmost window.
            let of_front = |window: &WindowInfo| window.pid as i32 == front_pid;
            let chosen = windows
                .iter()
                .position(|window| of_front(window) && focused_number == Some(window.id))
                .or_else(|| windows.iter().position(|window| of_front(window) && window.frame.width >= 64 && window.frame.height >= 64))
                .or_else(|| windows.iter().position(of_front));
            if let Some(chosen) = chosen {
                windows[chosen].focused = true;
            }
            Ok(windows)
        })
    }

    fn focus(&self, window: u64) -> Result<()> {
        self.may_send_input()?;
        let target = self.windows()?.into_iter().find(|candidate| candidate.id == window).ok_or_else(|| DesktopError::failed("macOS: the window is gone"))?;
        pooled(|| unsafe {
            // The app comes to the front; then the one window among its windows, found by its title, is raised.
            let app: Id = msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: target.pid as i32];
            if !app.is_null() {
                // 2: even if another app is in front.
                let _: bool = msg_send![app, activateWithOptions: 2u64];
            }
            // The very window, by the window server's number for it where that can be asked.
            let _ = in_window(&target, |window| {
                AXUIElementPerformAction(window, text("AXRaise"));
                Ok(())
            });
        });
        Ok(())
    }

    fn place_window(&self, window: &WindowInfo, frame: Rect) -> Result<()> {
        self.may_send_input()?;
        pooled(|| unsafe {
            in_window(window, |element| {
                restore(element);
                set_frame(element, frame)
            })
        })
    }

    fn set_window_state(&self, window: &WindowInfo, state: WindowState) -> Result<()> {
        self.may_send_input()?;
        pooled(|| unsafe {
            in_window(window, |element| match state {
                WindowState::Minimized => set_flag(element, "AXMinimized", true),
                WindowState::Normal => {
                    restore(element);
                    Ok(())
                }
                WindowState::Maximized => {
                    restore(element);
                    let frame = frame_of(element).unwrap_or(window.frame);
                    set_frame(element, work_area(frame))
                }
            })
        })
    }

    fn hidden_window(&self, id: u64) -> Option<WindowInfo> {
        pooled(|| unsafe {
            // 0: every window, off screen too.
            let list = CGWindowListCopyWindowInfo(0, 0);
            if list.is_null() {
                return None;
            }
            let count: usize = msg_send![list, count];
            let mut found = None;
            for index in 0..count {
                let entry: Id = msg_send![list, objectAtIndex: index];
                let value = |key: &str| -> Id { msg_send![entry, objectForKey: text(key)] };
                let number = |object: Id| -> f64 { if object.is_null() { 0.0 } else { msg_send![object, doubleValue] } };
                if number(value("kCGWindowNumber")) as u64 != id || number(value("kCGWindowLayer")) != 0.0 || number(value("kCGWindowIsOnscreen")) != 0.0 {
                    continue;
                }
                let bounds = value("kCGWindowBounds");
                let part = |key: &str| -> f64 { if bounds.is_null() { 0.0 } else { number(msg_send![bounds, objectForKey: text(key)]) } };
                let window = WindowInfo {
                    id,
                    title: string_of(value("kCGWindowName")),
                    app: string_of(value("kCGWindowOwnerName")),
                    pid: (number(value("kCGWindowOwnerPID")) as i32).max(0) as u32,
                    frame: Rect { x: part("X") as i32, y: part("Y") as i32, width: part("Width") as u32, height: part("Height") as u32 },
                    focused: false,
                    minimized: true,
                };
                // Off screen for another reason (a hidden app, a window kept for later) is not minimized: asked of the
                // window itself.
                let minimized = in_window(&window, |element| Ok(flag_attribute(element, "AXMinimized", false))).unwrap_or(false);
                found = minimized.then_some(window);
                break;
            }
            CFRelease(list as *const c_void);
            found
        })
    }

    fn desktops(&self) -> Result<Vec<VirtualDesktop>> {
        Ok(spaces()?.into_iter().map(|space| VirtualDesktop { name: if space.full_screen { "full screen".into() } else { String::new() }, current: space.current }).collect())
    }

    // macOS publishes no way to change Spaces but its own shortcuts: Control-Left and Control-Right ("Move left a
    // space", on unless the user turned them off in Keyboard Shortcuts > Mission Control). They move on the screen
    // with the menu bar.
    fn switch_desktop(&self, index: usize) -> Result<()> {
        self.may_send_input()?;
        let spaces = spaces()?;
        let main = spaces.first().map(|space| space.display.clone()).unwrap_or_default();
        let on_main: Vec<&Space> = spaces.iter().filter(|space| space.display == main).collect();
        let target = spaces.get(index).ok_or_else(|| DesktopError::failed("macOS: there is no such Space"))?;
        if target.display != main {
            return Err(DesktopError::not_supported("only the Spaces of the screen with the menu bar can be switched to"));
        }
        let from = on_main.iter().position(|space| space.current).unwrap_or(0);
        let to = on_main.iter().position(|space| space.id == target.id).unwrap_or(from);
        let toward = if to > from { Key::Right } else { Key::Left };
        for _ in 0..from.abs_diff(to) {
            self.key(Key::Ctrl, true)?;
            let pressed = self.key(toward, true).and_then(|()| self.key(toward, false));
            self.key(Key::Ctrl, false)?;
            pressed?;
            // Each switch slides; one sent during the slide is lost.
            std::thread::sleep(std::time::Duration::from_millis(450));
        }
        Ok(())
    }

    fn pointer(&self) -> Result<(i32, i32)> {
        // SAFETY: an empty event carries the pointer's place; it is released at once.
        let at = unsafe {
            let event = CGEventCreate(std::ptr::null());
            let at = CGEventGetLocation(event);
            CFRelease(event);
            at
        };
        Ok((at.x.round() as i32, at.y.round() as i32))
    }

    fn move_pointer(&self, x: i32, y: i32) -> Result<()> {
        self.may_send_input()?;
        // 5: the mouse moved. With a button held, apps expect "dragged" (6 for the left button) instead.
        let dragging = HELD.lock().unwrap().last_click.as_ref().is_some_and(|click| click.3 < 0);
        // SAFETY: plain values; the event is released by `post`.
        post(unsafe { CGEventCreateMouseEvent(std::ptr::null(), if dragging { 6 } else { 5 }, Point { x: f64::from(x), y: f64::from(y) }, 0) })?;
        std::thread::sleep(std::time::Duration::from_millis(8));
        Ok(())
    }

    fn button(&self, button: Button, down: bool) -> Result<()> {
        self.may_send_input()?;
        let (x, y) = self.pointer()?;
        let at = Point { x: f64::from(x), y: f64::from(y) };
        let (kind, number) = match (button, down) {
            (Button::Left, true) => (1, 0),
            (Button::Left, false) => (2, 0),
            (Button::Right, true) => (3, 1),
            (Button::Right, false) => (4, 1),
            (Button::Middle, true) => (25, 2),
            (Button::Middle, false) => (26, 2),
        };
        let mut held = HELD.lock().unwrap();
        // The count macOS sends with each click: 2 for the second of a double click.
        let clicks = match (down, held.last_click.take()) {
            (true, Some((when, place, which, count))) if which == button && place == at && when.elapsed().as_millis() < 450 => count.abs() + 1,
            (true, _) => 1,
            (false, Some((_, _, _, count))) => count.abs(),
            (false, None) => 1,
        };
        // Negative while the button is down, which is how a move in between knows it is a drag.
        held.last_click = Some((Instant::now(), at, button, if down { -clicks } else { clicks }));
        let flags = held.modifiers;
        drop(held);
        // SAFETY: plain values; field 1 is the click count; the event is released by `post`.
        unsafe {
            let event = CGEventCreateMouseEvent(std::ptr::null(), kind, at, number);
            if !event.is_null() {
                CGEventSetIntegerValueField(event, 1, clicks);
                CGEventSetFlags(event, flags);
            }
            post(event)
        }
    }

    fn scroll(&self, right: i32, down: i32) -> Result<()> {
        self.may_send_input()?;
        // 1: by lines. Two wheels: up-and-down (positive is up), then sideways (positive is left).
        // SAFETY: the two wheel amounts match the count of 2.
        post(unsafe { CGEventCreateScrollWheelEvent(std::ptr::null(), 1, 2, -down, -right) })
    }

    fn key(&self, key: Key, down: bool) -> Result<()> {
        self.may_send_input()?;
        let code = key_code(key).ok_or_else(|| DesktopError::failed(format!("macOS: there is no {key:?} key on a Mac keyboard; use type_text for a character")))?;
        let mut held = HELD.lock().unwrap();
        let flag = modifier_flag(key);
        if down {
            held.modifiers |= flag;
        } else {
            held.modifiers &= !flag;
        }
        let flags = held.modifiers | own_flags(key);
        drop(held);
        // SAFETY: plain values; the event is released by `post`.
        unsafe {
            let event = CGEventCreateKeyboardEvent(std::ptr::null(), code, down);
            if !event.is_null() {
                CGEventSetFlags(event, flags);
            }
            post(event)
        }
    }

    fn text(&self, text: &str) -> Result<()> {
        self.may_send_input()?;
        send_text(text, &post)
    }

    fn keyboard_owner(&self, window: &WindowInfo) -> Option<(String, String)> {
        keyboard_owner_of(window.pid)
    }

    fn quiet_text(&self, window: &WindowInfo, text: &str) -> Result<()> {
        self.may_send_input()?;
        keyboard_stays_in(window)?;
        let pid = window.pid;
        send_text(text, &|event| post_to(pid, event))
    }

    fn quiet_chord(&self, window: &WindowInfo, chord: &[Key]) -> Result<()> {
        self.may_send_input()?;
        let flags = chord.iter().fold(0, |flags, key| flags | modifier_flag(*key));
        let keys: Vec<Key> = chord.iter().copied().filter(|key| modifier_flag(*key) == 0).collect();
        if keys.is_empty() {
            return Err(DesktopError { code: "bad_input", message: "a modifier alone can't be sent in the background: give the key it goes with".into() });
        }
        // A shortcut with Command is, in a Mac app, an item of its menus. Choosing that item does the same and is
        // sure to arrive; the key events themselves reach an app in the background only some of the time.
        if let ([Key::Char(character)], true) = (keys.as_slice(), flags & COMMAND != 0) {
            let modifiers = chord.iter().fold(0u32, |modifiers, key| {
                modifiers | match key {
                    Key::Shift => 1,
                    Key::Alt => 2,
                    Key::Ctrl => 4,
                    _ => 0,
                }
            });
            keyboard_stays_in(window)?;
            // Select All in a text field is done directly, by setting what is selected: the one shortcut that is
            // needed all the time (to replace what a field holds) doesn't then depend on the app's menus.
            if character.eq_ignore_ascii_case(&'a') && modifiers == 0 && pooled(|| unsafe { select_everything(window.pid) }) {
                return Ok(());
            }
            if pooled(|| unsafe { choose_menu_item(window.pid, *character, modifiers) }) {
                return Ok(());
            }
        }
        keyboard_stays_in(window)?;
        for key in keys {
            let code = key_code(key).ok_or_else(|| DesktopError::failed(format!("macOS: there is no {key:?} key on a Mac keyboard; use type_text for a character")))?;
            for down in [true, false] {
                // SAFETY: plain values; the event is released by `post_to`. The modifiers ride on the event itself:
                // nothing is held on the real keyboard.
                unsafe {
                    let event = CGEventCreateKeyboardEvent(std::ptr::null(), code, down);
                    if !event.is_null() {
                        CGEventSetFlags(event, flags | own_flags(key));
                    }
                    post_to(window.pid, event)?;
                }
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
        }
        Ok(())
    }

    fn quiet_click(&self, window: &WindowInfo, x: i32, y: i32) -> Result<String> {
        self.may_send_input()?;
        pooled(|| unsafe {
            let app = AXUIElementCreateApplication(window.pid as i32);
            if app.is_null() {
                return Err(DesktopError::failed("macOS: the app couldn't be asked what is at that point"));
            }
            AXUIElementSetMessagingTimeout(app, 3.0);
            let mut found: *mut c_void = std::ptr::null_mut();
            let code = AXUIElementCopyElementAtPosition(app, x as f32, y as f32, &mut found);
            let outcome = if code != 0 || found.is_null() {
                Err(DesktopError::not_supported("the app doesn't tell assistive technology what is at that point, so it can't be clicked in the background"))
            } else {
                press_or_focus(found, window)
            };
            if !found.is_null() {
                CFRelease(found);
            }
            CFRelease(app);
            outcome
        })
    }

    fn tree(&self, window: &WindowInfo, limits: super::TreeLimits) -> Result<(super::Element, bool)> {
        if !permissions().1 {
            return Err(needs("Accessibility", "reading what is in a window"));
        }
        pooled(|| unsafe {
            in_window(window, |found| {
                let mut reading = Reading { limits, read: 0, cut: false };
                let element = reading.element(found, 0);
                Ok((element, reading.cut))
            })
        })
    }

    fn act(&self, window: &WindowInfo, target: super::Target, action: &super::ElementAction) -> Result<super::Acted> {
        if !permissions().1 {
            return Err(needs("Accessibility", "acting on what is in a window"));
        }
        pooled(|| unsafe {
            in_window(window, |root| {
                // Down the same way the tree was read, child by child. The lists of children are kept until the end:
                // an element lives as long as the list it came from.
                let mut lists: Vec<Id> = Vec::new();
                let mut at = root;
                let mut missing = false;
                for &index in target.path {
                    let children = attribute(at, "AXChildren");
                    let count: usize = if children.is_null() { 0 } else { msg_send![children, count] };
                    if !children.is_null() {
                        lists.push(children);
                    }
                    if index as usize >= count {
                        missing = true;
                        break;
                    }
                    let child: Id = msg_send![children, objectAtIndex: index as usize];
                    at = child.cast();
                }
                let outcome = if missing { Err(DesktopError::gone("the window no longer has it")) } else { perform(at, target, action) };
                for list in lists {
                    CFRelease(list as *const c_void);
                }
                outcome
            })
        })
    }

    fn idle(&self) -> Option<std::time::Duration> {
        // 1: the HID system's own state, what the hardware did; ~0: any kind of input event.
        // SAFETY: a plain call.
        let seconds = unsafe { CGEventSourceSecondsSinceLastEventType(1, u32::MAX) };
        (seconds.is_finite() && seconds >= 0.0).then(|| std::time::Duration::from_secs_f64(seconds))
    }

    fn ask(&self, message: &str) -> Result<bool> {
        // A "done" pop-up still open (shown by this program or another copy of it) would sit under this one: it goes.
        let _ = Command::new("/usr/bin/pkill").args(["-f", "--", DONE_MARK]).output();
        // The text goes in as an argument, never as part of the script. No button is the default, so a person still
        // typing can't answer by accident with Return; Escape is Cancel.
        let output = Command::new("/usr/bin/osascript")
            .args([
                "-e",
                ASK_MARK,
                "-e",
                "on run argv",
                "-e",
                "display dialog (item 1 of argv) with title \"Master Control\" buttons {\"Cancel\", \"OK\"} cancel button \"Cancel\" with icon caution",
                "-e",
                "end run",
                message,
            ])
            .stdin(Stdio::null())
            .output()
            .map_err(|error| DesktopError::failed(format!("macOS: osascript couldn't be run: {error}")))?;
        let said = String::from_utf8_lossy(&output.stdout);
        let error = String::from_utf8_lossy(&output.stderr);
        if output.status.success() && said.contains("button returned:OK") {
            Ok(true)
        } else if error.contains("-128") {
            Ok(false)
        } else {
            Err(DesktopError::failed(format!("macOS: the pop-up couldn't be shown: {}", error.trim())))
        }
    }

    fn tell(&self, message: &str) {
        // Never over a question still waiting for its answer: it would hide it.
        if Command::new("/usr/bin/pgrep").args(["-f", "--", ASK_MARK]).output().is_ok_and(|found| found.status.success()) {
            return;
        }
        let _ = Command::new("/usr/bin/pkill").args(["-f", "--", DONE_MARK]).output();
        let shown = Command::new("/usr/bin/osascript")
            .args(["-e", DONE_MARK, "-e", "on run argv", "-e", "display dialog (item 1 of argv) with title \"Master Control\" buttons {\"OK\"} default button \"OK\" with icon note", "-e", "end run", message])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        // Not waited for; reaped when it is clicked or closed.
        if let Ok(mut shown) = shown {
            std::thread::spawn(move || shown.wait());
        }
    }

    fn clipboard(&self) -> Result<Option<String>> {
        let output = Command::new("/usr/bin/pbpaste").output().map_err(|error| DesktopError::failed(format!("macOS: pbpaste couldn't be run: {error}")))?;
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        // pbpaste prints nothing both for an empty clipboard and for one that holds no text.
        Ok((!text.is_empty()).then_some(text))
    }

    fn set_clipboard(&self, text: &str) -> Result<()> {
        let failed = |error: std::io::Error| DesktopError::failed(format!("macOS: pbcopy couldn't be run: {error}"));
        let mut child = Command::new("/usr/bin/pbcopy").stdin(Stdio::piped()).spawn().map_err(failed)?;
        child.stdin.take().expect("piped").write_all(text.as_bytes()).map_err(failed)?;
        child.wait().map_err(failed)?;
        Ok(())
    }
}

/// Finds the accessibility element that is this window (the app's window with this title; where two share a title,
/// the one in the same place) and hands it to `with`.
///
/// SAFETY: must run inside an autorelease pool.
unsafe fn in_window<T>(window: &WindowInfo, with: impl FnOnce(*mut c_void) -> Result<T>) -> Result<T> {
    unsafe {
        let app = AXUIElementCreateApplication(window.pid as i32);
        if app.is_null() {
            return Err(DesktopError::failed("macOS: the app couldn't be asked about its windows"));
        }
        // An app that is busy or hung must not hold the tool for ever.
        AXUIElementSetMessagingTimeout(app, 3.0);
        // Apps built on Chromium (browsers, Electron apps) only describe what is in their windows once something
        // says it is listening. Apps that don't know this setting ignore it.
        let yes: Id = msg_send![class!(NSNumber), numberWithBool: objc::runtime::YES];
        AXUIElementSetAttributeValue(app, text("AXManualAccessibility"), yes);
        let windows = attribute(app, "AXWindows");
        let count: usize = if windows.is_null() { 0 } else { msg_send![windows, count] };
        // The same window, by the window server's own number for it; where that can't be asked, by its title (a
        // browser words its title differently in the two places: a tab that plays sound gets a mark in one), and
        // failing that by being exactly where the window is. A system dialog answers none of these (its number can't
        // be asked, the title it is listed under is its question, and the window list counts its shadow where
        // accessibility doesn't): it is the window that sits in the middle of the listed one.
        let mut found: Id = std::ptr::null_mut();
        let mut by_title: Id = std::ptr::null_mut();
        let mut by_place: Id = std::ptr::null_mut();
        let mut by_middle: Id = std::ptr::null_mut();
        for index in 0..count {
            let candidate: Id = msg_send![windows, objectAtIndex: index];
            if window_number(candidate.cast()) == Some(window.id) {
                found = candidate;
                break;
            }
            let frame = frame_of(candidate.cast());
            let here = frame.is_some_and(|frame| frame.x == window.frame.x && frame.y == window.frame.y);
            if string_attribute(candidate.cast(), "AXTitle") == window.title && (by_title.is_null() || here) {
                by_title = candidate;
            }
            if frame == Some(window.frame) && by_place.is_null() {
                by_place = candidate;
            }
            let middle = |frame: Rect| (2 * frame.x + frame.width as i32, 2 * frame.y + frame.height as i32);
            let centred = frame.is_some_and(|frame| {
                let (ours, theirs) = (middle(frame), middle(window.frame));
                frame.width <= window.frame.width && frame.height <= window.frame.height && (ours.0 - theirs.0).abs() <= 4 && (ours.1 - theirs.1).abs() <= 4
            });
            if centred && by_middle.is_null() {
                by_middle = candidate;
            }
        }
        if found.is_null() {
            found = [by_title, by_place, by_middle].into_iter().find(|candidate| !candidate.is_null()).unwrap_or(std::ptr::null_mut());
        }
        let outcome = if found.is_null() {
            Err(DesktopError::not_supported(format!("the app behind \"{}\" doesn't describe that window to assistive technology", window.title)))
        } else {
            with(found.cast())
        };
        if !windows.is_null() {
            CFRelease(windows as *const c_void);
        }
        CFRelease(app);
        outcome
    }
}

/// Brings a window back from the Dock and out of full screen.
///
/// SAFETY: `element` is a live accessibility window.
unsafe fn restore(element: *mut c_void) {
    unsafe {
        if flag_attribute(element, "AXMinimized", false) {
            let _ = set_flag(element, "AXMinimized", false);
        }
        if flag_attribute(element, "AXFullScreen", false) {
            let _ = set_flag(element, "AXFullScreen", false);
            // Leaving full screen is animated; the window can't be placed until it is over.
            std::thread::sleep(std::time::Duration::from_millis(900));
        }
    }
}

/// SAFETY: `element` is a live accessibility element.
unsafe fn set_flag(element: *mut c_void, name: &str, on: bool) -> Result<()> {
    unsafe {
        let value: Id = msg_send![class!(NSNumber), numberWithBool: if on { objc::runtime::YES } else { objc::runtime::NO }];
        match AXUIElementSetAttributeValue(element, text(name), value) {
            0 => Ok(()),
            code => Err(DesktopError::failed(format!("macOS: the window refused {name} (accessibility error {code})"))),
        }
    }
}

/// Moves and sizes a window: place, then size, then place again (a window grown past the screen's edge is pushed
/// back by the system).
///
/// SAFETY: `element` is a live accessibility window.
unsafe fn set_frame(element: *mut c_void, frame: Rect) -> Result<()> {
    unsafe {
        let at = Point { x: f64::from(frame.x), y: f64::from(frame.y) };
        let extent = Point { x: f64::from(frame.width), y: f64::from(frame.height) };
        // 1 and 2: the kinds of value that hold a point and a size.
        let set = |name: &str, kind: u32, value: &Point| -> i32 {
            let boxed = AXValueCreate(kind, (value as *const Point).cast());
            if boxed.is_null() {
                return -1;
            }
            let code = AXUIElementSetAttributeValue(element, text(name), boxed as Id);
            CFRelease(boxed);
            code
        };
        let codes = [set("AXPosition", 1, &at), set("AXSize", 2, &extent), set("AXPosition", 1, &at)];
        match codes.iter().find(|code| **code != 0) {
            None => Ok(()),
            Some(code) => Err(DesktopError::failed(format!("macOS: the window couldn't be moved or sized (accessibility error {code})"))),
        }
    }
}

/// The work area of the screen a frame is mostly on: the screen without the menu bar and the Dock, in desktop
/// points (from the top left of the main display).
fn work_area(frame: Rect) -> Rect {
    pooled(|| unsafe {
        let screens: Id = msg_send![class!(NSScreen), screens];
        let count: usize = if screens.is_null() { 0 } else { msg_send![screens, count] };
        // AppKit counts from the bottom left of the main display (the first screen), upwards.
        let main_height = if count > 0 {
            let main: Id = msg_send![screens, objectAtIndex: 0usize];
            let whole: CgRect = msg_send![main, frame];
            whole.height
        } else {
            0.0
        };
        let middle = (f64::from(frame.x) + f64::from(frame.width) / 2.0, f64::from(frame.y) + f64::from(frame.height) / 2.0);
        let mut chosen = None;
        for index in 0..count {
            let screen: Id = msg_send![screens, objectAtIndex: index];
            let whole: CgRect = msg_send![screen, frame];
            let visible: CgRect = msg_send![screen, visibleFrame];
            let top = main_height - (whole.origin.y + whole.height);
            let inside = middle.0 >= whole.origin.x && middle.0 < whole.origin.x + whole.width && middle.1 >= top && middle.1 < top + whole.height;
            let area = Rect {
                x: visible.origin.x.round() as i32,
                y: (main_height - (visible.origin.y + visible.height)).round() as i32,
                width: visible.width.round() as u32,
                height: visible.height.round() as u32,
            };
            if inside || chosen.is_none() {
                chosen = Some(area);
            }
            if inside {
                break;
            }
        }
        chosen.unwrap_or(frame)
    })
}

/// The window layer of the dialogs macOS shows on an app's behalf (`kCGModalPanelWindowLevel`).
const SYSTEM_DIALOG_LAYER: f64 = 8.0;

/// What a system dialog asks (its first line of text) and where the dialog itself is. Nothing when it can't be
/// read (no Accessibility permission).
///
/// SAFETY: must run inside an autorelease pool.
unsafe fn dialog_seen(window: &WindowInfo) -> Option<(String, Rect)> {
    if !permissions().1 {
        return None;
    }
    unsafe {
        in_window(window, |dialog| {
            let children = attribute(dialog, "AXChildren");
            let count: usize = if children.is_null() { 0 } else { msg_send![children, count] };
            let mut question = String::new();
            for index in 0..count {
                let child: Id = msg_send![children, objectAtIndex: index];
                if string_attribute(child.cast(), "AXRole") == "AXStaticText" {
                    question = string_attribute(child.cast(), "AXValue");
                    if !question.is_empty() {
                        break;
                    }
                }
            }
            if !children.is_null() {
                CFRelease(children as *const c_void);
            }
            Ok((question, frame_of(dialog).unwrap_or(window.frame)))
        })
        .ok()
    }
}

/// Comments in the pop-ups' scripts, so a pop-up shown by any copy of the agent is found by its command line.
const ASK_MARK: &str = "-- master-control take-over question";
const DONE_MARK: &str = "-- master-control take-over done";

/// The app in front, as the system has it now. NSWorkspace's `frontmostApplication` is a copy a program without a
/// running main loop keeps from earlier: between two copies of one app (same bundle id) it went on naming the one
/// that had been in front. The Process Manager's `GetFrontProcess` (deprecated but still in every macOS, looked up by
/// name) asks every time; NSWorkspace is the fallback.
fn front_app_pid() -> i32 {
    #[repr(C)]
    struct SerialNumber {
        high: u32,
        low: u32,
    }
    type Front = unsafe extern "C" fn(*mut SerialNumber) -> i32;
    type Pid = unsafe extern "C" fn(*const SerialNumber, *mut i32) -> i32;
    static CALLS: std::sync::OnceLock<Option<(Front, Pid)>> = std::sync::OnceLock::new();
    let calls = CALLS.get_or_init(|| {
        // SAFETY: looks names up among the libraries already loaded (ApplicationServices is linked); a missing name
        // gives null. When present, the calls have had these shapes since Mac OS X 10.0.
        unsafe {
            let front = libc::dlsym(libc::RTLD_DEFAULT, c"GetFrontProcess".as_ptr());
            let pid = libc::dlsym(libc::RTLD_DEFAULT, c"GetProcessPID".as_ptr());
            (!front.is_null() && !pid.is_null()).then(|| (std::mem::transmute::<*mut c_void, Front>(front), std::mem::transmute::<*mut c_void, Pid>(pid)))
        }
    });
    if let Some((front, pid_of)) = calls {
        let mut process = SerialNumber { high: 0, low: 0 };
        let mut pid = -1;
        // SAFETY: both point at locals.
        if unsafe { front(&mut process) } == 0 && unsafe { pid_of(&process, &mut pid) } == 0 && pid > 0 {
            return pid;
        }
    }
    pooled(|| unsafe {
        let workspace: Id = msg_send![class!(NSWorkspace), sharedWorkspace];
        let front: Id = msg_send![workspace, frontmostApplication];
        if front.is_null() { -1 } else { msg_send![front, processIdentifier] }
    })
}

/// The window server's number for the window an accessibility element is, which is also the window's id in the
/// window list. Asked through a call macOS has but doesn't publish; where it is missing, windows are matched by
/// title and place instead.
fn window_number(element: *mut c_void) -> Option<u64> {
    type Lookup = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
    static LOOKUP: std::sync::OnceLock<Option<Lookup>> = std::sync::OnceLock::new();
    let lookup = LOOKUP.get_or_init(|| {
        // SAFETY: looks a name up among the libraries already loaded; a missing name gives null.
        let found = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"_AXUIElementGetWindow".as_ptr()) };
        // SAFETY: when present, the function has had this shape in every macOS release that has it.
        (!found.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, Lookup>(found) })
    });
    let mut number = 0u32;
    // SAFETY: the element is live and the number a local.
    (unsafe { (*lookup)?(element, &mut number) } == 0 && number != 0).then_some(u64::from(number))
}

/// One Space, as the window server lists them: per screen, in order.
#[derive(Debug, Clone)]
struct Space {
    id: u64,
    display: String,
    current: bool,
    full_screen: bool,
}

/// The Spaces of every screen, the menu bar's screen first. Read through the window server's own calls, which
/// macOS has but doesn't publish (Mission Control and the Dock use them).
fn spaces() -> Result<Vec<Space>> {
    type Connection = unsafe extern "C" fn() -> i32;
    type Copy = unsafe extern "C" fn(i32) -> Id;
    static CALLS: std::sync::OnceLock<Option<(Connection, Copy)>> = std::sync::OnceLock::new();
    let calls = CALLS.get_or_init(|| {
        // SAFETY: looks names up among the libraries already loaded (AppKit brings the window server's); a missing
        // name gives null. When present, the calls have had these shapes in every release that has them.
        unsafe {
            let connection = libc::dlsym(libc::RTLD_DEFAULT, c"CGSMainConnectionID".as_ptr());
            let copy = libc::dlsym(libc::RTLD_DEFAULT, c"CGSCopyManagedDisplaySpaces".as_ptr());
            (!connection.is_null() && !copy.is_null()).then(|| (std::mem::transmute::<*mut c_void, Connection>(connection), std::mem::transmute::<*mut c_void, Copy>(copy)))
        }
    });
    let (connection, copy) = calls.ok_or_else(|| DesktopError::not_supported("this macOS doesn't let Spaces be read"))?;
    pooled(|| unsafe {
        let displays = copy(connection());
        if displays.is_null() {
            return Err(DesktopError::failed("macOS: the Spaces couldn't be read"));
        }
        let number = |object: Id| -> u64 { if object.is_null() { 0 } else { msg_send![object, unsignedLongLongValue] } };
        let mut spaces = Vec::new();
        let count: usize = msg_send![displays, count];
        for index in 0..count {
            let display: Id = msg_send![displays, objectAtIndex: index];
            let value = |of: Id, key: &str| -> Id { msg_send![of, objectForKey: text(key)] };
            let name = string_of(value(display, "Display Identifier"));
            let current_space = value(display, "Current Space");
            let current = if current_space.is_null() { 0 } else { number(value(current_space, "ManagedSpaceID")) };
            let list = value(display, "Spaces");
            let listed: usize = if list.is_null() { 0 } else { msg_send![list, count] };
            for at in 0..listed {
                let space: Id = msg_send![list, objectAtIndex: at];
                let id = number(value(space, "ManagedSpaceID"));
                // 0 is a desktop; 4 an app in full screen.
                let full_screen = number(value(space, "type")) == 4;
                spaces.push(Space { id, display: name.clone(), current: id == current, full_screen });
            }
        }
        CFRelease(displays as *const c_void);
        Ok(spaces)
    })
}

/// What has the keyboard inside an app: its role and name, as the tree would tell them.
fn keyboard_owner_of(pid: u32) -> Option<(String, String)> {
    pooled(|| unsafe {
        let app = AXUIElementCreateApplication(pid as i32);
        if app.is_null() {
            return None;
        }
        AXUIElementSetMessagingTimeout(app, 1.0);
        let focused = attribute(app, "AXFocusedUIElement");
        let owner = (!focused.is_null()).then(|| {
            let (role, name, _) = described(focused.cast());
            (mac_role(&role), name)
        });
        if !focused.is_null() {
            CFRelease(focused as *const c_void);
        }
        CFRelease(app);
        owner
    })
}

/// The window list's id of the window the app in front types into, when it tells.
fn focused_window_of(pid: i32) -> Option<u64> {
    if pid <= 0 || !unsafe { AXIsProcessTrusted() } {
        return None;
    }
    // SAFETY: the app element is released; attributes that come back null are not used.
    unsafe {
        let app = AXUIElementCreateApplication(pid);
        if app.is_null() {
            return None;
        }
        // An app that is busy must not hold up a look at the window list.
        AXUIElementSetMessagingTimeout(app, 0.5);
        let mut number = None;
        for name in ["AXFocusedWindow", "AXMainWindow"] {
            let window = attribute(app, name);
            if !window.is_null() {
                number = window_number(window.cast());
                CFRelease(window as *const c_void);
            }
            if number.is_some() {
                break;
            }
        }
        CFRelease(app);
        number
    }
}

/// An element's role in macOS's word, its name and what it holds, as the tree tells them.
unsafe fn described(element: *mut c_void) -> (String, String, Option<String>) {
    unsafe {
        let role = string_attribute(element, "AXRole");
        let held = string_attribute(element, "AXValue");
        let title = string_attribute(element, "AXTitle");
        // A label's text is what it holds; other things are named by their title, or failing that their description.
        if role == "AXStaticText" {
            return (role, held, None);
        }
        let name = if title.is_empty() { string_attribute(element, "AXDescription") } else { title };
        let value = Some(held).filter(|held| !held.is_empty() || matches!(role.as_str(), "AXTextField" | "AXTextArea" | "AXSearchField"));
        (role, name, value)
    }
}

/// Selects everything in the text field that has the keyboard in an app. False when what has the keyboard isn't
/// text whose selection can be set.
unsafe fn select_everything(pid: u32) -> bool {
    unsafe {
        let app = AXUIElementCreateApplication(pid as i32);
        if app.is_null() {
            return false;
        }
        AXUIElementSetMessagingTimeout(app, 3.0);
        let focused = attribute(app, "AXFocusedUIElement");
        let mut done = false;
        if !focused.is_null() {
            let field: *mut c_void = focused.cast();
            if settable(field, "AXSelectedTextRange") {
                let length: isize = string_attribute(field, "AXNumberOfCharacters").parse().unwrap_or(0);
                // 4: a range of characters, as a start and a length.
                let everything: [isize; 2] = [0, length];
                let range = AXValueCreate(4, everything.as_ptr().cast());
                if !range.is_null() {
                    done = AXUIElementSetAttributeValue(field, text("AXSelectedTextRange"), range.cast()) == 0;
                    CFRelease(range);
                }
            }
            CFRelease(focused as *const c_void);
        }
        CFRelease(app);
        done
    }
}

/// Chooses the item of an app's menus that has this Command shortcut, if there is one. `modifiers` are the keys
/// held besides Command, as the menus count them: 1 Shift, 2 Option, 4 Control.
unsafe fn choose_menu_item(pid: u32, character: char, modifiers: u32) -> bool {
    unsafe fn search(element: *mut c_void, character: char, modifiers: u32, depth: u32) -> bool {
        unsafe {
            let children = attribute(element, "AXChildren");
            let count: usize = if children.is_null() { 0 } else { msg_send![children, count] };
            let mut chosen = false;
            for index in 0..count {
                let child: Id = msg_send![children, objectAtIndex: index];
                let child: *mut c_void = child.cast();
                let shortcut = string_attribute(child, "AXMenuItemCmdChar");
                let same_key = shortcut.chars().count() == 1 && shortcut.chars().next().is_some_and(|key| key.eq_ignore_ascii_case(&character));
                if same_key && string_attribute(child, "AXMenuItemCmdModifiers").parse::<u32>().unwrap_or(0) == modifiers {
                    chosen = flag_attribute(child, "AXEnabled", true) && AXUIElementPerformAction(child, text("AXPress")) == 0;
                } else if depth < 4 {
                    chosen = search(child, character, modifiers, depth + 1);
                }
                if chosen {
                    break;
                }
            }
            if !children.is_null() {
                CFRelease(children as *const c_void);
            }
            chosen
        }
    }
    unsafe {
        let app = AXUIElementCreateApplication(pid as i32);
        if app.is_null() {
            return false;
        }
        AXUIElementSetMessagingTimeout(app, 3.0);
        let bar = attribute(app, "AXMenuBar");
        let chosen = !bar.is_null() && search(bar.cast(), character, modifiers, 0);
        if !bar.is_null() {
            CFRelease(bar as *const c_void);
        }
        CFRelease(app);
        chosen
    }
}

/// What a click on this element would do, done through assistive technology: a text field takes the keyboard,
/// anything else is pressed — it, or the nearest thing around it that can be.
unsafe fn press_or_focus(found: *mut c_void, window: &WindowInfo) -> Result<String> {
    unsafe {
        // The app answers for whichever of its windows is at the point; it has to be the one that was named.
        let in_window = attribute(found, "AXWindow");
        if !in_window.is_null() {
            let title = string_attribute(in_window.cast(), "AXTitle");
            CFRelease(in_window as *const c_void);
            if title != window.title {
                return Err(DesktopError::failed(format!("the app's window \"{title}\" is at that point, not \"{}\", so nothing was sent", window.title)));
            }
        }
        let mut at = found;
        let mut owned: Vec<Id> = Vec::new();
        let mut outcome = None;
        for _ in 0..5 {
            let (role, name, _) = described(at);
            let what = format!("the {} \"{}\"", mac_role(&role), name);
            if matches!(role.as_str(), "AXTextField" | "AXTextArea" | "AXSearchField" | "AXComboBox") {
                let yes: Id = msg_send![class!(NSNumber), numberWithBool: objc::runtime::YES];
                outcome = Some(match AXUIElementSetAttributeValue(at, text("AXFocused"), yes) {
                    0 => Ok(format!("gave the keyboard to {what}")),
                    code => Err(DesktopError::failed(format!("macOS: {what} didn't take the keyboard (accessibility error {code})"))),
                });
                break;
            }
            if role == "AXWindow" || role.is_empty() {
                break;
            }
            match AXUIElementPerformAction(at, text("AXPress")) {
                0 => {
                    outcome = Some(Ok(format!("pressed {what}")));
                    break;
                }
                // Not something that can be pressed: what it sits in may be.
                -25205 | -25206 | -25208 => {
                    let parent = attribute(at, "AXParent");
                    if parent.is_null() {
                        break;
                    }
                    owned.push(parent);
                    at = parent.cast();
                }
                code => {
                    outcome = Some(Err(DesktopError::failed(format!("macOS: {what} didn't do it (accessibility error {code})"))));
                    break;
                }
            }
        }
        for parent in owned {
            CFRelease(parent as *const c_void);
        }
        outcome.unwrap_or_else(|| Err(DesktopError::not_supported("nothing at that point can be pressed without the pointer; leave `background` out to click it for real")))
    }
}

unsafe fn settable(element: *mut c_void, name: &str) -> bool {
    let mut answer = 0u8;
    unsafe { AXUIElementIsAttributeSettable(element, text(name), &mut answer) == 0 && answer != 0 }
}

/// Does one thing to an element, after checking it is still the one the tree showed.
unsafe fn perform(element: *mut c_void, target: super::Target, action: &super::ElementAction) -> Result<super::Acted> {
    use super::{Acted, ElementAction};
    unsafe {
        let (role, name, _) = described(element);
        target.check(&mac_role(&role), &name)?;
        let cannot = |what: &str| DesktopError::not_supported(format!("a {} can't be {what}", target.role));
        // The accessibility errors that mean "this element doesn't do that", and the one for an element that is gone.
        let done = |code: i32, what: &str| match code {
            0 => Ok(()),
            -25205 | -25206 | -25208 => Err(cannot(what)),
            -25202 => Err(DesktopError::gone("the app says it no longer exists")),
            other => Err(DesktopError::failed(format!("macOS: the app didn't do it (accessibility error {other})"))),
        };
        let yes_or_no = |set: bool| -> Id { msg_send![class!(NSNumber), numberWithBool: if set { objc::runtime::YES } else { objc::runtime::NO }] };
        match action {
            ElementAction::Press => {
                done(AXUIElementPerformAction(element, text("AXPress")), "pressed")?;
                Ok(Acted::default())
            }
            ElementAction::Focus => {
                if !settable(element, "AXFocused") {
                    return Err(cannot("given the keyboard"));
                }
                done(AXUIElementSetAttributeValue(element, text("AXFocused"), yes_or_no(true)), "given the keyboard")?;
                Ok(Acted::default())
            }
            ElementAction::SetValue(wanted) => {
                if !settable(element, "AXValue") {
                    return Err(cannot("given a value"));
                }
                let current = attribute(element, "AXValue");
                let numeric: bool = !current.is_null() && msg_send![current, isKindOfClass: class!(NSNumber)];
                if !current.is_null() {
                    CFRelease(current as *const c_void);
                }
                let value: Id = if numeric {
                    let number: f64 = wanted.trim().parse().map_err(|_| DesktopError { code: "bad_input", message: format!("it holds a number, and \"{wanted}\" isn't one") })?;
                    msg_send![class!(NSNumber), numberWithDouble: number]
                } else {
                    text(wanted)
                };
                done(AXUIElementSetAttributeValue(element, text("AXValue"), value), "given a value")?;
                Ok(Acted { value: Some(string_attribute(element, "AXValue")), ..Acted::default() })
            }
            ElementAction::Toggle(wanted) => {
                if !matches!(role.as_str(), "AXCheckBox" | "AXSwitch" | "AXToggle" | "AXRadioButton") {
                    return Err(cannot("ticked"));
                }
                let on = |element| string_attribute(element, "AXValue") == "1";
                if *wanted != Some(on(element)) {
                    done(AXUIElementPerformAction(element, text("AXPress")), "ticked")?;
                }
                Ok(Acted { on: Some(on(element)), ..Acted::default() })
            }
            ElementAction::Expand(wanted) => {
                let Some(attribute) = ["AXExpanded", "AXDisclosing"].into_iter().find(|name| settable(element, name)) else {
                    return Err(cannot("opened or closed"));
                };
                done(AXUIElementSetAttributeValue(element, text(attribute), yes_or_no(*wanted)), "opened or closed")?;
                Ok(Acted { expanded: Some(flag_attribute(element, attribute, *wanted)), ..Acted::default() })
            }
            ElementAction::Select => {
                if settable(element, "AXSelected") {
                    done(AXUIElementSetAttributeValue(element, text("AXSelected"), yes_or_no(true)), "selected")?;
                } else if matches!(role.as_str(), "AXRadioButton" | "AXMenuItem" | "AXTab") {
                    done(AXUIElementPerformAction(element, text("AXPress")), "selected")?;
                } else {
                    return Err(cannot("selected"));
                }
                Ok(Acted::default())
            }
        }
    }
}

/// One attribute of an accessibility element, or null. The caller releases what it gets.
unsafe fn attribute(element: *mut c_void, name: &str) -> Id {
    let mut value: Id = std::ptr::null_mut();
    if unsafe { AXUIElementCopyAttributeValue(element, text(name), &mut value) } != 0 {
        return std::ptr::null_mut();
    }
    value
}

/// An attribute as text: a string as it is, a number or a yes/no as it prints. Empty when there is none.
unsafe fn string_attribute(element: *mut c_void, name: &str) -> String {
    unsafe {
        let value = attribute(element, name);
        if value.is_null() {
            return String::new();
        }
        let is_string: bool = msg_send![value, isKindOfClass: class!(NSString)];
        let is_number: bool = msg_send![value, isKindOfClass: class!(NSNumber)];
        let said = if is_string {
            string_of(value)
        } else if is_number {
            string_of(msg_send![value, stringValue])
        } else {
            String::new()
        };
        CFRelease(value as *const c_void);
        said
    }
}

unsafe fn flag_attribute(element: *mut c_void, name: &str, otherwise: bool) -> bool {
    unsafe {
        let value = attribute(element, name);
        if value.is_null() {
            return otherwise;
        }
        let is_number: bool = msg_send![value, isKindOfClass: class!(NSNumber)];
        let set: bool = if is_number { msg_send![value, boolValue] } else { otherwise };
        CFRelease(value as *const c_void);
        set
    }
}

/// Where an element is on the desktop, from its position and its size.
unsafe fn frame_of(element: *mut c_void) -> Option<Rect> {
    unsafe {
        let (position, size) = (attribute(element, "AXPosition"), attribute(element, "AXSize"));
        let mut at = Point::default();
        let mut extent = Point::default();
        // 1 and 2: the kinds of value that hold a point and a size.
        let read = !position.is_null() && !size.is_null() && AXValueGetValue(position as *const c_void, 1, (&mut at as *mut Point).cast()) && AXValueGetValue(size as *const c_void, 2, (&mut extent as *mut Point).cast());
        for value in [position, size] {
            if !value.is_null() {
                CFRelease(value as *const c_void);
            }
        }
        (read && extent.x >= 1.0 && extent.y >= 1.0).then(|| Rect { x: at.x.round() as i32, y: at.y.round() as i32, width: extent.x.round() as u32, height: extent.y.round() as u32 })
    }
}

/// macOS's role names in the words used on every platform.
pub fn mac_role(role: &str) -> String {
    let common = match role {
        "AXButton" | "AXDisclosureTriangle" | "AXMenuButton" => "button",
        "AXTextField" | "AXTextArea" | "AXSecureTextField" | "AXSearchField" => "text",
        "AXStaticText" => "label",
        "AXCheckBox" => "check_box",
        "AXRadioButton" => "radio_button",
        "AXPopUpButton" | "AXComboBox" => "combo_box",
        "AXMenuBar" => "menu_bar",
        "AXMenu" => "menu",
        "AXMenuItem" | "AXMenuBarItem" => "menu_item",
        "AXWindow" => "window",
        "AXSheet" | "AXDialog" => "dialog",
        "AXGroup" | "AXScrollArea" | "AXSplitGroup" | "AXLayoutArea" => "pane",
        "AXList" => "list",
        "AXRow" => "list_item",
        "AXCell" => "cell",
        "AXTable" => "table",
        "AXOutline" => "tree",
        "AXTabGroup" => "tab_list",
        "AXImage" => "image",
        "AXSlider" => "slider",
        "AXLink" => "link",
        "AXToolbar" => "tool_bar",
        "AXScrollBar" => "scroll_bar",
        "AXProgressIndicator" => "progress_bar",
        "AXWebArea" => "document",
        "AXIncrementor" => "spinner",
        // The rest under macOS's own name, without its prefix: AXColorWell becomes color_well.
        other => {
            let name = other.strip_prefix("AX").unwrap_or(other);
            let mut words = String::new();
            for (index, character) in name.chars().enumerate() {
                if character.is_uppercase() && index > 0 {
                    words.push('_');
                }
                words.extend(character.to_lowercase());
            }
            return words;
        }
    };
    common.to_string()
}

struct Reading {
    limits: super::TreeLimits,
    read: usize,
    cut: bool,
}

impl Reading {
    /// SAFETY: `element` is a live accessibility element.
    unsafe fn element(&mut self, element: *mut c_void, depth: u32) -> super::Element {
        self.read += 1;
        unsafe {
            let (role, name, value) = described(element);
            let mut read = super::Element {
                role: mac_role(&role),
                name,
                value,
                frame: frame_of(element),
                enabled: flag_attribute(element, "AXEnabled", true),
                focused: flag_attribute(element, "AXFocused", false),
                children: Vec::new(),
            };
            if depth >= self.limits.depth {
                return read;
            }
            let children = attribute(element, "AXChildren");
            let count: usize = if children.is_null() { 0 } else { msg_send![children, count] };
            for index in 0..count {
                if self.read >= self.limits.elements {
                    self.cut = true;
                    break;
                }
                let child: Id = msg_send![children, objectAtIndex: index];
                read.children.push(self.element(child.cast(), depth + 1));
            }
            if !children.is_null() {
                CFRelease(children as *const c_void);
            }
            read
        }
    }
}

#[cfg(test)]
mod holder_tests {
    use super::*;

    #[test]
    fn each_permission_is_reported_and_a_missing_one_says_where_to_switch_it_on() {
        let all = permission_lines([true, true, true], "/Applications/Master Control.app");
        assert_eq!(all, ["Accessibility: on", "Screen Recording: on", "Full Disk Access: on"]);
        let none = permission_lines([false, false, false], "/Applications/Master Control.app");
        assert_eq!(none.len(), 3);
        for (line, pane) in none.iter().zip(["Accessibility", "Screen & System Audio Recording", "Full Disk Access"]) {
            assert!(line.contains("missing") && line.contains(pane) && line.contains("/Applications/Master Control.app"), "{line}");
        }
    }

    #[test]
    fn the_holder_is_the_app_a_program_is_in_or_the_program_itself() {
        assert_eq!(holder_of("/Applications/Claude.app/Contents/MacOS/Claude"), "/Applications/Claude.app");
        assert_eq!(holder_of("/Users/x/.local/opt/master-control/mctl"), "/Users/x/.local/opt/master-control/mctl");
        // A program started under this test is held to whatever started the test run, which exists.
        assert!(std::path::Path::new(&permissions_holder()).exists(), "{}", permissions_holder());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_disk_access_is_opened_the_first_time_only() {
        let folder = std::env::temp_dir().join(format!("mc-asked-{}", std::process::id()));
        let mark = folder.join("home").join("asked-full-disk-access");
        assert!(first_time(&mark), "never asked: open it");
        assert!(!first_time(&mark) && !first_time(&mark), "asked before: not again");
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(first_time(&mark), "after Cleanup took the folder away, once more");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn roles_get_the_common_words() {
        for (mac, common) in [("AXButton", "button"), ("AXTextField", "text"), ("AXStaticText", "label"), ("AXCheckBox", "check_box"), ("AXMenuItem", "menu_item"), ("AXWindow", "window"), ("AXGroup", "pane"), ("AXColorWell", "color_well"), ("AXUnknown", "unknown")] {
            assert_eq!(mac_role(mac), common, "{mac}");
        }
    }

    #[test]
    fn keys_have_their_mac_numbers() {
        for (key, code) in [(Key::Char('a'), 0), (Key::Char('S'), 1), (Key::Char('v'), 9), (Key::Char('b'), 11), (Key::Char('1'), 18), (Key::Char('5'), 23), (Key::Char('6'), 22), (Key::Char('0'), 29), (Key::Char('l'), 37), (Key::Char('m'), 46), (Key::Char('.'), 47), (Key::Char('`'), 50), (Key::Enter, 36), (Key::Escape, 53), (Key::Meta, 55), (Key::F(1), 122), (Key::F(5), 96), (Key::F(12), 111), (Key::Left, 123), (Key::Up, 126)] {
            assert_eq!(key_code(key), Some(code), "{key:?}");
        }
        assert_eq!(key_code(Key::Char('é')), None, "typed as text, not pressed as a key");
        assert_eq!(key_code(Key::Insert), None);
        assert_eq!(key_code(Key::F(21)), None);
        assert_eq!((modifier_flag(Key::Meta), modifier_flag(Key::Char('a'))), (COMMAND, 0));
    }

    #[test]
    fn keys_carry_the_flags_a_real_keyboard_gives_them() {
        // Mission Control's "Move right a space" is stored as Control and Fn (0x840000): an arrow needs Fn to match.
        assert_eq!((CONTROL | own_flags(Key::Right)) & 0x84_0000, 0x84_0000);
        assert_eq!(own_flags(Key::Left), SECONDARY_FN | NUMERIC_PAD);
        assert_eq!((own_flags(Key::F(5)), own_flags(Key::PageDown)), (SECONDARY_FN, SECONDARY_FN));
        assert_eq!((own_flags(Key::Char('a')), own_flags(Key::Enter), own_flags(Key::Ctrl)), (0, 0, 0));
    }
}
