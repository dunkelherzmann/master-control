#!/bin/sh
# Builds the current commit and puts it everywhere Master Control is installed, then proves each copy is the new
# one by asking it for its version:
#   the Mac      the master (~/.local/opt/master-control/mctl) and /Applications/Master Control.app
#   Linux        the app on the desktop: one static program that is also the worker (service master-control)
#   Windows      the worker (task "Master Control") and the app on the desktop
#
#   scripts/place.sh              all three
#   scripts/place.sh mac linux    only those
#   scripts/place.sh --back       puts back, on all three (or those named), the programs the last run replaced
#   scripts/place.sh --drill      on the workers named: stops the worker as a bad build would, and proves it comes back
#
# The commit's files are sent through Master Control (mc-exec) and built there with the version worked out here. The
# worker is replaced last by the new program's own `start`, which keeps its pairing. That restarts the very worker
# mc-exec talks through, so `start` runs outside it (its own systemd unit on Linux, a scheduled task of its own on
# Windows) and the new worker is waited for and asked for its version. What is replaced is kept first. The unit and
# the task put the old worker back by themselves unless the master confirms, through the new worker, that it answers:
# a build that doesn't start never leaves a machine out of reach. Stops at the first step that fails.
set -eu
MODE=place
case "${1:-}" in --back | --drill) MODE="${1#--}"; shift ;; esac
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PATH="$ROOT/scripts:$PATH"  # mc-exec: the copy in this repository, so nothing beyond mctl is needed
cd "$ROOT"
# The other two machines, by their Master Control names (`mctl machines`): linux and windows, or others put in
# scripts/hosts.env (not kept with the project) or the environment. See scripts/hosts.env.example.
[ -f "$ROOT/scripts/hosts.env" ] && . "$ROOT/scripts/hosts.env"
LINUX_HOST="${MC_LINUX_HOST:-linux}"
WINDOWS_HOST="${MC_WINDOWS_HOST:-windows}"
if [ "$MODE" = place ] && [ -n "$(git status --porcelain)" ]; then
    echo "place.sh: there are uncommitted changes; commit first (the other machines get the last commit)" >&2
    exit 2
fi
VERSION="$(scripts/version.sh)"
COMMIT="$(git rev-parse --short HEAD)"
DIR="mc-place-$COMMIT"
MASTER="$HOME/.local/opt/master-control/mctl"
TAR="$(mktemp -t mc-place)"
trap 'rm -f "$TAR"' EXIT
PREVIOUS="$HOME/.local/opt/master-control/previous"
[ "$MODE" = place ] && echo "placing $VERSION ($COMMIT)"

# Fails unless the text given is exactly the version being placed.
same() { # what, what it said
    if [ "$2" != "$VERSION" ]; then
        echo "place.sh: $1 says \"$2\", not $VERSION" >&2
        exit 1
    fi
    echo "  $1: $2"
}

# Waits up to two minutes for the worker on that machine to answer with the version being placed.
restarted() { # machine
    for _ in $(seq 60); do
        [ "$("$MASTER" call "$1" status 2>/dev/null | sed -n 's/.*"version":"\([^"]*\)".*/\1/p')" = "$VERSION" ] && return 0
        sleep 2
    done
    echo "place.sh: the worker on $1 didn't come back as $VERSION; the old one is being put back" >&2
    for _ in $(seq 60); do
        back="$("$MASTER" call "$1" status 2>/dev/null | sed -n 's/.*"version":"\([^"]*\)".*/\1/p')" || back=""
        [ -n "$back" ] && [ "$back" != "$VERSION" ] && { echo "place.sh: $1 is on $back again" >&2; exit 1; }
        sleep 5
    done
    echo "place.sh: $1 doesn't answer at all" >&2
    exit 1
}

# Keeps a worker's program (and the desktop's), so it can be put back.
keep() { # machine
    case "$1" in
    linux) mc-exec "$LINUX_HOST" 'set -e; mkdir -p ~/.cache/mc-previous; cp -p ~/.local/bin/mc-agent ~/.cache/mc-previous/mc-agent; cp -p ~/Desktop/master-control ~/.cache/mc-previous/master-control' ;;
    windows) mc-exec "$WINDOWS_HOST" '(if not exist "%LOCALAPPDATA%\mc-previous" mkdir "%LOCALAPPDATA%\mc-previous") & copy /y "%LOCALAPPDATA%\Programs\Master Control\mc-agent.exe" "%LOCALAPPDATA%\mc-previous\mc-agent.exe" >nul && copy /y "%USERPROFILE%\Desktop\Master Control.exe" "%LOCALAPPDATA%\mc-previous\Master Control.exe" >nul' ;;
    esac
}

# Runs a command that replaces the worker, outside the worker (a unit of its own, a scheduled task of its own), and
# puts the kept worker back after two and a half minutes unless `confirmed` was said.
swap_linux() { # command
    mc-exec "$LINUX_HOST" "rm -f ~/.cache/mc-previous/confirmed; systemd-run --user --collect --quiet --expand-environment=no --unit=mc-place-$(date +%s) sh -c '$1; n=0; while [ \$n -lt 30 ]; do [ -e \$HOME/.cache/mc-previous/confirmed ] && exit 0; n=\$((n + 1)); sleep 5; done; exec \$HOME/.cache/mc-previous/mc-agent start --name linux'"
}
swap_windows() { # command
    { printf '@echo off\r\n%s >"%%TEMP%%\\mc-place.log" 2>&1\r\n' "$1"
      printf 'for /l %%%%i in (1,1,30) do (\r\nif exist "%%LOCALAPPDATA%%\\mc-previous\\confirmed" goto done\r\nping -n 6 127.0.0.1 >nul\r\n)\r\n'
      printf '"%%LOCALAPPDATA%%\\mc-previous\\mc-agent.exe" start --name windows --any-network >>"%%TEMP%%\\mc-place.log" 2>&1\r\n'
      printf ':done\r\nschtasks /Delete /TN mc-place /F >nul 2>&1\r\n(goto) 2>nul & del "%%~f0"\r\n'; } >"$TAR"
    wtemp="$(mc-exec "$WINDOWS_HOST" "echo %TEMP%" | tr -d '\r\n')"
    [ -n "$wtemp" ] || { echo "place.sh: $WINDOWS_HOST didn't answer" >&2; exit 1; }
    mc-exec "$WINDOWS_HOST" --put "$TAR" "$wtemp\\mc-place.cmd"
    mc-exec "$WINDOWS_HOST" "del /q \"%LOCALAPPDATA%\\mc-previous\\confirmed\" 2>nul & schtasks /Create /TN mc-place /TR \"%TEMP%\\mc-place.cmd\" /SC ONCE /ST 00:00 /RL HIGHEST /F >nul 2>&1 && schtasks /Run /TN mc-place >nul"
}
# Said through the new worker itself, which proves that commands reach it.
confirmed() { # machine
    case "$1" in
    linux) mc-exec "$LINUX_HOST" 'touch ~/.cache/mc-previous/confirmed' ;;
    windows) mc-exec "$WINDOWS_HOST" 'echo yes>"%LOCALAPPDATA%\mc-previous\confirmed"' ;;
    esac
}
version_of() { "$MASTER" call "$1" status 2>/dev/null | sed -n 's/.*"version":"\([^"]*\)".*/\1/p'; }

# The window is never replaced while it's open. The workers are: their own `start` hands over to the new program.
# A machine that doesn't say its window is closed counts as open.
window() { # machine
    case "$1" in
    mac) if pgrep -f "^/Applications/Master Control.app/Contents/MacOS/master-control$" >/dev/null; then echo open; else echo closed; fi ;;
    linux) mc-exec "$LINUX_HOST" "if pgrep -f '[D]esktop/master-control\$' >/dev/null; then echo open; else echo closed; fi" ;;
    windows) mc-exec "$WINDOWS_HOST" 'tasklist /FI "IMAGENAME eq Master Control.exe" /NH | find "Master Control.exe" >nul && echo open || echo closed' | tr -d '\r ' ;;
    esac
}
closed() { # machine
    if [ "$(window "$1")" != closed ]; then
        echo "place.sh: Master Control's window is open on $1, or it doesn't answer: not replaced there" >&2
        exit 1
    fi
}

if [ "$MODE" = drill ]; then
    for machine in "$@"; do
        before="$(version_of "$machine")"
        [ -n "$before" ] || { echo "place.sh: $machine doesn't answer" >&2; exit 1; }
        keep "$machine"
        case "$machine" in
        linux) swap_linux 'systemctl --user stop master-control' ;;
        windows) swap_windows 'schtasks /End /TN "Master Control" & taskkill /F /IM mc-agent.exe' ;;
        *) echo "place.sh: a drill is for linux or windows" >&2; exit 2 ;;
        esac
        sleep 20
        [ -z "$(version_of "$machine")" ] || { echo "place.sh: the worker on $machine wasn't stopped: the drill proves nothing" >&2; exit 1; }
        echo "  $machine: stopped, waiting for it to come back by itself"
        for _ in $(seq 60); do
            sleep 5
            [ "$(version_of "$machine")" = "$before" ] && break
        done
        [ "$(version_of "$machine")" = "$before" ] || { echo "place.sh: $machine didn't come back" >&2; exit 1; }
        echo "  $machine: back on $before"
    done
    exit
fi

for machine in ${*:-mac linux windows}; do
    closed "$machine"
done

if [ "$MODE" = back ]; then
    for machine in ${*:-mac linux windows}; do
        case "$machine" in
        mac)
            [ -f "$PREVIOUS/mctl" ] || { echo "place.sh: nothing is kept on the Mac" >&2; exit 1; }
            cp -p "$PREVIOUS/mctl" "$MASTER.new" && mv -f "$MASTER.new" "$MASTER"
            rsync -a --delete "$PREVIOUS/Master Control.app/" "/Applications/Master Control.app/"
            echo "  mac: $("$MASTER" --version)"
            ;;
        linux)
            swap_linux '$HOME/.cache/mc-previous/mc-agent start --name linux'
            mc-exec "$LINUX_HOST" 'cp -p ~/.cache/mc-previous/master-control ~/Desktop/master-control.new && mv -f ~/Desktop/master-control.new ~/Desktop/master-control' || true
            ;;
        windows)
            mc-exec "$WINDOWS_HOST" 'copy /y "%LOCALAPPDATA%\mc-previous\Master Control.exe" "%USERPROFILE%\Desktop\Master Control.exe" >nul'
            swap_windows '"%LOCALAPPDATA%\mc-previous\mc-agent.exe" start --name windows --any-network'
            ;;
        esac
    done
    sleep 20
    for machine in ${*:-mac linux windows}; do
        [ "$machine" = mac ] || { confirmed "$machine"; echo "  $machine: $(version_of "$machine")"; }
    done
    exit
fi


for machine in ${*:-mac linux windows}; do
    case "$machine" in
    mac)
        cargo build --release -p mctl 2>&1 | tail -1
        closed mac
        mkdir -p "$PREVIOUS"
        cp -p "$MASTER" "$PREVIOUS/mctl"
        rsync -a --delete "/Applications/Master Control.app/" "$PREVIOUS/Master Control.app/"
        # A new file moved into place: copying over the old one leaves a signature macOS then kills it for.
        cp target/release/mctl "$MASTER.new" && mv -f "$MASTER.new" "$MASTER"
        macos/scripts/build.sh >/dev/null
        rsync -a --delete "dist/Master Control.app/" "/Applications/Master Control.app/"
        codesign -v "/Applications/Master Control.app"
        same "the Mac's master" "$("$MASTER" --version | cut -d' ' -f2)"
        same "the Mac's app" "$("/Applications/Master Control.app/Contents/MacOS/master-control" --version | cut -d' ' -f2)"
        ;;
    linux)
        git archive HEAD >"$TAR"
        mc-exec "$LINUX_HOST" --put "$TAR" "/tmp/$DIR.tar"
        mc-exec "$LINUX_HOST" --timeout 1800 "set -e; rm -rf /tmp/$DIR; mkdir -p /tmp/$DIR; tar -m -x -C /tmp/$DIR -f /tmp/$DIR.tar; rm -f /tmp/$DIR.tar; cd /tmp/$DIR
            export PATH=\$HOME/.cargo/bin:\$PATH CARGO_TARGET_DIR=\$HOME/.cache/mc-check-target MC_VERSION=$VERSION
            cargo build --release -p master-control --target x86_64-unknown-linux-musl 2>&1 | tail -1
            mkdir -p ~/.cache/mc-previous; cp -p ~/.local/bin/mc-agent ~/.cache/mc-previous/mc-agent; cp -p ~/Desktop/master-control ~/.cache/mc-previous/master-control
            if pgrep -f '[D]esktop/master-control\$' >/dev/null; then echo 'the window is open' >&2; exit 1; fi
            cp \$CARGO_TARGET_DIR/x86_64-unknown-linux-musl/release/master-control ~/Desktop/master-control.new
            mv -f ~/Desktop/master-control.new ~/Desktop/master-control
            cd /; rm -rf /tmp/$DIR"
        same "Linux's app" "$(mc-exec "$LINUX_HOST" '~/Desktop/master-control --version' | cut -d' ' -f2)"
        swap_linux '$HOME/Desktop/master-control agent start --name linux'
        restarted "$LINUX_HOST"
        confirmed linux
        ;;
    windows)
        WTEMP="$(mc-exec "$WINDOWS_HOST" "echo %TEMP%" | tr -d '\r\n')"
        [ -n "$WTEMP" ] || { echo "place.sh: $WINDOWS_HOST didn't answer" >&2; exit 1; }
        git archive HEAD >"$TAR"
        mc-exec "$WINDOWS_HOST" --put "$TAR" "$WTEMP\\$DIR.tar"
        mc-exec "$WINDOWS_HOST" "(if exist %TEMP%\\$DIR rmdir /s /q %TEMP%\\$DIR) & mkdir %TEMP%\\$DIR && tar -m -x -C %TEMP%\\$DIR -f %TEMP%\\$DIR.tar && del /q %TEMP%\\$DIR.tar"
        # Each program by name: with --bin for one, cargo builds only that one.
        mc-exec "$WINDOWS_HOST" --timeout 1800 "cd /d %TEMP%\\$DIR && set CARGO_TARGET_DIR=%LOCALAPPDATA%\\mc-check-target&& set MC_VERSION=$VERSION&& cargo build --release -p mc-agent --bin mc-agent 2>&1 && cargo build --release -p master-control 2>&1" | tr -d '\r' | grep -E "Finished|^error" || true
        same "Windows' new worker program" "$(mc-exec "$WINDOWS_HOST" '%LOCALAPPDATA%\mc-check-target\release\mc-agent.exe --version' | tr -d '\r' | cut -d' ' -f2)"
        keep windows
        closed windows
        same "Windows' app" "$(mc-exec "$WINDOWS_HOST" 'copy /y "%LOCALAPPDATA%\mc-check-target\release\master-control.exe" "%USERPROFILE%\Desktop\Master Control.exe" >nul & "%USERPROFILE%\Desktop\Master Control.exe" --version & cd /d %TEMP% & rmdir /s /q %TEMP%\'"$DIR" | tr -d '\r' | head -1 | cut -d' ' -f2)"
        swap_windows '"%LOCALAPPDATA%\mc-check-target\release\mc-agent.exe" start --name windows --any-network'
        restarted "$WINDOWS_HOST"
        confirmed windows
        ;;
    *)
        echo "place.sh: no machine called $machine (mac, linux, windows)" >&2
        exit 2
        ;;
    esac
done

# The running workers and the master, asked through the master itself.
for machine in ${*:-mac linux windows}; do
    name="$machine"
    [ "$machine" = mac ] && name=master
    same "$name, running" "$("$MASTER" call "$name" status | sed -n 's/.*"version":"\([^"]*\)".*/\1/p')"
done
echo "placed $VERSION on: ${*:-mac linux windows}"
