# Working in Master Control

My rules are in the `owner-preferences` skill; this file holds what is particular to this project.
The spec is `SPECIFICATION.md`; `bugs.md` and `enhancements.md` are the trackers, at the root (open decisions, probes and build steps are entries there);
the reference study is in `.investigation/` (untracked). The repo is public on GitHub
(`dunkelherzmann/master-control`, since 2026-11-12): nothing private goes into tracked files (no machine names,
LAN addresses, local paths or pictures of real desktops; other names for the machines go in the
untracked `scripts/hosts.env`).

## What it is

An installable agent serving an HTTP API and MCP so coding agents can see and drive a machine (screen,
keyboard, mouse) and observe everything a target app does (syscalls, files, registry, memory, network, logs),
on Linux, Windows and macOS. Rust core; it productises the `master-control` skill.

- **`AGENT-GUIDE.md`** is for agents that use Master Control (this file is for working on it). It is built into
  `mctl`; a test fails when it doesn't name a tool, so a new tool gets a line there in the same change, and in the
  two tool lists `agent/tests/api.rs` pins.
- **Layout:** Cargo workspace: `core/` (event store), `agent/` (the `mc-agent` program), `mctl/` (the master),
  `app/` (the `master-control` window, self-drawn until its egui rewrite in `enhancements.md`; icon `design/icon.svg`).
- **Master and workers** (my design): the master (`mctl`, the Mac) has full control of itself and its workers;
  a worker (`mc-agent start`, then `mc-agent pair CODE` with the code `mctl pair` shows) is controlled by its
  master only; `cleanup` on either removes everything. The app is one window over these: Master or Worker, then
  Start / Pair / Cleanup.
- **Observation** is a helper process (`mc-agent observe-run`): ptrace on Linux, ETW on Windows (needs admin), sandbox reports
  and `eslogger` on macOS;
  its test target is `agent/src/bin/mc-test-target.rs`.

## Build, test, install

- `cargo test --workspace` on the Mac; `scripts/check.sh` on all three machines (sends the last commit to Linux
  and Windows through Master Control with `scripts/mc-exec`; `-w` sends the working tree). It runs clippy on each machine: code gated per system
  leaves helpers and imports unused elsewhere, which only that system's lint shows. A machine marked down (`slot.py
  down`) is skipped as "skipped (down), owed" and its check added to the agent queue's `owed-checks.md`
  (`node --test scripts/check-down-test.mjs`); with `-w` nothing is owed, and a run where every machine asked for is
  down says "nothing ran".
- `scripts/mutants.sh` (cargo-mutants on `mc-core`; `-f FILE`, `--all`) before merging a core change; it reports. It takes the Mac's slot five mutants at a time (`MUTANTS_CHUNK`), one job, each process capped at 4 GB, so whoever waits for the slot goes next; keep it that way (`node --test scripts/mutants-test.mjs`).
- Linux GUI tests use Xvfb (they set `DISPLAY` and clear `WAYLAND_DISPLAY`, which picks the X11 backend).
  Windows GUI tests need the desktop session, which is where Master Control's `exec` runs them.
- `scripts/release.sh` builds every system's files from pushed `main` into `dist/release-<version>/`, checks each says
  that version, and tags locally; it publishes only with `--publish`. `scripts/notices.py` writes NOTICES (check.sh
  fails when it isn't Cargo.lock's list). GitHub Actions tests every pull request.
- `windows/scripts/build.cmd` builds the Windows app. Add `--worker` to build the worker too.
- `macos/scripts/build.sh` makes `dist/Master Control.app`; the Linux file is the static musl build, and the Linux
  worker is that same file (`master-control agent start`); there is no separate Linux `mc-agent` to ship.
- `scripts/place.sh [mac linux windows]` builds the last commit and installs it on all three (master, apps,
  workers), and fails unless every copy then reports the new version. Each worker puts the old program back by itself unless
  the new one is confirmed; `--back` undoes an install, `--drill` proves the way back.
- **Installed copies:** `/Applications` on the Mac, the desktop on Linux and Windows. Workers: Linux (service
  `master-control`) and Windows (task "Master Control"), both paired; the Windows firewall rule covers public
  networks too (my choice).
- **The master** is `~/.local/opt/master-control/mctl` (`machines`, `call MACHINE TOOL JSON`, `mcp`). The AI agents'
  `master-control` MCP server on the Mac is the app's program as `master mcp` (Start registers it): the Claude app
  starts servers disclaimed, and the launcher then gets no Local Network (workers "No route to host"). Prove an MCP-path
  change through `/Applications/Claude.app/Contents/Helpers/disclaimer --pgroup -- CMD`. It is the launcher (`mctl/src/bin/mctl-launch.rs`) that holds
  Accessibility and Screen Recording; the master itself is `lib/mctl` beside it. Install with `scripts/place.sh mac`,
  never by copying `target/release/mctl` over `mctl`: that drops the launcher, and the next Claude app server loses
  both permissions (2026-12-12). Change the launcher only when it must: a new one needs both permissions again. The
  old skill's `mctl` stays on PATH for `mctl test` and the projects' test scripts.
- A remote install that builds `origin/main` or a sent commit: check on that machine that it built the commit
  you meant before calling it installed.

## Traps

- **Another session works here too** and merges its own pull requests: before tidying trackers or branches, fetch
  and read `gh pr list --state all`, then change only what is still out of date.

- **Mac tests must not really act.** Tools run from a Claude session inherit Claude's Screen Recording and
  Accessibility permissions, so an input tool would move my mouse: Mac tests call input or screenshot tools
  only when the permission is missing. `MC_NO_ACTIVATE` did not stop the app's window becoming active.
- **Trying a launchd agent on the Mac** without raising the firewall prompt: set its listen address to loopback
  with `launchctl setenv` before bootstrap and `unsetenv` after; check `socketfilterfw --getglobalstate` first.
- **Prove an install** by something only the new build has (the version), and build
  each program by name: `cargo build -p a --bin a -p b` builds only `a`'s program.
- **A report or state read straight after an accessibility action can be the old one** (UI Automation's Toggle,
  GTK through AT-SPI): wait for the change, briefly, before answering.
- **Input to a Mac app in the background** (public calls only): key events posted to the app's pid arrive in its
  focused field; mouse events posted the same way are ignored by AppKit; a Command shortcut arrives only some of
  the time unless the window is first made the app's main window (`AXMain`) and the shortcut's menu item is
  pressed. A shortcut needs the app to have that menu item: the test window has an Edit menu for this reason.
  The gated Mac test (`MC_MAC_GUI_TESTS=1`) acts only on its own window, which stays behind.
- **Linux, a tracer started through sudo** can't be signalled by the agent: a `stop` file in the session's folder
  stops it; `setfsuid`/`setfsgid` to the invoking user keeps what it writes the user's while the right to trace
  stays. Install the stop-signal handler before any early return into another session loop.
- **Windows runs only a few kernel trace sessions at once** (error 1450): more observation tests in parallel
  than that fail unless the recorder waits for a place.
- **A test agent that sends input must have asking off** (`{"active_within_s":0}` in its home's `take-over.json`,
  as `agent/tests/common` and `api.rs` do): otherwise someone using the machine during the run gets the take-over
  question from the test, and a Cancel fails it (2026-11-27, on Windows).
- **Tests that run the master's Start or Cleanup must set `MC_AGENTS_HOME`** (a scratch folder) and `MC_NO_SYSTEM_SETUP`: without
  them they edit every AI agent's real settings and the machine's rules (`scripts/guard-bash.py` blocks it by hand).
- **macOS windows:** the window list and the accessibility layer name the same window differently (a browser
  tab playing sound has a mark in one); match them by `_AXUIElementGetWindow` (unpublished but present), then
  title, then place. `AXWindows` lists only the windows on the desktop in view. A system dialog (layer 8, owner
  `UserNotificationCenter`) gives no window number and no title, and the window list counts its shadow (75 points
  a side on macOS 27) where accessibility doesn't: it is matched by sitting in the middle of the listed frame.
- **Two clicks on one spot within the double-click time are a double click,** even from two tool calls: don't
  click an element to give it the keyboard when it already has it.
- **macOS crashes are caught by the recorder** (`mac_crash.rs`): it sets itself as the handler for fatal crashes
  (`EXC_CRASH`), children inherit that, and the kernel's message brings the thread and task to read the stack
  from. The reply must be "not handled" or the process never dies. A Mac program's file has no base address of
  its own (`relative_address_base` is 0): its first loaded part's address is the base.
- **macOS crash reports** (`~/Library/Logs/DiagnosticReports/NAME-date.ips`) arrive about two seconds after a
  crash, but a program that crashes repeatedly gets one only for its first crash for a good while, whatever is
  cleared. A copy under a new name is reported at once, so the crash test makes one each run and removes exactly
  the reports and notes it caused (my go-ahead, 2026-11-11).
- **`mctl call` is one process per call,** so the master's own tools keep no last picture between calls: give
  desktop positions, not window-relative ones.
- **Test GUI input against a real toolkit app as well as a raw fixture window:** a raw X11 window accepted a
  borrowed-keycode character that GTK 4 dropped. Run a new suite several times before merging; flaky tests
  showed only on reruns.
- **GNOME on Wayland** (the Linux machine runs Ubuntu 26.10 with GNOME Shell 51, Wayland only): screen, input, windows and clipboard
  go through our shell extension (`linux/gnome-extension/`, embedded in `mc-agent`, installed by `start`). Its
  `API` number in `extension.js` and `gnome.rs` goes up together with any change to its methods. GNOME Shell loads
  a new or changed extension only at sign-in, and GJS caches modules by path, so reloading it in place keeps the
  old code. To run a change without signing out, run `linux/scripts/load-gnome-extension.sh` on the Linux machine
  (after `mc-agent start` put the new files in place): it loads a copy from a new folder named after the UUID
  through Looking Glass, typed with Mutter's RemoteDesktop D-Bus API, which needs no prompt.
  Raising `API` cuts the installed Linux worker off the desktop (it refuses an older extension): after `place.sh`,
  run the loader there at once (send it with `scripts/mc-exec linux --put`).
  Each new GNOME release must be added to `shell-version` in `metadata.json`, or the shell won't load it; GNOME 51
  also dropped `Clutter.get_default_backend()` (the backend now comes from `global.stage.context`).
  `org.gnome.Shell.Screenshot` and `Introspect` refuse callers that aren't GNOME's own. The session locks after 5
  idle minutes; `sudo loginctl unlock-session N` unlocks it without the password.
- **AT-SPI and Flatpak:** a sandboxed app's bus connection is its `xdg-dbus-proxy`, so match it by the instance id in
  `/proc/PID/root/.flatpak-info`, not by pid. `flatpak kill INSTANCE` takes a moment; killing the shell that ran
  `flatpak run` leaves the sandbox running. AccessKit apps answer `GetRole` but not `GetRoleName`: the names come
  from `atspi_roles.rs`, generated by `scripts/gen-atspi-roles.sh`. The gated test
  `a_flatpak_windows_controls_are_read_with_their_roles` needs `MC_FLATPAK_TREE_APP` (an installed app id and its
  arguments) as well as `MC_GNOME_GUI_TESTS=1`.
- **AT-SPI positions on Wayland** are relative to the window. Count from the client rectangle
  (`frame_rect_to_client_rect`) when the shell draws the title bar (`decorated`, Xwayland apps), else from the frame:
  for an app that draws its own frame the client rectangle includes its invisible shadow border. GTK 4 (4.24 and its
  main branch) adds up each element's bounds inside its parent widget, counted from the parent's content box, so
  every container's border and padding is lost (24 pixels across in a libadwaita dialog) and no AT-SPI call gives
  the true place; it also refuses `GrabFocus`. A plain click by id on a GTK 4 element uses its `click` action, or
  Tab for a field (`atspi::click_without_pointer`); never its `activate`, which is Enter in a field.
  Chromium's accessible title leaves out the profile name and the zero-width space the shell's title has.
- **The GNOME test** drives the signed-in session, so it runs only when asked: on the Linux machine,
  `MC_GNOME_GUI_TESTS=1 cargo test -p mc-agent --test desktop_gnome` (the extension must be running, the screen
  unlocked).
- **What `exec` starts on Linux runs in a scope of its own** (`systemd-run --user --scope`, with
  `--expand-environment=no` or systemd rewrites every `$`), because systemd stops everything in a service's cgroup,
  `setsid` included, whenever the worker service stops or restarts (each install, each log-out).
- **Test polkit with `pkcheck --action-id org.freedesktop.policykit.exec --process $$`** (0 allowed, 2 asks), never
  `pkexec`: it opens a password dialog on the person's desktop.
- **X11:** a window must select ButtonPress to receive ButtonRelease (the release goes to whoever took the
  press).
- **Fonts:** embed only a static file per weight (`fc-scan` says `variable=False`); Ubuntu's R/M/B files are one
  variable font, which the simple rasteriser draws at regular weight only.
- **ETW:** read provider event layouts from the machine (`Get-WinEvent -ListProvider`) before decoding; a
  system-logger-mode session can carry manifest providers and classic kernel flags together.
- **Porting a tracer feature:** list the reference's behaviours from our source, read the platform's event layouts
  live, and an open-source tool's source for the mechanism.
