<p align="center">
  <img src="app/assets/icon.png" width="128" height="128" alt="Master Control icon: a brain drawn as a circuit board, marked MC, inside a ring of coloured arcs on a dark rounded square">
</p>

<h1 align="center">Master Control</h1>

<p align="center">
  <b>Lets an AI coding agent use a computer the way you would at its desk.</b><br>
  It sees the screen, types, clicks and runs commands on Linux, Windows and macOS machines,<br>
  and watches what a program does while it runs: the files, connections and crashes.
</p>

<p align="center">
  <img alt="Rust" src="https://img.shields.io/badge/core-Rust-b7410e?style=flat-square&logo=rust">
  <img alt="macOS · Linux · Windows" src="https://img.shields.io/badge/macOS%20%C2%B7%20Linux%20%C2%B7%20Windows-1f6feb?style=flat-square">
  <img alt="MCP · command line · HTTP" src="https://img.shields.io/badge/MCP%20%C2%B7%20CLI%20%C2%B7%20HTTP-3a3a3a?style=flat-square">
  <a href="https://github.com/dunkelherzmann/master-control/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/dunkelherzmann/master-control?style=flat-square&label=release&color=3a3a3a"></a>
  <img alt="MIT licence" src="https://img.shields.io/badge/licence-MIT-3a3a3a?style=flat-square">
</p>

<p align="center">
  <a href="https://github.com/dunkelherzmann/master-control/releases/latest"><img alt="Get the latest release" src="https://img.shields.io/badge/Get%20the%20latest%20release-1f6feb?style=for-the-badge&logo=github&logoColor=white" height="40"></a>
  <br>
  <sub>Release 0.2.3 is older than the app pictured below.</sub>
</p>

<p align="center">
  <a href="#downloads"><b>Download Master Control</b></a> ·
  <a href="https://github.com/dunkelherzmann/master-control/releases">Releases</a> ·
  <a href="AGENT-GUIDE.md">Agent guide</a> ·
  <a href="#herbs-apps">Herb's apps</a>
</p>

<br>

<p align="center">
  <img src="design/screens/master.png" alt="Master Control's window on a Mac, set up as the master: Installed, two workers named linux and windows, and three numbered steps, Start, Pair and Cleanup, above an empty Activity box" width="420">
  <br>
  <sub>The master's window, with two workers paired: Start sets up the agents, Pair shows a code for a worker, Cleanup removes it all.</sub>
</p>

<p align="center">
  <a href="#how-it-works">How it works</a> ·
  <a href="#what-an-agent-can-do-with-it">What an agent can do</a> ·
  <a href="#what-works-where">What works where</a> ·
  <a href="#downloads">Downloads</a> ·
  <a href="#setting-it-up">Set up</a> ·
  <a href="#security-notes">Security</a> ·
  <a href="#build-from-source">Build</a> ·
  <a href="#status">Status</a>
</p>

<br>

<table>
  <tr>
    <td width="25%" valign="top">
      <h3>🖥️&nbsp;&nbsp;See and use</h3>
      The screen, mouse, keyboard and clipboard of the master and every worker.
    </td>
    <td width="25%" valign="top">
      <h3>🔎&nbsp;&nbsp;Inside windows</h3>
      Buttons, fields and labels by name, pressed or filled in without moving the pointer.
    </td>
    <td width="25%" valign="top">
      <h3>🔬&nbsp;&nbsp;Observe</h3>
      What a program does while it runs, checked against rules you set.
    </td>
    <td width="25%" valign="top">
      <h3>⌨️&nbsp;&nbsp;Run things</h3>
      Commands and long jobs on any paired machine, in one call or several.
    </td>
  </tr>
</table>

<br>

## How it works

1. **Master:** the machine your agent runs on. Start installs the master program and adds it as an MCP server to
   the agents it finds.
2. **Workers:** each other machine runs the same app as a worker, paired to the master with a short code.
3. **One set of tools:** the agent reaches every machine, the master included, through the same tools, by machine
   name.
4. **A record:** every call goes into an audit log on the machine it ran on.

## What an agent can do with it

- **Run things.** Commands, long jobs you come back to, files in and out, admin rights where the machine allows it.
- **See and use the desktop.** Screenshots, the window list, mouse, keyboard and clipboard.
- **Read inside a window.** Buttons, fields and labels with their names and values, and actions on them (press,
  set a value, toggle, expand, select) that don't move the pointer or need the window in front.
- **Observe a program.** Every program it starts, every file it reads or changes, every connection it makes, and
  its crashes with a call stack. You can set rules ("it may only write here", "it must not touch that") and get a
  verdict at the end of the run.
- **Do several steps in one call**, a later step using an earlier one's answer.

The agent gets these as an MCP server, a command line (`mctl call`) and an HTTP API on each machine.
[AGENT-GUIDE.md](AGENT-GUIDE.md) is the guide agents read; `mctl guide` prints it.

## What works where

| | Linux | Windows | macOS |
|---|---|---|---|
| Commands, jobs, files | yes | yes | yes |
| Screen, pointer, keyboard, clipboard | X11, and GNOME on Wayland | yes | yes, after you allow Screen Recording and Accessibility |
| Inside a window | AT-SPI | UI Automation | Accessibility |
| Input without taking the screen | element actions | element actions | element actions, and `background` clicks and keys |
| Observation | system calls, files, network, memory (x86-64) | files, network, registry, memory (needs admin) | programs, files, ports, with less detail; more with admin rights |
| Call stacks | on every event, if asked | on every event, if asked | on crashes |

## Requirements

- Nothing to install beforehand: there are no system libraries it needs.
- Linux: an X11 session, or GNOME on Wayland, for the screen and input tools; the program tells which on its own.
  Start puts on the system whatever it lacks (the accessibility bus, sudo, gsettings) and the sudo rule for admin
  rights, asking for your password once. On GNOME under Wayland it also installs a small GNOME Shell extension,
  which starts working after the next sign-in.
- Windows: an administrator account for observation.

## Downloads

Prebuilt files are on the [Releases](https://github.com/dunkelherzmann/master-control/releases/latest) page, with
`SHA256SUMS.txt` to check them. They aren't signed or notarized; how to open each is below.

### macOS

`Master-Control-<version>-macOS.zip`. Open it and move **Master Control** to Applications. Apple hasn't notarized
it, so the first time macOS refuses to open it ("Apple could not verify…"): go to System Settings ▸ Privacy &
Security and click **Open Anyway**, or run once in Terminal:

```bash
xattr -dr com.apple.quarantine "/Applications/Master Control.app"
```

### Linux

`Master-Control-<version>-linux-x86_64.tar.gz` holds `master-control`: one static file that runs on any Linux
without installing anything, and is the window, the master and the worker in one. Unpack it and put it wherever
you like.

### Windows

`Master-Control-<version>-windows-x86_64.zip` holds `Master Control.exe`, a single file; put it wherever you like.
It isn't signed, so SmartScreen stops it once ("Windows protected your PC"): choose **More info**, then **Run
anyway**. With Smart App Control on, Windows 11 blocks every unsigned program; build it yourself there.

## Build from source

You need [Rust](https://rustup.rs) on every system. A build takes a few minutes.

```bash
git clone https://github.com/dunkelherzmann/master-control.git
cd master-control
```

**macOS** (Apple's Command Line Tools: `xcode-select --install`). This leaves `dist/Master Control.app`; drag it to
Applications. An app built on your own Mac opens without a warning.

```bash
macos/scripts/build.sh
```

**Linux** (`rustup target add x86_64-unknown-linux-musl` once). The program is
`target/x86_64-unknown-linux-musl/release/master-control`.

```bash
cargo build --release -p master-control --target x86_64-unknown-linux-musl
```

**Windows.** The program is `target/release/master-control.exe`.

```bash
cargo build --release -p master-control
```

## Setting it up

1. On the machine your agent runs on, open Master Control, choose **Master** and press **Start**. That installs the
   master program and adds it as an MCP server to the agents it finds: Claude Code, the Claude app, Codex,
   Antigravity, Gemini CLI, Cursor, Windsurf and VS Code. Quit an agent's app before you press Start, and open it
   again afterwards, or it won't see the tools.
2. On each other machine, open Master Control, choose **Worker** and press **Start**.
3. On the master press **Pair**. It shows a code; type that code into the worker. The two must be on the same
   network.

**Cleanup**, on either side, removes everything Start put there.

If you'd rather not use the window, the same steps exist as commands: `master-control master start`,
`master-control agent start`, `master-control master pair` and so on.

To check it works, ask your agent to call `machines`, or run:

```bash
~/.local/opt/master-control/mctl machines
```

## Security notes

Read these before you pair anything.

- A paired master has full use of a worker: it can run any command there, as an administrator if the machine
  allows that without a password. Pair only machines you own, on a network you trust.
- Traffic between master and worker is encrypted with a key agreed at pairing. A worker takes orders from its one
  master and nobody else.
- An agent connected to the master can do all of this too. That is the point of the tool, and it is also the risk:
  an agent that is tricked or wrong can do damage. I use it on test machines.
- Every call is written to an audit log on the machine it ran on, without file contents or typed text.
- On Windows the worker adds a firewall rule for its port. On macOS the system asks you about incoming connections
  the first time.

## Project layout

```
core/     the event store, the encrypted link, shared types
agent/    what runs on every machine: the tools, desktop control, observation
mctl/     the master: pairing, the MCP server, the command line
app/      the window, drawn by the program itself (no GUI toolkit)
macos/    the Mac app bundle
scripts/  version, checks on all three systems, install, release
design/   icon and screens
```

[SPECIFICATION.md](SPECIFICATION.md) is the full specification. [CLAUDE.md](CLAUDE.md) holds the notes for agents working on the
code, including the traps I fell into.

## Building and testing

```bash
cargo test --workspace
```

`scripts/check.sh` runs the tests and lints on a Mac, a Linux and a Windows machine, reaching the other two through
Master Control itself as `linux` and `windows`. If yours have other names, copy `scripts/hosts.env.example` to
`scripts/hosts.env` and put them in it. The GUI tests open
real windows and send real input, so run them on machines nobody is working on.

## Versioning

The `VERSION` file holds the major and minor number. The patch number is the count of commits since that file
last changed, so every build has its own version without anyone typing one. The About screen and `status` show it.

## Status

> [!IMPORTANT]
> - **Works today:** commands, jobs and files, the screen and input, the inside of windows and observation on Linux,
>   Windows and macOS, through MCP, `mctl call` and HTTP; I use it daily on my own machines.
> - **Partly there:** Linux screen and input need X11 or GNOME on Wayland; observation on macOS has less detail;
>   accessibility is tried with GTK 4 apps on Linux and classic Win32 controls on Windows.
> - **Not yet:** closing windows, installing and stopping apps and recording the screen; other Wayland desktops;
>   the window drawn with egui.

Master Control is a tool I made for my own testing and share so others can use it. It is provided as is: no support
is promised or given. What has been reported and what's done is tracked in the open: [bugs.md](bugs.md) and
[enhancements.md](enhancements.md).

---

## Herb's apps

Apps by dunkelherzmann, each for macOS, Linux and Windows unless it says otherwise.

| &nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp; | App | What it's for | Status |
|:-:|---|---|---|
| <img src="app/assets/icon.png" alt="" width="40" height="40"> | **Master Control** | Lets AI coding agents see and drive a computer, and watch what an app does | [Available](https://github.com/dunkelherzmann/master-control/releases/latest) |
| <img src="https://raw.githubusercontent.com/dunkelherzmann/herbs-download-manager/main/app/assets/icon-128.png" alt="" width="40" height="40"> | **[Herb's Download Manager](https://github.com/dunkelherzmann/herbs-download-manager)** | Downloads over many connections and mirrors, with an Android app | [Available](https://github.com/dunkelherzmann/herbs-download-manager/releases/latest) |
| <img src="https://raw.githubusercontent.com/dunkelherzmann/herbs-terminal/main/app/assets/icon-256.png" alt="" width="40" height="40"> | **[Herb's Terminal](https://github.com/dunkelherzmann/herbs-terminal)** | A terminal for administrators: every tab pairs a shell with a file explorer that follows it over SSH | [Available](https://github.com/dunkelherzmann/herbs-terminal/releases/latest) |
| <img src="https://raw.githubusercontent.com/dunkelherzmann/ptz-control/main/linux/res/icons/128.png" alt="" width="40" height="40"> | **[PTZ Control](https://github.com/dunkelherzmann/ptz-control)** | Reads and sets pan, tilt and zoom on ONVIF and Axis cameras | [Available](https://github.com/dunkelherzmann/ptz-control/releases/latest) |
| <img src="https://raw.githubusercontent.com/dunkelherzmann/herbs-contacts-optimizer/main/app/assets/icon-256.png" alt="" width="40" height="40"> | **[Herb's Contacts Optimizer](https://github.com/dunkelherzmann/herbs-contacts-optimizer)** | Cleans up address books: duplicates, merges, repairs and country codes | [Available](https://github.com/dunkelherzmann/herbs-contacts-optimizer/releases/latest) |
| <img src="https://raw.githubusercontent.com/dunkelherzmann/gallery-syncer/main/app/assets/icon-256.png" alt="" width="40" height="40"> | **[Gallery Syncer](https://github.com/dunkelherzmann/gallery-syncer)** | Moves photos and videos, with their metadata, between a folder, Immich, iCloud Photos, Google Photos and Google Drive | [Available](https://github.com/dunkelherzmann/gallery-syncer/releases/latest) |
| <img src="https://raw.githubusercontent.com/dunkelherzmann/remixer/main/icon/preview/icon-192.png" alt="" width="40" height="40"> | **[Herb's Remixer](https://github.com/dunkelherzmann/remixer)** | Splits, identifies and tags music (Android) | Early&nbsp;work |

## Credits

Written in Rust. The window draws itself with the Noto Sans font (SIL OFL 1.1); every library it carries, with its
licence, is listed in [NOTICES](NOTICES).

MIT licence: use it, change it, share it, for personal or commercial work; keep the copyright and licence notice
with any copy. See [LICENSE](LICENSE). Copyright © 2026 Herbert Cisneros, developed with AI coding assistance.
By dunkelherzmann (github.com/dunkelherzmann).

<p align="center">
  <img src="app/assets/icon.png" alt="" width="28"><br>
  <sub>Master Control, one of Herb's apps.</sub>
</p>
