# Master Control: specification

Master Control lets a coding agent work a computer the way a person at its desk would, and watch everything an app
under test does while it runs. It is for coding, testing and QA of apps written with agentic coders such as Claude
Code. "Master Control" is a working name.

Status: in development. Built and tested so far: the agent's core (§5) with `status`, `exec`, `job`, `jobs`, `kill`,
`push` and `pull` on macOS, Linux and Windows; the event store (§4.2); and on Linux (X11, and GNOME on Wayland) and Windows the screen,
input and window-content tools `screenshot`, `windows`, `focus`, `click`, `double_click`, `right_click`, `move`,
`drag`, `scroll`, `type_text`, `key`, `clipboard_get`, `clipboard_set`, `tree`, `find`, `wait_for` and the element
actions `press`, `set_value`, `toggle`, `expand` and `select` (§3); and on
Linux (x86-64) and Windows observation of a started command with `observe_start`, `observe_stop`, `events`,
`summary`, `logs` and `sessions` (§4): process, file, network and memory events, crashes, allowed folders and
guards; on Linux also system-call events, on Windows registry events. On macOS the same screen, input and
window-content tools and observation are built too, with less detail in the events (§4.3). On all three, the
agent asks the person using a machine before taking over its mouse and keyboard (`take_over`, §3.4).
Where a tool isn't built for a system yet it answers "not supported". Everything else is design.
The build order is in the last section before the reference apps; the open decisions and probes are entries in
[enhancements.md](enhancements.md). Points that need a probe before they can be promised are marked **to prove**.

## 1. What it does

1. **Control.** The agent sees the screen, reads what is on it, and uses the keyboard and mouse (or touch) as a user
   would. It can also run commands, copy files, install and start apps.
2. **Observation.** The agent names a target app, and Master Control records what that app and its child processes
   do, in the foreground and the background: system calls, file reads and writes, registry and settings changes,
   memory activity, network connections in and out, logs, windows and dialogs, crashes and hangs. The agent can
   follow this live, search it afterwards, and get a verdict at the end of a run.
3. **One interface** for both, the same on every platform: an MCP server, an HTTP API and a command-line tool.

Machines it works on: Linux, Windows and macOS; real hardware and virtual machines.

## 2. Parts

| Part | Runs on | What it is |
|---|---|---|
| **Agent** | the machine under test | One self-contained program per platform, running in the signed-in desktop session. Does the capture, input, tracing and storage. Serves the HTTP API and MCP on the loopback interface, protected by a token. A small elevated helper does the work that needs admin or root (kernel tracing, packet capture). |
| **Master** (`mctl`) | the one machine the AI agent runs on and is signed in to | Command-line tool and stdio MCP server. Has full control of itself and of its workers: it finds workers on the local network, pairs with them, and gives the AI agent one tool set with a `machine` argument, where `master` is the master's own machine and the other names are workers. Nothing is signed in on the workers. |
| **Worker** | every other machine | The agent started with `--worker`: it listens on the network for its one master and announces itself every two seconds. Its master has full control of it; nobody else has any. |
| **Agentless back ends** | the controller or the VM host | For machines that can't run an agent (an installer screen, a crashed OS, a locked-down device): a VM's display and input through its hypervisor, or a physical machine through a KVM-over-IP device. Control only, plus whatever the hypervisor can observe. |

The agent on a machine can also be used directly by a coding agent running on that same machine, with no controller.

## 3. Control

### 3.1 Tools

Names are the same in MCP, HTTP (`POST /v1/<tool>`) and the CLI (`mctl call MACHINE TOOL [JSON]`).

| Tool | What it does |
|---|---|
| `status` | Agent version, platform, session type, whether the helper is elevated, which capabilities work here |
| `screenshot` | The whole screen, one display, one window or a region; returns an image and a capture id. A returned picture is kept to a 1080p screen's worth of pixels (at most 2576 on a side), what Claude's models take in unshrunk, so their positions stay its pixels; `full_size` keeps every pixel, `max_width` shrinks it further, and a picture saved with `save_to` is full size |
| `windows` | Open windows (title, app, pid, frame, stacking order, state). On macOS the dialogs the system shows for an app (a permission prompt, an alert) are listed too, titled with their question, so the element tools can read and answer them |
| `tree` | One window's accessibility tree: role, name, value, frame and state of each element, with element ids tied to that capture. `interactive` (also on `find`) keeps only what can be acted on: controls (buttons, fields, check boxes, radio buttons, combo boxes, menu items, list and tree items, tabs, links, sliders, spinners, scroll bars, cells) with a place on screen of some size, and whatever has the keyboard; ids stay those of the whole tree |
| `find`, `wait_for` | Find elements by role or text; wait until an element, window or text appears or goes |
| `press`, `set_value`, `toggle`, `expand`, `select` | Act on one element by its id, through assistive technology: the pointer and the keyboard are left alone and the window needn't be in front. Press does what a click would; set_value replaces a field's text or a slider's number; toggle ticks or unticks (to a wanted state, or flipped); expand opens or closes what unfolds; select picks an item among its siblings. The element is found again by the way the tree led to it and must still have the role and name it had (`element_gone` otherwise); `not_supported` when that kind of element can't do it. Built on UI Automation's control patterns (Windows), AT-SPI's actions, editable text, value and selection (Linux) and AX actions and attributes (macOS). Known limit: GTK 4.14's check boxes offer assistive technology nothing to tick them with; the refusal says to click instead |
| `batch` | Several tools one after another in one call, to save round trips. Each step is `{tool, args}`; a value may be taken from an earlier step's answer with `{from_step, path}` (an element id a `find` in the same batch answered, a session number). The list is checked whole before anything runs; it stops at the first refused step unless `keep_going`; the answer lists each step's result or error. Up to 30 steps, no batch inside a batch. Through the master a batch is one trip to the worker. Each step is written to the audit log on its own |
| `type_text`, `key` with `element` | The element is given the keyboard first (through assistive technology; where a toolkit offers no way, by a click on it), so the keys go into it rather than into whatever in the window had the keyboard. The answer carries `into`: the role and name of what had the keyboard, on macOS and Windows |
| `click`, `type_text`, `key` with `background` (macOS) | The same three tools, leaving the pointer, the real keyboard and the window order alone. A click presses what is at the point (it, or the nearest thing around it that can be pressed) or gives a text field the keyboard, through AX. Text and keys are key events handed to the window's app only (`CGEventPostToPid`); the window is first made the app's own main window, which does not bring the app forward. A shortcut with Command chooses the menu item that has it, because the key events themselves reach a background app only some of the time. Double, right and middle clicks, drags and scrolling refuse `background`. Other systems answer `not_supported` |
| `click`, `double_click`, `right_click`, `move`, `drag`, `scroll` | Pointer actions at screen coordinates or on an element id. The three clicks take `hold`: modifier keys (`ctrl`, `shift`, `alt`, `cmd`/`win`, or several) pressed before the button and released after it, whatever happened, for adding to a selection or selecting a range. On an element of a GTK 4 app, whose places leave out every container's padding (24 pixels in a libadwaita dialog), a plain left click doesn't use the pointer: it presses the element through its click action, or brings the keyboard to a field with Tab and puts the caret at the end of its text (never while a text view has the keyboard, where Tab is typed); anything else, and every other kind of click, goes to the reported place. `type_text` and `key` with an element give a GTK 4 element the keyboard with Tab the same way |
| `type_text`, `key` | Text and key chords, sent only once the named target window has the focus. `type_text` takes `clear` (the field's text selected from start to end and deleted first: Select All is a command some fields lack), `caret` (`start` or `end` of the field's text first: Ctrl+Home or Ctrl+End, Command+Up or Command+Down on macOS) and `enter` (Enter pressed after); with `clear` or `enter` the text may be left out. All of them work with `background` on macOS |
| `focus` | Bring a window to the front; refused unless it then has the focus |
| `arrange` | Move and size a window (x, y, width, height as `windows` gives the frame; what is left out stays), or set its state: normal, minimized, maximized (the work area of its screen). A minimized or maximized window given a place is restored first, and the window isn't brought to the front. The answer is the window as it then is, read back, with `asked` when the app or the window manager kept it to another place or size. Windows: `SetWindowPos` (allowing for the invisible border the drawn frame leaves out) and `ShowWindow`. macOS: AX position, size, minimized and full screen; maximized is the screen's visible frame; a minimized window leaves `windows` but is still found by its id. GNOME: the shell extension (Mutter's `move_resize_frame`, `minimize`, `maximize`). X11: EWMH (`_NET_MOVERESIZE_WINDOW`, `_NET_WM_STATE`, `WM_CHANGE_STATE`); with no window manager the window is configured directly, and states answer `not_supported` |
| `clipboard_get`, `clipboard_set` | Read and set the clipboard's text |
| `exec`, `job`, `jobs`, `kill` | Run a command (optionally elevated), follow a long one, stop it. What a command starts outlives a restart of the agent: on Linux, where the worker is a systemd user service, each command runs in a scope of its own (`systemd-run --user --scope`). On Windows a command gets only its own input and output from the agent, never the agent's open connections, so a request ends when the agent does |
| `push`, `pull` | Copy files to and from the machine |
| `apps`, `launch` | The apps the system's launcher offers, by the names it shows and an id: the Start menu on Windows (`Get-StartApps`: desktop programs and Store apps), the Applications folders on macOS (`/Applications`, `/System/Applications`, their Utilities, `~/Applications`), the desktop entries on Linux (the XDG data folders, Flatpak's and Snap's; hidden entries left out, the user's own hiding the system's of the same file name). `launch` starts one by its name (exactly, in any case, or a part only one name has) or id, as the launcher would: through the shell on Windows (`shell:AppsFolder`, so it runs with the user's rights, not the agent's), `open -a` on macOS, `gio launch` on Linux; then it waits up to `wait_s` (10 by default) for a new titled window and answers with it, or with `window` null and a note |
| `desktops` | The virtual desktops, numbered from 1 in the system's order, each with its name (empty when it has none) and whether it is shown; `action` `switch`, `create` (added at the end) or `remove` (its windows go to another, as the system does it; the only desktop can't be), by `number`. The answer is the list once it shows the change, read back (`failed` after 4 s otherwise). Windows: the list, the one shown and the names are Explorer's (`VirtualDesktops` in the user's registry); changes are its own documented shortcuts (Win+Ctrl+Left/Right, Win+Ctrl+D, Win+Ctrl+F4, the desktop to remove shown first). GNOME: the shell extension (Mutter's workspace manager; with dynamic workspaces, GNOME itself also adds and removes empty ones). X11: EWMH (`_NET_NUMBER_OF_DESKTOPS`, `_NET_CURRENT_DESKTOP`, `_NET_DESKTOP_NAMES`; only the last desktop can be removed); with no window manager, `not_supported`. macOS: the Spaces of every screen through the window server's unpublished `CGSCopyManagedDisplaySpaces` (an app in full screen is a Space named "full screen"), switched on the menu bar's screen with the system's Control-Left and Control-Right shortcuts; macOS offers no way to add or remove Spaces but Mission Control's own screen, so those answer `not_supported` |
| `listen_start`, `listen_stop` | Record what the machine plays and say what was heard: each sound's times, level and pitch, and the recording as a WAV file (§3.5) |
| `take_over` | Ask the person using the machine to let the agent take over its mouse and keyboard, hand it back, or say how things stand (§3.4) |
| `install`, `stop` (not built) | Install and stop an app or package |
| `record_start`, `record_stop` (not built) | Video of the screen or one window during a test |

### 3.2 Rules for input

- Coordinates are always the pixels of the screenshot the agent last received; the agent maps scaled pictures and
  pictures of one window or region back to the desktop. Every screenshot has a `capture` number, and an action can
  name an earlier one.
- Keys and text must name their target window (its id, its title, or a part of the title only one window has) and
  are refused unless that window got the focus, so they never land in whatever happens to be in front. A pointer
  action may name a window; it is then brought to the front first, and a position outside it is refused.
- `type_text` types the characters themselves, whatever the keyboard layout has keys for. `key` presses keys and
  chords by name (`enter`, `f5`, `ctrl+shift+t`) and always releases what it pressed.
- Every action answers with one of: **delivered**, **refused** with an exact reason (`window_not_found`,
  `focus_refused`, `user_declined` (§3.4), `bad_input` for a point off the screen or outside the window; later also blocked by a
  higher-privilege window, element gone), or `not_supported` here. It never reports success it can't confirm: a
  pointer that didn't arrive where it was sent is an error.
- `tree` lists a window's elements, parents before children, each with an id, its depth, role, name, value and
  place. Roles use the same words on every platform where there is one (`button`, `text`, `label`, `check_box`,
  `menu_item`, `tab`…). To keep the list short, `enabled` is given only when false and `focused` only when true.
  `find` returns the elements matching a role, a name or a value; `wait_for` waits for a window, or for a matching
  element in it, to appear or go, and answers `timed_out` otherwise.
- An element id is valid only for the tree it came from. `click`, `double_click`, `right_click` and `scroll` take
  an `element` instead of a position and go to its centre, bringing its window to the front; if the window has
  closed, moved or changed size since, the action is refused with `element_gone` and the agent must look again.
- A window whose app doesn't describe its contents answers `not_supported` to `tree`; pictures and positions
  still work on it.
- `clipboard_set` reads the clipboard back to confirm; `clipboard_get` gives null when it holds no text.

### 3.3 How each platform does it

| | Screen | Input | Reading the UI |
|---|---|---|---|
| **Linux, X11** | X11 capture (GetImage) | XTEST; characters the layout lacks through a borrowed keycode | AT-SPI over the accessibility bus; the agent switches on the session's "assistive technology is listening" flag, which makes Qt and Chromium apps describe themselves. A window's app is the one on the bus from the window's process or, for a Flatpak app (whose bus connection is its sandbox's proxy), from the same sandbox instance. Roles are named from AT-SPI's own list when an app gives only their numbers (AccessKit, under egui) |
| **Linux, GNOME on Wayland** | GNOME Shell's own screenshot, through Master Control's shell extension (`linux/gnome-extension/`, served on the session bus); the whole screen, Wayland and Xwayland windows alike, with no prompt | a virtual pointer and keyboard of the shell's own seat, through the same extension: real input to every app. Characters the layout lacks go through the input method into the focused text field | AT-SPI, as on X11. Positions count from the app's own part of the window (below the title bar the shell draws for an X11 app), since a Wayland app doesn't know where its window is |
| **Linux, other Wayland desktops** | not built | not built | AT-SPI |
| **Windows** | GDI today; Windows.Graphics.Capture for windows that GDI can't see | SendInput in the desktop session, text as Unicode | UI Automation |
| **macOS** | the system's own `screencapture`, for the rectangle asked for | Core Graphics events; text as the characters themselves; a second click soon after the first is sent as a double click | Accessibility (AX), for the window with the same title among its app's windows. Windows come from the window server's list |
| **VM, agentless** | the hypervisor's display (VNC or its own API) | the hypervisor's input channel | none (pictures only) |
| **Physical, agentless** | HDMI capture on a KVM-over-IP device | USB HID gadget keyboard and mouse | none (pictures only) |

On GNOME under Wayland, other programs get no window list, no picture of the screen and no input, and GNOME Shell
keeps its own D-Bus services for these to a few programs of its own. `mc-agent start` therefore installs a small
shell extension, `master-control@dunkelherzmann.github.io`, and enables it; GNOME Shell loads new extensions when
the user next signs in. It serves the window list (place, title, app, pid, focus), bringing a window forward, pictures
of any part of the screen, the pointer, buttons, the wheel, keys, text and the clipboard on the session bus, under
`io.github.dunkelherzmann.MasterControl`. The agent reaches it over the session bus alone, so it needs neither
`DISPLAY` nor `WAYLAND_DISPLAY`: a user service started before the desktop finds it too. Until it runs, `status`
reports no screen or input and says why. Pictures and input refuse while the screen is locked.

Permissions the user grants once: on macOS Screen Recording (pictures, and other apps' window titles) and
Accessibility (input, raising windows) for the agent, in System Settings; until then the tools that need one say
which, and to which program, and `status` lists what is still needed, `permissions_for` (the program macOS holds
responsible: the app that started this one, or the program itself when that app gave up the responsibility, as the
Claude app does for its MCP servers) and `permissions_advice` (what to switch on, and where). A program signed ad hoc
is known to macOS by the hash of its bytes, so on the Mac the master runs behind a small launcher (`mctl`, from
`mctl/src/bin/mctl-launch.rs`) that starts the master itself (`lib/mctl`) as its child: the permissions go to the
launcher, whose bytes stay the same from build to build, and a new master keeps them. `scripts/place.sh` puts the
launcher in place once, and again only when its source changes, and then says the permissions must be given again.
The launcher serves shells; the AI agents' MCP server on a Mac with the app installed is the app's own program run as
`master mcp` (`agents::Server`): the Claude app starts its servers disclaimed, each answering for itself, and macOS gives
a disclaimed launcher no Local Network (the workers can't be reached) while the app's program carries the app's grants
(org.mastercontrol.app). The app hands every helper the agent starts from its own program (`observe-run`,
`observe-events`, `listen-run`) to the agent. Start in the app then asks for what is missing: Accessibility and
Screen Recording through macOS's prompts, Full Disk Access (observation's system events) by opening its settings page
and showing the app in Finder; Local Network is asked by macOS the first time the app reaches a worker. The app's list
shows a Permissions line, and Start lists each permission as on or missing and where to switch it on. Every program put on the Mac (launcher, master, app, worker) is signed with Master Control's own identity,
"Master Control Local", a self-signed certificate in the login keychain made once by `scripts/mac-signing.sh make`, and a
fixed identifier (`org.mastercontrol.mctl-launch`, `.mctl`, `.app`, `.mc-agent`): macOS then knows each by that
certificate, not its bytes, so even a new launcher keeps its permissions. Until the identity is made they are signed ad
hoc, and the install warns with that command; once it is, `place.sh` puts an ad hoc launcher in place again and fails on
any copy still signed ad hoc (`mac-signing.sh check`). On macOS positions are in points, and a picture of a dense
display has more pixels than points, which the tools account for; on Windows the agent
starts at sign-in with highest privileges; on Linux the helper gets root.

A worker says what it has in `status`'s `permissions`, a line per permission, on or missing and what to do: on Linux
screen and input (on GNOME Wayland, through Master Control's extension, which the shell loads at sign-in), admin
rights without a password (Start's sudo rule) and the system's password dialogs (Start's polkit rule, where there is
polkit); on Windows highest privileges (the task) and the firewall rule with the networks it covers (read from
`Get-NetFirewallRule`'s profiles, at most once a minute); on macOS the worker's own program's Accessibility, Screen
Recording and Full Disk Access. The app reads them from the running worker, never from its own process (on Windows
the app isn't elevated; on a Mac the worker is another program), over the loopback API with the worker's token, at
most every five minutes, since the sudo check writes to Linux's log each time, and shows them as a Permissions line;
Start as Worker lists them once the new worker answers. On a Mac the app asks for and reports its own permissions in
the Master role only, and opens Full Disk Access's settings page the first time it is missing, not at every Start
(a mark in the agent's folder, removed by Cleanup).

### 3.4 Asking before taking over

A machine may have a person working at it. Before a tool uses the real pointer or keyboard or brings a window
forward (`click`, `double_click`, `right_click`, `move`, `drag`, `scroll`, `type_text`, `key` without `background`;
`focus`; `desktops` with an action), the agent checks whether a person used the real mouse, keyboard or touch screen
within the last 60 seconds. If so, a pop-up on that machine says an AI agent needs the computer (and, last, why, in
the agent's words), and asks the person to finish what they are doing and click OK; Cancel keeps the machine theirs. It has no time limit and no
default OK button (Return can't answer it by accident; Escape is Cancel), and the tool waits for the answer.

- **OK** lets the agent's session (one conversation through the master; every `mctl call` counts as one session)
  carry on without asking again while it keeps working. After a minute without input from that session, with the
  person back at the machine, the next such step asks again.
- **Cancel** is written to the machine's `take-over.log` (time, machine, session, reason) and refuses those steps
  with `user_declined`, saying what to tell the person, until the agent asks again with `take_over`.
- **Done**: when the session ends, after five quiet minutes, or on `take_over` with `release`, a pop-up with one OK
  button tells the person they can start using the computer again (only someone who was asked). The agent doesn't
  wait for it to be clicked. The pop-ups never cover each other: a question closes a "done" pop-up still open, and no "done"
  pop-up is shown while a question waits for its answer.
- `take_over` asks outright, with a `reason` shown in the pop-up (and in the ones the tools show later); nobody at
  the machine means nobody to ask, and the session goes ahead. `status` says how recently the machine was used,
  what the session was told and the last answers. `active_within_s` sets the time on that machine (0 never asks);
  it is kept in the agent's `take-over.json`.
- `background` actions and element actions (`press`, `set_value` and the rest) never ask: they leave the person's
  pointer, keyboard and window order alone. Input the agent itself sent never counts as a person's.

| | How recent input is known | The pop-up | Done |
|---|---|---|---|
| **macOS** | the HID system's own last-input time (`CGEventSourceSecondsSinceLastEventType`) | `display dialog` through `osascript`, the text passed as an argument | `display dialog` with one OK button |
| **Windows** | low-level mouse and keyboard hooks, which mark input a program sent (the agent's, a test's) and so count only a person's | `MessageBoxW`, on top, Cancel the default button | `MessageBoxW` with one OK button, on a thread of its own |
| **Linux, GNOME** | the shell's idle monitor, through the extension | a shell modal dialog from the extension, over everything; the agent asks for its answer until there is one | a shell modal dialog with one OK button |
| **Linux, X11 without GNOME** | not known: it never asks | | |

### 3.5 Listening

An agent can't hear, so a machine's sound is turned into what an agent can test: `listen_start` starts recording
what the machine plays, the agent does what should make a sound (rings a terminal's bell, raises an alert), and
`listen_stop` answers with each sound found: its start and end in seconds from the start, its peak and average level
in dBFS, and its main pitch in Hz (null for noise). The recording itself is kept as a 16-bit WAV file on the machine
(`wav`, or `save_to`), which the master fetches with `pull` to play or keep. `wait_for_sound_s` makes `listen_stop`
first wait, up to 60 s, for a sound to start and end (`timed_out` says whether one did); `threshold_dbfs` (default
-50) is the quietest level that counts. A recording stops by itself after `limit_s` (default 60, at most 600).

The sound is what the default output plays, taken before its volume and mute, so a muted machine is heard too, and
no sound driver is installed:

| | Where the sound comes from |
|---|---|
| **Linux** | PipeWire's monitor of the default output (`pw-record` with `stream.capture.sink`); PipeWire keeps a stand-in output when there is no sound card |
| **macOS** | ScreenCaptureKit's audio of the main display (macOS 13 and later), with the Screen Recording permission pictures already need; the agent's own sound left out |
| **Windows** | WASAPI loopback of the default output; a machine with no output device has nothing to listen to and says so |

The recording is made by a helper process (`listen-run`, the agent's own program started again), so it outlives the
call that started it, also on the master, which runs one process per call. macOS and Windows hand sound over only
while something plays, stamped with the time, so the gaps are filled with silence to keep the times true. How sounds
are found and measured (10 ms steps, parts closer than 100 ms joined, under 20 ms dropped, pitch by
autocorrelation from 50 Hz to 4 kHz) is shared code in `core/src/audio.rs`. Listening is passive, like a picture, so
it never asks to take over. Left for later: one app's sound only, and listening events in an observation session.

## 4. Observation

### 4.1 Sessions

`observe_start` names a target: a command to run, a running pid, an app or package name. The session follows the
target's whole process tree. `observe_stop` ends it and returns the verdict. Several sessions can run at once.
Built: a command the session starts, or a running program by its pid; by app or package name is not built yet.

Each session has a folder in the agent's own: the event store, the target's output, and the tracer's log. A
separate tracer process follows the target, so the agent keeps answering while it runs, and a target the session
started dies with the tracer if the tracer is ever killed (one that was already running is let go instead).

| Tool | What it does |
|---|---|
| `observe_start`, `observe_stop` | Begin and end a session; options choose event classes, guards, allowed folders, a baseline. Built: `pid` follows a program that is already running (it, what it has started and what it starts from then on), and stopping such a session leaves the program running; `classes` keeps only those classes of events, `include` keeps file and registry events only under the paths given and `exclude` drops those under them. The filters thin out what is stored, not what is checked: guards, allowed folders and crashes are judged on everything. Following a running program: on Linux every thread is taken over with ptrace, through sudo where the kernel lets a program be traced only by its parent (`kernel.yama.ptrace_scope`), the files still belonging to the user; on Windows its process ids are added to the trace session's set; on macOS it needs the system's events (admin rights) and records no network. A session in progress on a running program starts with `attach` events in place of `start` |
| `events` | Search a session's events by time, class, process, path, address, text; paged |
| `stream` (not built) | Follow events live (HTTP server-sent events; MCP notifications) |
| `summary` | Totals and highlights: files touched, keys written, hosts contacted, peak memory, errors logged, problems |
| `snapshot` (not built) | The target's state now: processes, threads, open files, sockets, loaded modules, memory map |
| `stack`, `dump` (not built) | A thread's call stack; a memory dump of the process or one region |
| `watch_memory` (not built) | Report every read or write of one address range (hardware watchpoints or in-process instrumentation) |
| `capture_content` (not built) | Keep the bytes of chosen reads and writes (files, pipes, sockets), by path or descriptor |
| `logs` | The target's own output and log files, and the system's log lines about it |

### 4.2 Events

Every source is turned into one event shape: time, session, machine, pid, tid, process name, class, operation,
subject (path, key, address or endpoint), arguments, result, duration, and a call stack where the source has one.
Events go into one SQLite database per session, next to the session's captured content, dumps, pictures and video.

| Class | What is recorded |
|---|---|
| **process** | Start, exit and exit code of the target and every child; command lines, environment, parent, user, privilege |
| **thread, module** | Threads created and ended; libraries and drivers loaded |
| **syscall** | Each system call with decoded arguments and result, filterable by call, group (file, network, process, memory, ipc), path or descriptor; off or full per session (a summary of counts, errors and time per call is not built) |
| **api** | Calls into the platform's libraries above the kernel (Windows API and COM, libc, Objective-C and Swift runtime) with decoded arguments, buffers, return values and error codes, for the functions the agent chooses; needs instrumentation inside the target (§4.3) |
| **file** | Open, create, read, write, rename, delete, attribute and permission changes; sizes and offsets; contents on request |
| **registry / settings** | Windows registry opens, reads, writes and deletes; on macOS preference domains; on Linux dconf/GSettings and config files |
| **memory** | Allocations, mappings, protection changes, growth over time, leaks suspected; reads and writes of watched ranges; dumps |
| **network** | DNS lookups; TCP and UDP connections in and out with byte counts; listening sockets; packets (pcap) and decrypted HTTP(S) on request |
| **ipc** | Pipes, local sockets, D-Bus, COM/RPC, XPC, binder, where the platform can show them |
| **ui** | Windows and dialogs opened and closed, with their text; the foreground app; notifications |
| **log** | stdout and stderr, the app's log files, and the system log (journald, Event Log and debug output, unified log, logcat) |
| **problem** | Crash with a symbolised backtrace; hang; error dialog; early exit; a broken guard (below) |

What "memory reads and writes" means: recording every memory access of a running program slows it far too much to
be a default on any platform. Master Control records memory *activity* (allocations, mappings, protections, growth)
all the time, and exact reads and writes for the ranges the agent asks to watch, plus dumps on demand. Whole-program
access tracing is offered only where instrumentation makes it workable (**to prove**).

### 4.3 Where the events come from

| | Main source | Also |
|---|---|---|
| **Linux** | eBPF programs loaded by the root helper (syscalls, files, processes, sockets, memory calls), with stacks, built to run across kernels (CO-RE). Not built yet: today's source is the one in the next column | ptrace-based tracing of the user's own processes, with no root: every system call of the target's tree is seen and decoded, at the cost of slowing the target; `/proc` for snapshots; systemd-coredump for crashes; journald |
| **Windows** | ETW. Built: one real-time session carrying the kernel's process, file, registry and network providers and, in system-logger mode, its older process and memory events (which have the command line and the allocations the newer ones lack), read in the tracer itself; a file event is held until the event that ends its operation arrives, and filed with the result and the bytes really moved; other programs' events are dropped by process id before they are decoded. Registry keys are named by following each key back through the parent it was opened under. Windows doesn't say whether a file was opened to read or to write, only whether it was made, replaced or opened; a started program has a command line, not a list of arguments. A tracer that starts clears trace sessions whose recorder is gone, and waits up to 30 s for a free place when every one is taken; `observe_start` waits for it that long and 15 s more, and stops a tracer that hasn't started the target by then. To come: threads, images, stack walks, DNS, audit-API; system calls by name are not available from these events | In-process API hooking for call arguments ETW doesn't give (**to prove** what the syscall flag alone gives); Windows Error Reporting dumps; Event Log; debug output |
| **macOS** | Built, and needing no administrator rights: the target runs under a sandbox profile that forbids nothing and asks the system to report what it allows: programs started, files opened to read, made, written and removed, network connections and listening ports, services looked up. It reports these for the target and everything it starts, system programs included. The reports come through the system log (`log stream`) with the pid that did each thing; exits and how each process ended come from the kernel's process events (kqueue), arguments from the process table. This source doesn't give byte counts, failed calls, the address behind a connection (only its port), a rename as one event (the old name goes, the new one comes) or system calls (`syscalls: full` is refused). A target that sets up a sandbox of its own (a browser, an App Sandbox app, `sandbox-exec`) is refused it by the system inside this one, so it can't be watched this way. Measured on macOS 27.2: 2,000 file creations in a row all arrived; with several programs writing thousands of files at once the live log lost between a tenth and a sixth of the reports, and says nothing when it does | Built, used when this user may become root unasked (sudo without a password): processes and files come from Endpoint Security events, read from `eslogger`: every start with its parent and arguments, every exit with how it ended, files read, made, written (told when a written file is closed), renamed (as one event), removed, truncated, linked and re-moded, Unix-socket connections. The events are numbered, so the session's state says how many were lost (`events_lost`) and which source it used (`source`); when this user may become root but the events couldn't be read, it says why (`source_error`), and so do the refusals that need them. One `eslogger` serves every session on the machine: the first session that needs the events starts a reader (`mc-agent observe-events`), which serves the sessions through a socket only this user can open and ends itself 30 s after its last session; its socket's name carries a fingerprint of the reading code, so a session is only served by a reader that reads as its own would. The reader parses in full only the lines that tell of a process starting or ending, and sends each session the lines that name its own processes and, now and then, the stream's place and time. A stop freezes the target and everything it started (finding by lookup what the events haven't told of yet), kills them, confirms each end itself and then waits once for the events to catch up, at most 10 s; a number that now belongs to another program is left alone. The sandbox's reports then only add network ports and services; with `self_sandboxed` the sandbox is left out, the target runs as it is, and no network is recorded. `eslogger`'s output is not a promised format and may change with macOS. To come: addresses and bytes of connections, `fs_usage`-class tracing, the unified log, `sample`/`vmmap`/`leaks`, crash reports |
| **VM, agentless** | whatever the hypervisor exposes; introspection where it exists | none promised |

Instrumentation inside the target, for the **api** class, watched memory and call arguments the kernel sources
don't give, gets in one of three ways: injected into the running process by the helper (needs the same rights a
debugger needs), or loaded by the app itself as a library in a test build. It is off unless a session asks for it, because it changes the process it watches.

Network, on every platform: connections and DNS come from the tracing source above; packets from a capture limited
to the target's processes; decrypted HTTPS from a local intercepting proxy scoped to the target (per-process capture),
with the test certificate installed only for the test.

### 4.4 Guards, baselines and the verdict

A session can carry rules, so a test fails by itself when the app misbehaves:

- **Allowed folders**: a write anywhere else is a problem.
- **Guards**: files, folders, registry keys or settings that must not change (the real app's data and settings).
- **Baseline**: learned from good runs; a new host contacted, program started or file touched outside it is a problem.
- **Limits**: memory growth, handle or descriptor count, CPU, run time.

`observe_stop` returns `ok` or `problem` with the list of problems, each pointing at its events. Paths and keys
match by whole components. A problem is reported once per kind and path, however often it happened. Opening a
file for writing counts as a change to it; reading a guarded file doesn't. A crash names the signal and where the
program was (`program+0x1a2b`) on Linux, and the exit code and what it means (`0xC0000005`, access violation) on
Windows; ending with an error code of the program's own, or being stopped by `observe_stop`, is not a crash. On
Windows a guard can be a registry key (`HKCU\Software\App`); names there match whatever the capitals.

### 4.5 Cost and safety of tracing

- Each event class can be switched on or off per session; full syscall tracing is opt-in. A macOS
  session's state counts the events it lost (`events_lost`); the other systems' sessions don't count theirs.
- Only the target's process tree is recorded, filtered where the events are collected, not afterwards: a whole
  Windows desktop produces tens of thousands of events a second, nearly all from other programs.
- Another program touching the target's files or keys (an antivirus scan, an indexer) is recorded as an event on
  that file or key, marked as coming from outside the target.
- Only the target's process tree is traced in full. Captured content, packets and decrypted traffic stay on the machine
  under test until the agent pulls them, and are deleted with the session.

## 5. Interfaces and security

- **MCP**: stdio from the controller; from the agent over HTTP, POST only, answers as JSON. Pictures come back as images; long results
  are paged.
- **HTTP API**: JSON under `/v1/`: `POST /v1/<tool>` with the arguments as a JSON object. Server-sent
  events are not built. Whole files go as raw bytes: `PUT` and `GET /v1/files?path=…`. Errors come back as
  `{"error": {"code", "message"}}` with a matching HTTP status.
- **CLI**: `mctl start`, `agents`, `guide`, `cleanup`, `scan`, `pair`, `machines`, `call MACHINE TOOL [JSON]`, `unpair`
  and `mcp`. `mctl test` is not built.
- **Master and worker.** The master shows an eight-digit pairing code while its Pair screen is open (`mctl pair`,
  ten minutes unless told otherwise), listens for workers, and announces where it is. A worker that is given the
  code (`mc-agent pair CODE`, with the master's address if it isn't found on the network) runs a
  password-authenticated key exchange with the master on the code, so a listener learns nothing and a wrong code
  gets nowhere; each side then proves to the other that it had the code before either keeps the key. One code
  admits any number of workers while the window is open; five wrong tries and the master shows a new one. From then
  on every message between them is sealed with their shared key, numbered within a conversation so a recorded
  message can't be sent again, and each answer is tied to its request. Every call has a conversation of its own,
  and a new one leaves the others going (the worker keeps the 4,096 most recently used). A call still
  waiting for its answer checks every 20 s, in its own conversation, that the worker still knows it: one that
  restarted under it (an update replaced it) never answers, so the call ends at once with `worker_restarted`; one
  whose worker was unpaired from this master (or paired with another) ends it with `not_paired`. Either way, what it
  started there may still be running. A busy worker is waited for; a check it hasn't answered by the next one is let go. Only a worker whose hello says it keeps conversations apart is checked on: an older one ended every conversation at each hello, so its calls are simply waited for. The worker answers no other master until
  it is told to forget this one, by `mc-agent unpair` or by its master cleaning up. The worker's network port
  (47901) takes only sealed messages: the plain API and the token are not served there. `mctl scan` lists the
  workers heard on the network (announcements go to port 47902) and updates the address of a paired worker that
  moved. What the master asks is in the worker's audit log, marked as coming from the master.
- **The app.** `master-control` is one program per platform: started plainly it opens a window that asks whether the
  machine is a Master or a Worker and then offers that role's Start, Pair and Cleanup, with a line saying what is
  installed and paired, and the lines of whatever is running. The master's Pair shows the code and the workers as
  they pair; the worker's asks for the eight digits. Cleanup asks first, with Cancel as the safe choice. The
  window is drawn by the program itself (its own shapes, the app's icon, and a built-in font, Noto Sans), so it
  is the same on every system and needs no toolkit. It is drawn at the display's own zoom, so it is sharp on
  dense screens, and carries the icon in the title bar and the task switcher. The Windows program's file details give its name, maker and version. On macOS it is one AppKit window in
  `Master Control.app` (`macos/scripts/build.sh` builds and signs it), with only the app's own menu in the menu bar: plain X11 on Linux, one Win32 window on Windows. The same program is the
  worker and the master's command line when it is installed under those names (`mc-agent`, `mctl`), or started
  with `agent` or `master` as its first word. On Windows it asks for admin rights when it opens.
- **Who a machine is.** Every machine running Master Control, master or worker, is identified by three things
  together: its host name, its operating system's release, and the hardware (MAC) address of its main network
  interface, written as one id (`example-host|Ubuntu 24.04.3 LTS|aa:bb:…`). `status` gives it, workers announce
  it, the master records it for each worker, and the app shows it at the top of its window. The id changes when a
  machine is renamed or its system updated; the master then follows the worker by its hardware address and takes
  the new id the next time they talk. On macOS the address is the interface's real one, not the private address
  it may show a network.
- **Status, live.** The first screen has a Status section under the two roles, looked at again every second:
  what this machine is the master and the agents it is set up for, or a worker and whose (a master is never
  described as "not a worker": it gives the agents on it everything a worker would); each worker and whether
  it answers (a quick connection to its port); and the master's latest calls. A line's light flickers, unevenly like a disk's, while there is traffic for
  it: a call to that worker under way or just ended, any call for the master's own machine, and on a worker
  the requests coming in from its master. The calls shown are which machine, which tool, how it ended and
  how long it took, never what was sent, read from the activity file the master keeps (`activity.log` in its
  folder, cut to its newer half when it passes half a megabyte).
- **The AI agents.** The master's Start gives every agent found on the machine its access: Claude Code, the
  Claude app, Codex, Antigravity, Gemini CLI, Cursor, Windsurf and VS Code, each found by its settings folder,
  its app or its command (looked for in the folders installers use as well as on the search path, since an app
  opened from the desktop has a short one), and each given Master Control in its own list of MCP servers, in
  that list's own shape. Nothing else in those files is changed, and each is kept as it was beside it the
  first time. `mctl agents` lists what is found and whether it is set up; for any other agent it prints the
  command to add by hand. Cleanup takes every entry out again. A guide written for the agents themselves
  (`AGENT-GUIDE.md`: how to connect, the rules that matter, what each refusal means, recipes) travels inside
  the program: `mctl guide` prints it, the MCP tool `guide` returns it, and Start leaves a copy beside the
  installed program. A test keeps it naming every tool the server offers.
- **Start, Pair, Cleanup.** Each role has the same three actions. Start installs what is missing and is safe to
  repeat: on a worker (`mc-agent start`) the program, its start with the desktop session and its admin rights; on
  the master (`mctl start`) the program and the AI agents' access to it.
  Cleanup removes all of it, pairings and recorded data included: a worker's (`mc-agent cleanup`) removes its
  start-up entry, firewall rule and folder; the master's (`mctl cleanup`) first tells every worker to forget it,
  then removes the agents' access, its folder and its program. With `MC_NO_SYSTEM_SETUP` set, for tests and for trying
  a build by hand, Start and the master's Cleanup leave the machine's own rules alone (sudo, polkit, the pairing firewall
  rule, packages).
- The agent's own API listens only on loopback (port 47900 unless told otherwise). Every request carries a token
  (`Authorization: Bearer …`) kept in a file only that user can read; `mc-agent token` prints it. Requests that
  come from a web page, or name any host but this machine, are refused.
- The agent's folder holds the token, the audit log, jobs' output and `agent.json` (the port in use):
  `~/Library/Application Support/Master Control` on macOS, `~/.local/share/master-control` on Linux,
  `%LOCALAPPDATA%\Master Control` on Windows, or wherever `MC_HOME` or `--home` says.
- Each conversation gets a working folder in the agent's folder (`work/NAME`; the master names its MCP conversation
  to every machine it calls, `mc-agent mcp` names its own, and direct HTTP calls share `work/shared`). Commands run
  there and relative paths start there; `~` is the user's home. The folder is removed when the conversation ends,
  once no job runs in it, or a day after its last use; jobs' output is removed a week after the job ended. The
  agent sweeps when it starts and every hour, so agents leave nothing in the user's home or on the desktop.
- Everything the agent does is written to its own audit log: how the request came, the tool, its arguments, when,
  the result. File contents, a command's input and environment values are left out of it.
- `exec` answers with the end of a command's output (256 KB of each stream); `job` reads all of it in pieces. A
  command that runs past its time limit is stopped together with everything it started.
- The elevated helper accepts requests only from the agent, and only the fixed set of tracing and capture jobs.

## 6. Install and platforms

Each release includes install-windows.ps1, install-macos.sh and install-linux.sh alongside the packages.
The commands in the README install the latest release. A saved script also accepts a version. The script
checks the package against that release's SHA256SUMS.txt before closing and replacing the installed app,
then reopens it if it was running. Pairings, settings and running services stay in place. Start handles
the separate master and worker copies as before.


The agent, helper and controller are written in Rust. Installing gives Master Control admin rights once, so nothing it does later needs a password or an elevation
prompt. `mc-agent start` copies the program into place and starts it as a worker with the desktop session:
on Linux a systemd user service, with admin rights through sudo: the install first puts on the system what the
program can't carry (the accessibility bus, sudo, gsettings, through apt, dnf, pacman or zypper), the sudo rule and
a polkit rule (`/etc/polkit-1/rules.d/49-master-control.rules`) so the system's own password dialogs (pkexec, the
desktop's settings) let the user through. It does that as root, through sudo, the desktop's password prompt (pkexec)
or sudo in the terminal; on macOS a launch agent in the desktop session that launchd keeps running, with admin rights
through a sudo rule the person adds (Start, master or worker, checks for it and gives the line to add when it's missing; the
system's authorization dialogs stay the person's) (a Mac worker does commands, files, screen, input, the accessibility tree and observation); on Windows a scheduled task at sign-in with highest privileges and no window, plus a
firewall rule that lets the master reach the worker's port on private networks only, or with `--any-network` on
public ones too (for a machine whose network Windows has marked Public). `mc-agent cleanup` undoes
it and removes the worker's folder, and on Linux the sudo and polkit rules Start wrote (a rule written by hand stays).
`status` says under `capabilities` whether elevated commands need no password (`admin_without_password`) and, on
Linux, whether the password dialogs let the user through (`dialogs_without_password`). `exec` takes `elevated` to run a command with admin rights. On macOS a worker that listens on the network makes the system's own firewall ask once whether to let it; that
answer is the user's. One self-contained program per platform, nothing else to install: a portable `.exe` on Windows, a signed app bundle
on macOS, on Linux one static binary (musl) that needs no installing and is the window, the master and the worker at once; it
tells an X11 session from GNOME on Wayland on its own (the agent needs the real session and the kernel, so it is not
a Flatpak).

| Platform | Minimum, to be confirmed while building |
|---|---|
| Linux | A kernel with BTF and eBPF CO-RE; X11 and Wayland sessions |
| Windows | Windows 10 and 11, x64 and ARM64 |
| macOS | macOS 15 and later, Apple silicon |

### Versions and updating a worker

The version is `VERSION` (major.minor) plus the commits since that file last changed; `scripts/version.sh` prints it and
`core/build.rs` builds it in. A build from a copy without git history gets patch 0 unless `MC_VERSION` is set;
`scripts/place.sh` passes it. The About link points to github.com/dunkelherzmann/master-control.

The installed master and workers are copies; rebuilding the project doesn't replace them. `scripts/place.sh` builds a
commit and places it on all three machines. By hand: send the commit's files, build with `MC_VERSION=$(scripts/version.sh)`,
then run the new `mc-agent start --name NAME` there (on Windows from the desktop session, with `--any-network`); it
replaces the program and restarts the worker, and the pairing stays. Run `start` outside the worker it replaces (a systemd
unit of its own on Linux, a scheduled task of its own on Windows), or the restart cuts it off halfway. Calls running
on that worker meanwhile end with `worker_restarted` (their commands may run on). Check the built
file's time or contents before installing; the version number alone doesn't tell two builds of one commit apart.

## Build order

What is built, and what comes next. Each open step is an entry in [enhancements.md](enhancements.md) (or
[bugs.md](bugs.md)) with a box per platform; the entry carries the detail.

1. Built: project skeleton, agent core (HTTP, MCP, token, audit log, `status`, `exec`, jobs, `push`/`pull`).
2. Built: control on Linux (X11, GNOME Wayland), Windows and macOS: screen, windows, pointer, keyboard, clipboard,
   window management, app launch and virtual desktops. Open: closing windows, installing and stopping apps,
   recording, several monitors and HiDPI, focus refusal tests.
3. Built: the accessibility tree, `find`, `wait_for` and element actions on all three systems. Open: more toolkits
   tried, large trees on Linux and macOS.
4. Built: observation on Linux (ptrace), Windows (ETW) and macOS (sandbox reports, `eslogger` with admin rights),
   with call stacks. Open: the eBPF source, attach by app name, `stream`, `snapshot`, `stack`, `dump`,
   `watch_memory`, `capture_content`, baselines, DNS names, settings and log events, deleting sessions; Windows
   parity with Linux.
5. Built: the app (Start, Pair and Cleanup for both roles, one program per platform, master and worker install,
   admin rights). Open: the typed-address Pair screen, the Windows console flash, a window-clicking test, the update
   step, `mctl test`.
6. Next: network depth (packets, decrypted HTTPS scoped to the target), then memory depth (snapshots, dumps, watched
   ranges), then the other Wayland desktops, then agentless back ends (VMs, KVM-over-IP).

The open decisions (the name, the agentless back ends), the probes and the study suggestions are entries in
[enhancements.md](enhancements.md) too.

## 7. Reference apps

Studied on 2026-11-11, open-source apps from their source and closed-source ones from their vendors' documentation;
nothing of theirs is copied. Master Control follows the behaviour noted here
with its own code.

| App | What it shows us |
|---|---|
| Cua Driver (trycua/cua, MIT) | One program serving MCP and a CLI; each platform's own capture, input and accessibility stack; every action answered as delivered, refused with a reason, or unsupported |
| Windows-MCP (MIT) | A Windows tool set over stdio and HTTP: UI Automation tree, input, shell, registry, processes |
| PiKVM (GPL-3.0) | A physical machine with no software on it: HDMI capture, USB HID gadget, virtual media, power control |
| Anthropic computer-use demo (MIT) | The action set models are trained to use for screens |
| Fibratus (Windows) | What ETW gives: process, thread, image, file, registry, network, memory, DNS and API events with call stacks; filters and rules over them |
| Process Monitor for Linux (MIT) | eBPF syscall tracing filtered by process and call, stored in SQLite and reopened later |
| Tracee (Apache-2.0) | eBPF event families (syscall, network, security) and capture of file contents and packets |
| CAPE Sandbox | An agent inside the guest plus API hooking, ETW, TLS keys, screenshots; one behaviour report per run |
| DRAKVUF | The same kinds of events from the hypervisor, with no agent in the guest |
| mitmproxy (MIT) | Capturing one process's traffic on the same machine, decrypted |
| Objective-See ProcessMonitor (GPL-3.0) | macOS Endpoint Security as the event source |
| Frida | The three ways into a process (injection, a library the app loads, a debugger's attach) and what is possible inside: function hooks, following a thread instruction by instruction, a per-page memory access monitor |
| strace (LGPL) | Tracing without root; filters by call group, path and descriptor; dumping the data read and written; a summary of counts, errors and time; making chosen calls fail |
| Perfetto (Apache-2.0) | Linux tracing started from a config, with named data sources and SQL over the result; what a release build allows |
| Sysmon for Linux (MIT) and Sysmon | A fixed, documented list of event types with include and exclude rules per type; eBPF that adapts to the kernel it finds |
| Process Monitor (documentation, and run on Windows 11) | The everyday view to match: file, registry and process activity live, a stack per operation, filters that hide without discarding, a log that can be reopened, logging from boot. Each event as time, process, operation, path, result and a readable detail line; run and exported from the command line |
| API Monitor (documentation and its definition files; not run) | API and COM calls decoded from definition files: parameters, structures, buffers sized from other arguments, error codes, call tree. A definition per library that names each call's parameters, types, flags, success value and error decoding |
| Instruments (documentation only) | Recording by template from the command line, attached to one process or all, exported for other tools |

The prototype was a set of scripts: a token-protected agent on Linux and
Windows, SSH-tunnelled CLI and MCP tools, X11 and Win32 input and pictures, and an observer built on bpftrace, ETW,
core dumps and Windows Error Reporting. Master Control replaces them and keeps their tool names working.
