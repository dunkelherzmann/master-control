# Bugs

Every bug, in the order found. `- [ ]` open, `- [x]` fixed (with version and PR). Bugs found while testing are
marked *found in testing*.

- [x] 2026-11-11: Windows, *found in testing*: `pull` on a folder answered "failed" with an access-denied message
  instead of saying the path is a folder. Fixed before the first build left the branch.
- [x] 2026-11-11: all platforms, *found in testing*: the audit log kept the `text` of a `push`. Fixed before the
  first build left the branch.
- [x] 2026-11-11: Linux, *found in testing*: `type_text` lost characters the keyboard layout has no key for (é) in
  GTK 4 apps, because the borrowed keycode was taken back before the app had read the key. Fixed before the build
  left the branch.
- [x] 2026-11-11: Windows, *found in testing*: the observation test program split `PATH:TEXT` at the colon of `C:\`
  and wrote a file named `C` in the user's folder on the Windows machine. The file was removed and the separator
  changed before the build left the branch.
- [x] 2026-11-11: Windows, *found in testing*: stopping an agent whose worker listens on every address (0.0.0.0) never
  returns on Windows; the test run hung for 14 minutes until stopped by hand. Tests now listen on the loopback
  address, which avoids it; a real worker still has it when stopped from inside (ending the process is unaffected).
  **Fixed 2026-11-11:** the listener now wakes its own waiting thread through the loopback address before it ends. Not run on
  Windows with an all-address listener: a test program doing that raises the firewall prompt.
- [x] 2026-11-11: Windows, *found in testing*: the worker tests made Windows Firewall ask about each test program.
  Tests listen on the loopback address only now, so it no longer asks.
- [x] 2026-11-11: Windows, *found in testing*: with a Windows Firewall prompt open, the worker can't bring any window
  forward (`focus_refused`) and clicks reach nothing; the prompt came from the app's own master Pair screen, which
  listens on the network. Seen while trying the app's window.
  **Fixed 2026-11-11:** the master's Start on Windows adds a firewall rule for the pairing port, so opening Pair raises
  no prompt, and Cleanup removes it; a refused focus now names the window that is in front instead. The rule's
  command lines are tested; it was not applied on the Windows machine, which is a worker.
- [x] 2026-11-11: **`status` said the accessibility tree was missing everywhere** (all platforms): the
  `accessibility` capability was fixed at `false` although `tree`, `find` and `wait_for` work on Linux, Windows
  and macOS. It now says `true` where the tree can be read. Found while placing the Mac build.
- [x] 2026-11-11: **Copying a new master program over the old one on the Mac got it killed** (macOS): `cp` onto
  the existing file keeps the old signature record and macOS kills the program at start (exit 137). The new
  file is now moved into place instead. Found while placing the Mac build.
- [x] 2026-11-11: **The master couldn't observe a command on its own machine** (all platforms): the session's
  recorder is started by running the program again, and the master's program didn't know that command, so
  every `observe_start` with `machine: "master"` ended in "the tracer ended without finishing the session".
  The master's program and the app now run the recorder. Found when trying Mac observation through the
  installed master. From the command line (`mctl call`) each call is a new process, so a session there doesn't
  outlive its start; through the MCP server it does.
- [x] 2026-11-11: **`toggle` on Windows sometimes answered with the old state** (Windows; found in testing, one
  run in four): the box was ticked, but its state was read back before the control had changed. The answer now
  waits for the change, up to a second; `expand` does the same.
- [x] 2026-11-11: **A session on Windows failed at once when several were already running** (Windows; found in
  testing): Windows allows only a few trace sessions carrying kernel events at a time and answered "insufficient
  system resources". The recorder now waits up to 8 seconds for a place and then says what the limit is.
- [x] 2026-11-11: **Edge accessibility lookup rejects an existing browser window** (macOS, installed
  `mctl` 0.1.12; *found in testing*): on this Mac, `windows` and `screenshot` found Edge window 1011,
  showing a YouTube video, but `find` with `name: "Pause"` or
  `name: "Play"` returned `not_supported: the app behind ... doesn't describe that window to assistive
  technology`. `status` reported `accessibility: true`. Through `exec`, System Events could read window 1's
  immediate UI elements (AXGroup and three AXButtons); this does not establish that the web player itself
  exposes an accessibility tree. Investigate window matching and distinguish an unavailable browser tree
  from a failure to locate the corresponding AX window. Enumerating the entire AX tree through an AppleScript
  fallback exceeded a 20-second command timeout.
  **Fixed 2026-11-11:** the cause was window matching by title: the window list calls the window "… - YouTube 🔊" while
  the accessibility layer words it differently, so no window matched. Windows are now matched by the window
  server's own number, then by title, then by place; and Chromium-based apps are told something is listening
  (`AXManualAccessibility`). Checked on the Claude and ChatGPT windows; Edge itself was on another desktop and
  could not be tried.
- [x] 2026-11-11: **Window lookup and focus are unreliable around Edge popups and desktop transitions**
  (macOS, installed `mctl` 0.1.12; *found in testing*): after activating Edge and selecting its YouTube tab,
  `focus` reported window 1011 focused, but later `key` and `screenshot` returned `window_not_found` for
  that id; a subsequent `windows` listed the same id again. Other `key` and `click` calls returned
  `focus_refused` while the Edge window remained available to screenshots. `windows` sometimes marked
  an untitled 8×8 window or a 1335×199 address-bar popup focused instead of the browser window. Window
  coordinates also changed during desktop transitions. Possible popup/transition race; the cause and
  whether the focus refusals were appropriate still need reproduction under stable focus.
  **Fixed 2026-11-11:** the focused window is now the one the app itself names as having the keyboard, not simply its
  frontmost one, so a suggestions list or an 8×8 helper window no longer takes that place; a window missing
  from the list for a moment is looked for again (up to 0.6 s) before `window_not_found`. Not reproduced
  against Edge.
- [x] 2026-11-11: **A successful key delivery can target Edge's address bar instead of the intended page**
  (macOS, installed `mctl` 0.1.12; *found in testing*): `key` with `window: 1011, keys: "k"` returned
  `delivered: true` while testing YouTube pause. The following screenshot showed `khttps://...` in the
  address field and its suggestions popup, rather than verified player control. No navigation was submitted;
  subsequent Escape events restored the displayed URL. Window focus alone does not establish content or
  player focus. Treat this as an element-focus/verification limitation: `delivered` is not proof that the
  intended page action happened. A reliable content-focus step and playback-state verification are needed.
  **Fixed 2026-11-11:** `type_text` and `key` take `element`: that element is given the keyboard first; and their answer
  carries `into`, the role and name of what had the keyboard (macOS, Windows), so "sent" can be told from
  "landed where meant". Verified on a real AppKit window and on Win32 controls, not on Edge.
- [x] 2026-11-11: **Pointer movement failed while clicking the YouTube window** (macOS, installed
  `mctl` 0.1.12; *found in testing*): `click` with `window: 1011, x: 2500, y: 550` returned
  `failed: the pointer was sent to 2500,550 but is at 1585,814`. The preceding screenshot placed the
  window at x=1720, y=30, width=1720, height=1410, so the requested desktop point was inside it.
  `status` reported `input: true`. No successful click or pause was established. Investigate coordinate
  handling, desktop transitions and possible external pointer interference; the cause is unconfirmed.
  **Fixed 2026-11-11:** the pointer was read back the instant after it was sent, before the system had moved it; it is
  now given up to 150 ms to arrive and sent once more before a failure is called, and the failure says that
  something else is moving it. Whether that was the cause here isn't confirmed (a person was using the mouse).
- [x] 2026-11-11: **The app said Claude Code wasn't installed, and never looked for Codex** (all platforms;
  reported by me): Start looked for the `claude` command only on the search path, and an app opened from
  the desktop has a short one without `~/.local/bin`; Codex and the Claude app weren't looked for at all. Agents
  are now found by their settings folder, their app, or their command in the folders installers use.
- [x] 2026-11-11: **A program installed from the app could be left unusable on a Mac** (macOS; found while
  looking into the above): Start copied the program over the old file, which on a Mac can get it killed as it
  starts, and the copy cut out of the app carried the app's signature, which doesn't fit a file on its own.
  The master and the worker are now written as a new file, signed on their own, and moved into place.
- [x] 2026-11-11: **Installing the Mac worker again could fail with "Input/output error"** (macOS; found
  reading the code, not reproduced): the old launch agent was removed and the new one loaded at once, before
  launchd had let go of the old. The install now waits for that, and tries more than once. Its closing
  message also still said screen, input and observation weren't built for macOS.
- [ ] 2026-11-11: **Once, a stopped Mac session didn't say how its target ended** (macOS; found in testing, one
  run in many): the verdict of a session stopped on request lacked `signal: SIGKILL`. The cause isn't known;
  most likely the event telling of the target's end didn't arrive. The session now also takes the answer from
  the system when it collects its own child, which covers that case; open until the cause is seen.
  2026-11-28: not seen again in three whole `cargo test -p mc-agent` runs under CPU load, nor in a new test
  that stops twelve sessions right after they start (`a_session_stopped_at_once_says_its_target_was_killed`).
  Two more guards: the end waits up to 2 s for the child's status (the system can tell of an exit a moment
  before the status can be taken), and a stopped session whose target's end nothing told kills it and reads
  its status itself. Still open until the cause is seen.
- [x] 2026-11-11: **The Claude app lost its Master Control entry half an hour after Start** (macOS; found while
  drawing the status section): the app was open when Start wrote to its settings file; it keeps its settings in
  memory and wrote them back without the entry. Start now says so when the app is open (quit it, press Start
  again, then open it) instead of reporting it registered. Claude Code and Codex were not affected.
- [x] 2026-11-11: **On macOS only a program's first crash has its backtrace** (macOS; found in testing): the
  stack comes from the system's crash report, and macOS writes none for a program that has crashed repeatedly.
  The crash problem says so (`no_stack_because`). Open: catch the crash ourselves instead of relying on the
  report.
  **Fixed 2026-11-11:** the session catches the crash itself as it happens and reads the stack then, so every
  crash of a program the session started has it, report or no report. A program followed by `pid` still relies
  on the report.
- [x] 2026-11-12: **A Windows observation test fails now and then** (Windows; *found in testing*):
  `a_running_program_is_followed_and_left_running` answered "there is no running program with the process id …"
  once in three runs of the full check. The test's program idles four seconds before it acts, and when Windows has
  no trace session free the recorder waits up to eight for one, so the program can be gone before it is followed.
  The test should let its program idle longer than the recorder may wait. Seen again the same day: once in two
  runs of the check for #2.
  **Fixed 2026-11-12 (#5):** the program now waits for a file the test writes once the session has started,
  instead of idling a fixed time; the full check then passed three times in a row on Windows.
- [x] 2026-11-16: **No screen or input on Linux after the move to Ubuntu 26.04** (Linux; *found in testing*): the
  machine now runs GNOME on Wayland only, and `status` reported `screen`, `input` and `accessibility` false;
  `windows` failed with "X11 setup failed: Authorization required" (the service pointed at GDM's X11 auth file,
  and Xwayland would show only X11 apps' windows anyway).
  **Fixed 2026-11-16:** a GNOME Shell extension serves the window list, pictures, input and the clipboard on the
  session bus, and the agent uses it on Wayland; element positions count from the app's own part of the window,
  and Chromium windows are matched by how their title begins.
- [x] 2026-11-16: **Clicks by element id miss in libadwaita dialogs** (Linux; *found in testing*): zenity 4's entry
  dialog (libadwaita) reports AT-SPI positions that leave out the dialog's own padding, about 30 pixels on each axis,
  on Wayland and X11 alike, so a pointer click by an element's id lands beside the button. Element actions (`press`,
  `set_value`) don't use positions and work. Open: whether it is GTK's or libadwaita's, and a report upstream.
  **Fixed 2026-11-28 (#50):** it is GTK 4's (4.24.1, and its main branch): each element's place is its bounds inside its
  parent widget, counted from that parent's content box, added up over the parents that have elements, so every
  container's border and padding is lost; the dialog's field was 33 pixels higher than drawn and its centre fell on
  the label. No AT-SPI call gives the true place, and GTK 4 refuses `GrabFocus`. So a plain click by id on a GTK 4
  element now presses it through its `click` action, or brings the keyboard to a field with Tab and puts the caret
  at the end (not while a text view has the keyboard: Tab is typed there, and the pointer is used instead);
  `type_text` and `key` with an element do the same. Double and right clicks by id still use the
  reported place. A gated GNOME test on zenity 4 failed before the fix and passes after. Installed as 0.2.124 on
  all three; on the Linux machine a click by id on zenity's field and then on OK returned the typed text.

- [x] 2026-11-16: **No screen or input on Linux after the upgrade to Ubuntu 26.10 (GNOME 51)** (Linux; *found in
  testing*): the extension's metadata didn't list GNOME 51, and GNOME 51 removed `Clutter.get_default_backend()`,
  so the extension stopped with a TypeError at sign-in and `status` reported `screen` and `input` false.
  **Fixed 2026-11-16:** `shell-version` includes 51, and the virtual input devices come from the backend of
  `global.stage.context`, with the old call kept for older shells.

- [x] 2026-11-16: **The X11 suite's two AT-SPI tests fail on Ubuntu 26.10** (Linux; *found in testing*):
  `the_tree_names_what_is_in_a_window_and_elements_can_be_clicked` and
  `elements_are_pressed_set_ticked_opened_and_selected_without_the_pointer` time out: the GTK 4 fixture under Xvfb
  never describes itself to AT-SPI ("doesn't describe its windows to assistive technology"). The same tests passed
  on 26.04; the GNOME (Wayland) test passes.
  **Fixed 2026-11-16:** at-spi's bus launcher now runs dbus-broker, which starts the registry only through systemd,
  so on the tests' private session bus the registry never started; the launcher also put its socket in the user's
  runtime folder, replacing the desktop's own. The tests now run their own accessibility bus with dbus-daemon in a
  private runtime folder and name it in `AT_SPI_BUS_ADDRESS`, which the agent reads first, as toolkits do.


- [x] 2026-11-19: **Agents leave helper files behind on the workers** (all; *reported by me*): `exec` ran in
  the user's home and relative `push`/`pull` paths started there, so every helper script, log, brief and stray
  redirect (`$null`, `C`, `nul`) a session wrote stayed in the home folder (about 45 on Windows, a dozen on Linux),
  and jobs' output was never removed (620 job folders on Linux).
  **Fix:** each conversation gets its own working folder on every machine it uses (`working_folder` in `status`);
  commands run there and relative paths start there; it is removed when the conversation ends, or a day after its
  last use, and job output after a week. The agent sweeps at start and hourly; the guide tells agents to keep
  scratch files there.
  **Fixed 2026-11-19 (#14, 0.2.14):** placed on all three machines; a conversation's folder on Linux and Windows
  was gone once it closed, and the first sweep cut Linux's job folders from 620 to 182. The leftovers already in
  the homes went to each machine's Trash.

- [x] 2026-11-26: **Windows trace sessions outlive a killed recorder** (Windows; *found in testing*). Three
  `master-control-*` kernel trace sessions were still running with nothing observing, after test runs whose
  processes were ended from outside; they took Windows' few places, so later observations failed with "all are
  taken" until they were stopped by hand (`logman stop NAME -ets`). The recorder should stop stale sessions of
  its own name on start, or name them so a new recorder can tell they are orphaned. **Fixed:** each recorder,
  before it starts its own session, lists the machine's trace sessions and stops every `MasterControl-…` one whose
  recorder (the process id at the end of its name) is no longer one of our programs
  (`a_killed_recorders_trace_session_is_stopped_by_the_next_one`), and waits up to 30 s for a free place (#47; installed as 0.2.116 on all three, 2026-11-28).
  Sessions in the old lowercase spelling (`master-control-*`) aren't ours to stop: no code here makes that name.

- [x] 2026-11-26: **Two Mac observation tests fail under a full parallel run** (macOS; *found in testing*).
  `a_running_program_is_followed_and_left_running` and `file_activity_is_recorded_in_order` failed twice in a
  whole `cargo test -p mc-agent` run and passed every time `--test observe_macos` ran alone (four runs, on
  `main` and on this branch): timing under load, not a change in what is recorded. 2026-11-28: the attach test
  now releases its target through a go-file once the session is in place, as the Windows one does, instead of a
  2.5 s idle. Neither test failed in three whole runs under CPU load (before that change or after), so this stays
  open until a failure is seen with its message.
  2026-12-01: seen twice, with a third test (`a_program_with_a_sandbox_of_its_own_…`): "needs admin rights (sudo without
  a password)", and the fallback to sandbox reports. The message doesn't prove that: `observe/mac.rs` says it whenever
  `eslogger` gives no events, and the real error goes only to the session's `observe-run` log, which the test deletes.
  Next: put that error in the answer, so the next failure names its cause.
  2026-12-05: with the error in the answer (`source_error` in the state; the refusals of `attach` and `self_sandboxed`
  now name it too), it was "none of the system's events arrived in time". **Cause (the app):** a session knows
  `eslogger` is delivering when the start of a marker program (`/usr/bin/true`) comes through; it started a new
  marker every 300 ms and waited only for the newest. On a busy machine the events come more than 300 ms late, so
  each marker's start arrived after a newer one had replaced it and none ever counted; after 8 s the session fell back
  to the sandbox's reports (or refused). The sandbox log's start had the same wait. Also, each session's reader parsed
  every process's events on the machine, which a test build can't keep up with while many sessions run (32 MB/s of
  JSON a core in a debug build, against about 13 MB/s per session from a quiet Mac). **Fixed** (#69): any marker started so
  far counts (`await_marker`, for both sources: `a_marker_that_arrives_after_newer_ones_were_started_still_counts`), and
  a line is parsed only when it names the session's processes or a process starting or ending; other lines give only
  their number and time (`read_line`). Proof: with two to four programs opening files in a loop beside the twelve Mac
  observation tests, the three that start a session failed at their start in every run before (3 of 3) and in none
  of 10 after; the attach test then still failed later, waiting for its target's end (the next entry).

- [x] 2026-11-27: **`click` and `key` with a window answer `focus_refused` for an app that is in front** (macOS;
  *found in testing*). Testing Herb's DM, `click` with `element`/`window` and `key` with `window` were refused for
  a test copy that `lsappinfo front` showed frontmost, while a second copy with the same bundle id ran in the
  background; `windows` listed the test copy's window first but with `focused: false`.
  **Fixed in #28:** macOS's NSWorkspace kept naming the other copy as the front app; the front app is now read
  from the Process Manager (`GetFrontProcess`). Checked with two copies of a test app with one bundle id: `focus`,
  `key` and `click` reached each copy, and the key landed in its field.

- [x] 2026-11-27: **Windows started through `exec` close when the Linux worker restarts after sign-in** (Linux;
  *found in testing*). After a GNOME log-out and automatic log-in, Master Control answered again after about 45 s,
  but windows started through `exec` right after: Files (nautilus, started with `setsid`) quit, and a GTK app's
  window closed while its process kept running. Likely the worker restarting once more after sign-in and taking its
  children with it (they share the service's cgroup). Programs started through `exec` should outlive a restart of
  the worker.
  **Fixed in #30:** confirmed on the Linux machine: everything `exec` started, `setsid` or not, was in the worker
  service's cgroup, which systemd stops whenever the service stops or restarts (each log-out, each install). Each
  command now runs in a scope of its own (`systemd-run --user --scope`). Checked live: a text editor started through
  `exec` kept running, with its window, across a restart of the worker; a missing program is still refused at once.

- [x] 2026-11-27: **Switching Spaces on the Mac did nothing** (macOS; *found in testing*). `desktops` with `switch`
  answered `failed` (the Space shown didn't change within 4 s) although the Control-arrow shortcuts were on: the
  arrow key events carried Control only, and macOS stores those shortcuts as Control and Fn, the flag a real arrow
  key carries. **Fixed in #33:** keys get the flags a real Mac keyboard gives them (Fn on the arrows, Home, End,
  Page Up and Down, Forward Delete and the F keys; keypad on the arrows). Checked: Space 1 to 2 and back, 1 to 3 and
  back.

- [x] 2026-11-27: **`url` 2.5.8 has a known vulnerability, RUSTSEC-2026-0592** (macOS; *found in testing*, by the
  new `cargo audit` step of `scripts/check.sh`). A stack overflow in `Url::origin()` on nested `blob:` URLs; `url`
  comes in through `ureq` (mc-agent, mctl). Fixed in `url` 2.5.9: a dependency upgrade (`cargo update -p url`) left
  to its own PR. Until then `scripts/check.sh` ignores that one advisory, with a comment; drop the ignore with the
  upgrade. Fixed 2026-11-28 (#38): `url` 2.5.9, and `check.sh` no longer ignores it.

- [x] 2026-11-28: **`tree` couldn't read Flatpak apps, and egui apps' roles came back empty** (Linux; *found in
  testing*, checking Herb's Terminal's accessibility). A Flatpak app reaches the accessibility bus through its
  sandbox's `xdg-dbus-proxy`, so the bus gave the proxy's process, not the window's, and `tree` answered
  `not_supported`. Apart from that, AccessKit (which egui uses) answers AT-SPI's `GetRole` with a number but not
  `GetRoleName`, so every role was empty. **Fixed in #44:** the app is matched by the sandbox instance in
  `/proc/PID/root/.flatpak-info` (the app and its proxy share it), and role numbers are named from AT-SPI's own
  list (`scripts/gen-atspi-roles.sh`). Checked on the Linux machine with the Herb's Terminal Flatpak: its buttons
  and tabs listed with their roles, three runs out of three.
- [x] 2026-11-30: **A check with no tests passed** (Mac, Linux, Windows; *found in testing*). `scripts/check.sh` said a machine passed "(0 tests)" when no test ran on it. It now fails and says so. **Fixed in #53.**
- [x] 2026-11-30: **The version tests compared the programs with their own constant** (Mac, Linux, Windows; *found in
  testing*), so a wrong version passed; the version itself was right. They now compare with the one counted from
  VERSION and git. **Fixed in #53.**
- [x] 2026-12-01: **`curve25519-dalek` 4.1.3 has a vulnerability, RUSTSEC-2026-0620** (Mac, Linux, Windows; *found in
  testing*, by `cargo audit`). A calculation bug in its AVX-512 code, which only nightly builds use: ours are stable, so
  no copy was open to it. It came in through `spake2` 0.4, whose only version with the fixed library is the pre-release
  0.5.0-pre.0, pinned until there is a full one. A test holds the pairing to results recorded with 0.4.0, so copies built before
  still pair with new ones. **Fixed in #53.**
- [x] 2026-12-01 (Mac, Linux, Windows): **The spec didn't match the program** (*found in testing*) in about fifteen places: commands and tools that aren't built, server-sent events, a broken table, what `status` reports. Corrected. #54
  - [x] Mac
  - [x] Linux
  - [x] Windows
- [x] 2026-12-01 (Mac, Linux, Windows): **Tests left their folders behind when they failed** (*found in testing*): the take-over and program tests removed them only after passing. They go either way now. #54
  - [x] Mac
  - [x] Linux
  - [x] Windows
- [x] 2026-12-01 (Mac, Linux, Windows): **NOTICES and `scripts/mc-exec` had fallen behind** (*found in testing*): two crates' versions, and the fixes for big files and `~`. `scripts/check.sh` now fails when NOTICES isn't Cargo.lock's list. #54
  - [x] Mac
  - [x] Linux
  - [x] Windows
- [ ] 2026-12-01 (Mac, Linux): **Tests that wait a fixed time** (*found in testing*): `listen.rs`, `desktop_x11.rs`, `desktop_gnome.rs` (three), `observe_linux.rs`, `macos_observation.rs`. Some check that nothing happens and need one; the rest should wait for a signal.
  - [ ] Mac
  - [ ] Linux
- [x] 2026-12-01 (Mac, Linux, Windows): **A worker with a long host name lost its hardware address** (*found in testing*, by the first run on GitHub): pairing kept 64 characters of its id, so it wasn't recognised after a restart or a new address. #54
  - [x] Mac
  - [x] Linux
  - [x] Windows
- [x] 2026-12-01 (Mac, Linux, Windows): **An install had no way back** (*found in testing*, by the Adversary): a worker that didn't start would have put its machine out of reach. `place.sh` keeps what it replaces, each worker puts itself back unless the master confirms the new one, `--back` undoes an install, and `--drill` proved it on both workers. #55
  - [x] Mac
  - [x] Linux
  - [x] Windows
- [x] **A click by id on Linux may skip the take-over question** (*found in testing* 2026-12-01, by the Reviewer's trial; read in the code, not yet reproduced). Linux. `click_without_pointer` in `agent/src/takeover.rs` doesn't ask before the GTK 4 path presses Tab. Closed, not a bug: `bring_forward` always asks first, and on GNOME a saved Cancel refused it in 3 of 3 runs (X11 and the live question not run). #57
  - [x] Linux
- [x] 2026-12-01 (Mac, Linux, Windows): **Running `place.sh` twice lost the way back** (*found in testing*, by the Sage and the Adversary), and a failed build could still be copied. Rewritten: it builds and checks first, never keeps the version being placed, replaces the app only once the worker answered, and undoes a replacement that hangs. `scripts/place-test.sh` runs it from start to finish on stand-in machines (39 cases; Windows' own commands only in its drill). #58
  - [x] Mac
  - [x] Linux
  - [x] Windows
- [ ] 2026-12-01 (Linux, Windows): **Rare endings of an install** (*found in testing*, by the Reviewer, none loses a machine): placing a newer commit within three minutes of an interrupted run overwrites what is kept; a rerun just as the three minutes end can report an install that is being undone; on Linux the unit can end while the new program is still setting up the GNOME extension; on Windows a replacement that hangs is left running.
  - [ ] Linux
  - [ ] Windows
- [x] 2026-12-01 (Linux, Windows): **The test run deletes the machine's real polkit rule** (*found in testing*, after the install of 0.2.154), and on Windows changed its firewall. Cleanup didn't obey `MC_NO_SYSTEM_SETUP`, as Start does, so the tests deleted Linux's polkit rule (seen in its journal at every `check.sh` since 2026-11-30), and on Windows they added and removed the pairing firewall rule. Both obey it now; tests with stand-ins for `sudo`, and the firewall read before and after, hold it. #60
  - [x] Linux
  - [x] Windows
- [x] **`scripts/mutants.sh` ran outside the Mac's slot with no memory limit** (*found in review* 2026-12-05: a mutation run beside other heavy runs could take the Mac past its memory budget). It now takes the slot five mutants at a time and queues again after each chunk, runs one job and kills any of its processes above 4 GB.
  - [x] Mac
- [ ] **`marked_version` in `core/src/lib.rs` has no test** (*found in testing* 2026-12-05): a mutation run (`scripts/mutants.sh -f core/src/lib.rs`) missed both its mutants, so nothing notices it returning an empty or wrong version. `scripts/release.sh` looks for that mark in the built files, so a test that it holds the version between its mark and end would catch them.
  - [ ] Mac
  - [ ] Linux
  - [ ] Windows
- [x] **A mutation run's memory watchdog could kill another worktree's tests, and a force-killed run left its copy of the tree behind** (*found in review* 2026-12-05, the Reviewer's notes on herbs-download-manager#124, whose `scripts/mutants.sh` this one follows). The watchdog picked the processes to watch by the start of the copy's folder name, `cargo-mutants-<folder>-`, so a run in `foo` also watched the copies of a sibling worktree `foo-bar`; it now takes only names that run straight from that start to `.tmp`. A run killed with SIGKILL couldn't remove its snapshot in the temporary folder; snapshots are now named `mc-mutants.<pid>.XXXXXX`, and the next run removes those whose run has gone and that no process still uses. Two later fixes of herbs-download-manager#124 come along: a chunk still queued when the script is force-killed never runs, and `MUTANTS_OUT` moves the results (made absolute, since the chunks run from the copy).
  - [x] Mac
- [x] **A mutation run never removes a snapshot in the old name form** (*found in review* 2026-12-05, the Reviewers' low notes on herbs-download-manager#128, fixed there in herbs-download-manager#129). `scripts/mutants.sh` named its copy of the tree `mc-mutants.XXXXXX` before it took up herbs-download-manager#128; the sweep of leftover copies only looks at names with a run's pid, so one left by a killed older run stays in the temporary folder for good. Snapshots in the old form now go once they are a day old, hold a copy of the tree and nothing uses them.
  - [x] Mac
- [x] **A mutation run is refused when another process has taken the last run's pid** (*found in review* 2026-12-05, the Reviewers' low notes on herbs-download-manager#128, fixed there in herbs-download-manager#129). `scripts/mutants.sh` refuses to start while the pid in `.build/mutants/run.pid` is alive. After a force-killed run, any unrelated process that gets that pid keeps the worktree's runs refused. The pid now counts only while it is still `mutants.sh`.
  - [x] Mac
- [x] **A mutation run answers a setting that isn't a whole number with a shell error** (*found in review* 2026-12-05, the Reviewers' low notes on herbs-download-manager#128, fixed there in herbs-download-manager#129). `MUTANTS_MEM_GB=4.5` or `MUTANTS_CHUNK=two` gave the shell's own arithmetic error instead of saying which setting is wrong, and a fraction as the memory cap would start cargo-mutants without its watchdog. `MUTANTS_MEM_GB`, `MUTANTS_CHUNK` and `MUTANTS_JOBS` are now checked first, and a bad one is named.
  - [x] Mac
- [x] **A mutation run's memory watchdog goes by the copy's folder name** (*found in review* 2026-12-05, the Reviewers' low notes on herbs-download-manager#128, fixed there in herbs-download-manager#129). It watches the processes whose command names the run's copy of the tree. With `CARGO_TARGET_DIR` outside the copy the test programs don't name it, so nothing is capped; and two checkouts with the same folder name make copies with the same start, so each run's watchdog can kill the other's tests. It now watches the processes descended from the run, and those left without their parent in a process group one of them had, so neither names nor folders matter.
  - [x] Mac
- [x] **A mutation run's messages name `.build/mutants` when `MUTANTS_OUT` moved it** (*found in review* 2026-12-05, a low note on herbs-download-manager#128, fixed there in herbs-download-manager#130). The messages about a failed listing, a failed chunk and processes killed above the memory cap point at `.build/mutants`, where nothing is when the results were moved. They now name the folder in use.
  - [x] Mac
- [x] **Two of `mutants.sh`'s tests don't hold what they say** (*found in review* 2026-12-05, herbs-download-manager#129's Reviewer and Adversary, fixed there in herbs-download-manager#130). The watchdog test's stand-in `ps` marks any command naming a hog file as oversized, so a `dirname` or `cat` of one could be killed and fail the test now and then. The `COLUMNS` test passes on the Mac without the fix. The stand-in now marks only a shell running a hog, and cuts at `COLUMNS` without `-ww`, so the test fails on the Mac without the fix.
  - [x] Mac
- [x] 2026-12-05 (Windows, *found in testing*): **A Windows observation test failed once in a whole check** (`scripts/check.sh` on e6a946f, a change to scripts only). `file_activity_is_recorded_in_order_with_its_details` panicked at `agent\tests\common\mod.rs:56` and passed in the Windows rerun on the same commit. The same check's first run failed the Mac's `a_program_with_a_sandbox_of_its_own_is_watched_from_outside` (the open entry of 2026-11-26). **Cause (the app, not the test):** the ten Windows observation tests start a kernel trace session each, more than Windows runs at once; since #47 a recorder waits up to 30 s for a free place, but `observe_start` gave up after 10 s with "the tracer didn't start the target in time", the answer `tool()` panics on at that line. **Fixed:** `observe_start` waits for the recorder's own place wait (`PLACE_WAIT`, shared) and 15 s more, and stops a tracer that still hasn't started the target, so it can't run it later unfollowed (`a_tracer_that_waits_for_a_place_before_starting_is_waited_for`, a stand-in tracer that takes 11 s; it failed first). The panic's message wasn't kept, so the cause is the one path that fits, not one seen in the log.
  - [x] Windows
- [x] **A re-run of `scripts/check.sh` loses the failed run's log** (*found in testing* 2026-12-05, master-control#67, whose first Windows panic was lost this way; fixed first in herbs-download-manager#134). Every run writes `.build/check/<machine>.log` afresh, so the log of a failed machine is gone once the check runs again. A failed log is now also copied to `.build/check/failed/<machine>-<YYYYMMDD-HHMMSS>-<commit>.log` (`scripts/keep-failed-log.sh`, the newest ten a machine kept), and its failure line names that copy.
  - [x] Mac

- [ ] 2026-12-05 (Mac, *found in testing*): **Mac sessions can't be stopped in time while the machine makes file events
  faster than `eslogger` writes them.** With two programs opening a file in a loop beside the twelve Mac observation
  tests (each session runs its own `eslogger`), `stopping_a_session_stops_the_target_and_what_it_started`,
  `a_session_stopped_at_once_says_its_target_was_killed` and `a_running_program_is_followed_and_left_running` failed in
  every run: a session ends only once the system's events have caught up with the target's end, and they fall further
  behind every second, past `observe_stop`'s 15 s. Not seen in normal runs. One `eslogger` shared by every session on
  the machine would cut the load to a twelfth. **Part done (#76):** one `eslogger` per Mac now, and a stop ends what
  it started and confirms it with the system instead of waiting for the events; under this stress the two stop tests
  now pass (3 of 3 runs; 3 of 3 failed before). **Still open:** `eslogger` itself can't keep up with that load: alone,
  writing to `/dev/null`, it used a whole core (106%) and managed about 17,000 lines a second, falling 0.9 s further
  behind every second (22 s after 24 s). The attach test still fails under it, and so does a session's start (next
  entry). Only a reader faster than `eslogger` would fix it.
  - [ ] Mac
- [x] 2026-12-06 (Windows, *found in testing*, the Commander's task 36 after installing 0.2.187; fixed in #70): **A Windows
  observation stopped while its target runs answers "lost" now and then.** One of five observes (`cmd /c echo hi`,
  stopped 3 s in on a busy Windows) and one of three of `ping -n 20` stopped 2 s in came back `lost`: "the tracer
  ended without finishing the session". **Cause (seen with timing lines in the tracer):** a stop ended only the
  programs already in the session's list, which fills from the system's events; those come a second or more late, and
  later on a loaded machine. The `ping` that `cmd` had started wasn't in it yet, so it ran on, and the tracer waited
  for it to end by itself (19 s), past `observe_stop`'s 15 s, which then killed the tracer before it wrote how the
  session ended. 0 of 30 on an idle Windows; both losses came while builds loaded it (the Commander saw 12 GB of
  `link.exe` on 15.6 GB, HDM task 89 cuts that). **Fixed:** a stop also ends what the system's own process list
  says the target has started, and any program whose start is told after the stop
  (`a_stop_ends_what_the_target_started_before_its_events_arrive`; it failed 2 of 2 before).
  - [x] Windows

- [x] 2026-12-06 (Mac, *found in review* of #72): **check.sh's down-machine skip owed a check for a working tree and passed silently when nothing ran.** With `-w` a skipped machine was added to `owed-checks.md` under HEAD, which isn't what was tested; it now prints "skipped (down), working tree: nothing owed". A run where every machine asked for is down printed only the skipped lines and exited 0; it now also prints "nothing ran". `scripts/check-down-test.mjs` gains both cases (failed first).
  - [x] Mac

- [x] 2026-12-06 (Linux, *found in testing* of #74): **`a_tone_played_is_heard_with_its_time_level_and_pitch` fails while anything else plays sound on the machine.** It listens to the speaker, so Microsoft Edge playing on the Linux machine was heard as one 11 s sound from 0 s (`timed_out: true`) in two runs; the rest of the Linux run passed with that test skipped. It should listen to its own tone only, or skip with a message when other streams are playing. Fixed: on Linux the test plays and records on a silent output of its own (a PipeWire null sink, made with `pw-cli` and gone when it is), and plays a faint 440 Hz sound to the default output meanwhile to prove that only its own tone is heard. #77
  - [x] Linux
- [x] 2026-12-06 (Mac, *found in testing*, Setup queue item 3): **A Mac stop on a busy machine took eslogger's lag twice.** With other sessions' builds loading the Mac (load 24 to 125), `stopping_a_session_stops_the_target_and_what_it_started` and `a_session_stopped_at_once_says_its_target_was_killed` took over 10 s in 5 of 10 runs of `observe_macos`. Timing lines in the tracer showed why: a stop waits for eslogger to tell the killed processes' ends (2 to 13.5 s behind), then a `settle` waited the full 5 s for a marker through the same lagging stream, and whatever it brought was dropped, because `kernel` leaves out events of ended and unknown processes. **Fixed:** with the system's events nothing is waited for once every known process has ended (`once_every_known_process_has_ended_later_system_events_add_nothing`, from the closed #71), and a stop now ends what it started and confirms each death with the system instead of waiting for the events (`Recorder::end_all`), with one `eslogger` per Mac shared by every session. In 10 interleaved runs at the machine's normal load (24 to 52), 0 failed after and 3 failed before (all three `stopping_a_session_...`); with two programs opening a file in a loop beside it, both stop tests passed in 3 of 3 runs after and failed in 3 of 3 before. #76
  - [x] Mac
- [ ] 2026-12-06 (Mac, *found in testing*, #76's stress runs): **A Mac session can't start while the shared `eslogger` is far behind.** With two programs opening a file in a loop beside `observe_macos`, `observe_start` answered "the system's events couldn't be read: none of the system's events arrived in time" in `a_program_with_a_sandbox_of_its_own_is_watched_from_outside` (3 of 3 runs) and `a_running_program_is_followed_and_left_running` (2 of 3; the third time its target's end wasn't told within 30 s). A session waits up to 8 s for its own first event; a fresh `eslogger` per session started with no backlog, but the shared one is by then seconds behind (0.9 s more every second under this load, the entry above). Not seen at normal load (0 of 10).
  - [ ] Mac
- [ ] 2026-12-06 (Windows, *found in testing*, `scripts/check.sh` of #76 at 4fda091, no Windows code changed): **A Windows session now and then takes the console host for its target.** In one run of `observe_windows`, `file_activity_is_recorded_in_order_with_its_details` found the target's write made by `conhost.exe`, not `mc-test-target.exe`, and `it_records_what_the_linux_tracer_records_where_windows_can_tell` found the target's own start told with the console host's command line (`\??\C:\WINDOWS\system32\conhost.exe 0xffffffff -ForceV1`). Both passed at 313ac95 and f0b889e the same afternoon. Log: `.build/check/failed/windows-20261206-154641-4fda091.log` on the Mac. The next run, 2 minutes later, failed `a_stop_ends_what_the_target_started_before_its_events_arrive` ("the child 4976 is gone", `windows-20261206-154841-4fda091.log`). Both ran while another session's mutation run held Windows (slot taken 15:46:49, `check.sh` doesn't wait for slots); in its own slot the same commit then passed all 157. Cause not looked into yet: under load the target's pid seems to get the name and command line of the `conhost.exe` Windows starts beside it.
  - [ ] Windows
- [x] 2026-12-06 (Mac, Linux, Windows, *found in testing* of #76): **`scripts/check.sh` didn't wait for a machine's slot.** It ran its tests on a machine while another session's heavy run held that machine's slot: two Windows checks of #76 failed beside a mutation run (the console-host entry above, and a stop test), and passed in a run of their own. Each machine's run now takes that machine's slot first (`slot.py run mac|linux|windows`, the Mac's with 6 GB of memory to spare), the Windows clean-up inside it, and waits its turn there; security stays outside. `scripts/check-slots-test.mjs` checks that every machine's commands run inside their own slot (failed first).
  - [x] Mac
  - [x] Linux
  - [x] Windows
- [ ] 2026-12-06 (Linux, *found in testing* of #77): **`ui::tests::the_status_section_shows_what_is_going_on_and_redraws_when_it_changes` fails now and then.** It failed once in `check.sh` on Linux at 08a9b04 (the log kept only the end of a pixel-buffer comparison, so which assertion is not known; most likely the redraw compared against the picture before a worker came back, which the test's own comment says the watching thread can put back), then passed 3 of 3 runs alone on the same commit. The test should not race the thread that keeps the status fresh.
  - [ ] Linux
- [x] 2026-12-06 (Windows, *found in use*, HDM W3's mutants and W4's test-app): **Calls running on a worker that an update replaced waited out their whole hour.** At 16:10 `scripts/place.sh` replaced the Windows worker. The two `exec` calls under way since 16:08 and 16:09 had no answer until the master gave up at 3,700 s, at 17:10 and 17:11 ("unreachable"). The new worker never knew of them, and nothing told the caller. A call still waiting now checks every 20 s, in its own conversation, that the worker still knows it, and ends with `worker_restarted` once it doesn't (`a_call_ends_with_a_clear_error_when_its_worker_restarts_under_it`, failed first). `agent_restart` checks the plain API too: a request ends as soon as its agent is killed. On Windows it didn't: every command the agent started inherited the agent's open connections, the request's own among them, so the connection stayed open until the command ended. Windows commands now inherit only their own input and output. #80
  - [x] Mac
  - [x] Linux
  - [x] Windows
- [x] 2026-12-06 (Windows, *found in use*, gallery-syncer's check.sh): **`mctl: stale_session` while other sessions used the same worker.** Every `mctl` process starts its own conversation with the worker, and the worker ended all the others whenever one started. A push between its hello and its message was refused, and its one retry was hit the same way (16:49:58 and 16:56:07, beside other sessions' `exec` calls in the master's activity log). A new conversation now leaves the others going; the worker keeps the 4,096 most recently used. Each call now has a conversation of its own, so calls side by side in one `mctl mcp` no longer refuse each other's numbers (`a_new_conversation_leaves_the_others_going`, failed first). #80
  - [x] Mac
  - [x] Linux
  - [x] Windows
- [x] 2026-12-06 (*found in review* of #80, the Reviewer's low note): **A call whose worker was unpaired while it ran waited out its hour.** A worker unpaired (`mc-agent unpair`) and restarted mid-call answers the waiting call's 20 s check with `not_paired`, not `stale_session`, and the check ignored every answer but `stale_session`, so the call waited up to 3,700 s. It now ends at once with `not_paired`, naming the worker (`a_call_ends_with_a_clear_error_when_its_worker_is_unpaired_under_it`). #81
  - [x] Mac
  - [x] Linux
  - [x] Windows
- [x] 2026-12-07 (Mac, *found in testing*: GitHub Actions on main after #80 and #81): **A call could end 30 s after its worker restarted instead of at once.** A worker that is stopping can take in the waiting call's check and never answer it. The check then waited out its whole 30 s, and `a_call_ends_with_a_clear_error_when_its_worker_restarts_under_it` failed on the macOS runner ("the call ended soon after the worker restarted: Timeout"). A check now waits at most the time between two checks (never less than 2 s); one left unanswered changes nothing, and the next one finds the restart. New test `a_call_ends_soon_after_a_restart_even_when_a_check_went_unanswered` (a listener on the worker's port that takes connections and says nothing) failed first.
  - [x] Mac
  - [x] Linux
  - [x] Windows

- [ ] 2026-12-07 (Mac, *found in testing* of #84, GitHub Actions run 47731586052): **`workers_announce_themselves_and_are_found_again_after_moving` failed once on the macOS runner.** After the worker restarted on another port, the 4 s scan heard no announcement (`heard` empty at master_and_worker.rs:319, "index out of bounds: the len is 0"); it passed in the same commit's other runs and in about 60 runs before. The worker announces when it starts and then every 2 s, so a 4 s scan should hear two; the cause isn't found yet.
  - [ ] Mac
- [x] 2026-12-07 (Linux, *found in testing*: building the worker on the Mac's arm64 Linux VM): **mc-agent didn't build on arm64 Linux.** The observer's attach check called the x86_64 tracer's `attach_needs_root`, which is built only on x86_64, and the stack unwinder (framehop) was a dependency on every Linux. The attach check and framehop are now limited to x86_64 Linux, where the tracer is. On the arm64 VM (Ubuntu, Lima) the agent builds, its tests pass and clippy `-D warnings` is clean; it runs there as the worker `linux-vm`. #85
  - [x] Linux
- [ ] 2026-12-08 (Mac, *found by check.sh* of #87): **`a_call_ends_with_a_clear_error_when_its_worker_is_unpaired_under_it` can fail when its worker restarts.** The test stops the worker and starts it again on the same port at once, and the Mac said "can't listen on port 50846: Address already in use (os error 48)" (mctl/tests/master_and_worker.rs:50). The change it ran under only moved serde_json to 1.0.157 in Cargo.lock.
  - [ ] Mac
- [x] 2026-12-08 (Mac, *found by check.sh's cargo audit*): **main failed cargo audit on serde_json 1.0.154 (RUSTSEC-2026-0649 and RUSTSEC-2026-0650),** so every check.sh failed its security line. Fix: Cargo.lock takes serde_json 1.0.157 (`cargo update -p serde_json`); the Cargo.toml files already allow it.
  - [x] Mac
  - [x] Linux
  - [x] Windows
- [ ] 2026-12-12 (Windows, *found by check.sh* of #89): **check.sh fails on Windows whenever the PC's clipboard holds something that isn't text.** `the_clipboard_holds_what_was_set` (agent/tests/desktop_windows.rs) refuses to run and fails ("the clipboard holds something that isn't text; copy some text or clear it, then run this test again"), so a picture or files someone copied on that PC fail every check. The test should save what is on the clipboard, every format, and put it back itself.
  - [ ] Windows
- [ ] 2026-12-12 (Mac, *found in use*: a session couldn't drive Microsoft Teams; "fix the Master Control accessibility issue"): **The master-control MCP server the Claude app starts had no Accessibility or Screen Recording.** The Claude app starts its MCP servers as programs responsible for themselves, so macOS asked about `mctl` itself, and its Accessibility grant was tied to the hash of a build replaced the same day (ad hoc signing); Screen Recording had never been given to it. Run from a Claude Code shell, the same `mctl` worked, borrowing the CLI's grant. Fix: on the Mac the master runs behind a launcher that never changes from build to build (`mctl-launch`, installed as `mctl`; the master is `lib/mctl`), so a grant given once stays; `place.sh` puts it in place once and says when the permissions must be given again. `status` now names the program to give them to (`permissions_for`, the one macOS holds responsible) and what to do (`permissions_advice`), and the tools' errors say the same. Tests: place-test.sh's three launcher cases (failed on the old place.sh), `the_holder_is_the_app_a_program_is_in_or_the_program_itself`.
  - [ ] Mac
- [x] 2026-12-12 (Mac master, *found by W4's check.sh*): **with the master 0.2.271 on the Mac and the 0.2.216 workers, any second call to a worker ended a long call with a false `worker_restarted`** (the worker's pid unchanged), so every check.sh with Linux or Windows failed. The master checks on a waiting call through its conversation, but the older workers end every conversation at each hello. Now only a worker whose hello says `conversations_apart` is checked on; an older one's calls are waited for as before.
  - [x] Mac
- [x] 2026-12-13 (Mac, *found while making `origin` the local trunk*): **`scripts/release.sh --publish` would push the release tag to the local trunk, not to GitHub**, so `gh release create --verify-tag` would find no tag there. It now pushes to the remote `github`. Checked with throwaway remotes: the old script left the tag on the trunk only, the new one puts it on GitHub.
  - [x] Mac
- [ ] 2026-12-18 (Linux, *found in installer review*): **When `~/.local/bin` is a symbolic link, an upgrade can leave the old window running.** The installer compares the path in `/proc` with the link name. Resolve the directory before comparing paths and test that the app reopens.
  - [ ] Linux
- [x] 2026-12-18 (Linux): **The Linux release tarball carries a macOS file attribute.** release.sh packs it on the Mac with `tar -czf`, which stores `com.apple.provenance`, so unpacking it on Linux (the installer does) prints `tar: Ignoring unknown extended header keyword 'LIBARCHIVE.xattr.com.apple.provenance'`. It installs fine; the warning is noise. Pack with `--no-xattrs` (or `COPYFILE_DISABLE=1`). *Found in the 0.2.304 release*.
  - [x] Linux
- [x] 2026-12-18 (Mac, *found in use*): **Master Control on the Mac lost Accessibility again without a word.** Every copy was signed ad hoc, so macOS knew it by the hash of its bytes: the Accessibility grant still named the launcher of the Dec 7 build (cdhash ef87b7…) while the one installed was 44e99c…. Fix: every copy is signed with a local identity, "Master Control Local", and a fixed identifier (`scripts/mac-signing.sh`), so a grant outlives updates; with no identity the install warns, and once it exists `place.sh` fails on an ad hoc copy. Proved on 2026-12-18 after the grant was given again: a fresh `place.sh mac` kept the launcher's requirement (identifier and certificate), and a server started on its own afterwards had Accessibility. Tests: place-test.sh's four signing cases (two failed on the old place.sh), its keychain case, `the_mac_identity_is_found_by_its_name_alone`.
  - [x] Mac
- [x] 2026-12-19 (Linux): **The Linux release tarball names my Mac account as its file's owner.** `tar` stores the packing account's user and group names, so 0.2.304's tarball showed my local account name to anyone who listed it (`tar -tv`). release.sh now packs it as root:root. *Found in the HR1 re-release*.
  - [x] Linux
- [x] 2026-12-19 (Mac, *found in the slot waits*): **Linux checks queued for hours on the one Linux worker while the Mac's Linux VM sat idle.** `scripts/check.sh` now runs its Linux tests on whichever of the Linux worker and the Mac's Linux VM is free first; a set `MC_LINUX_HOST` pins them to one machine. The VM got Xvfb and the other packages the X11 tests use.
  - [x] Linux
- [x] 2026-12-19 (Mac, *found in review*): **Without slot.py, a lane name left over from an outer slot run could send the Linux checks to the wrong machine.** `scripts/check.sh` now ignores it there and runs on `MC_LINUX_HOST`, else the Linux worker; with slot.py it takes only the Linux lane the pool grants.
  - [x] Linux
