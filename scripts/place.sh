#!/bin/sh
# Builds the current commit and puts it everywhere Master Control is installed, then proves each copy is the new one
# by asking it for its version:
#   the Mac      the master (~/.local/opt/master-control/mctl) and /Applications/Master Control.app
#   Linux        the worker (service master-control) and the app on the desktop: the same static program
#   Windows      the worker (task "Master Control") and the app on the desktop
#
#   scripts/place.sh              all three
#   scripts/place.sh mac linux    only those
#   scripts/place.sh --back       puts back, on all three (or those named), what the last install replaced
#   scripts/place.sh --drill M    stops the worker on linux or windows with a replacement that hangs, as a bad build
#                                 would, and proves it comes back by itself
#
# On each machine, in this order: build, check the built program's version, keep the installed programs, replace the
# worker, and only once it has answered, the app. A build that fails, or a machine that doesn't answer, changes nothing.
#   - What is kept is never the version being placed, so a second run can't lose the way back.
#   - A worker's replacement runs outside the worker (its own systemd unit, its own scheduled task): mc-exec talks
#     through that very worker. It puts the kept worker back by itself after three minutes unless `confirmed` is
#     written, through the new worker, once it answers with the new version. It is only started when the worker
#     doesn't already have that version, so an old answer can't be taken for the new one's.
#   - The window's check and the copy of the app are one command: a window opened meanwhile is never replaced.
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
MASTER="$HOME/.local/opt/master-control/mctl"
APP="/Applications/Master Control.app"
KEPT="$HOME/.local/opt/master-control/previous"
VERSION="$(scripts/version.sh)"
COMMIT="$(git rev-parse --short HEAD)"
DIR="mc-place-$COMMIT"
TAR="$(mktemp -t mc-place)"
trap 'rm -f "$TAR"' EXIT
[ "$#" -gt 0 ] || { [ "$MODE" = drill ] && { echo "place.sh: name the machines to drill (linux, windows)" >&2; exit 2; }; set -- mac linux windows; }
for machine in "$@"; do
    case "$machine" in mac | linux | windows) ;; *) echo "place.sh: no machine called $machine (mac, linux, windows)" >&2; exit 2 ;; esac
done

die() { echo "place.sh: $*" >&2; exit 1; }
on() { # machine command: run there, its output without carriage returns, its exit code kept
    if [ "$1" = linux ]; then mc-exec "$LINUX_HOST" --timeout 1800 "$2" >"$TAR.out"; else mc-exec "$WINDOWS_HOST" --timeout 1800 "$2" >"$TAR.out"; fi || { code=$?; tr -d '\r' <"$TAR.out"; rm -f "$TAR.out"; return $code; }
    tr -d '\r' <"$TAR.out"; rm -f "$TAR.out"
}
running() { # machine: the version its worker answers with; empty when it doesn't
    "$MASTER" call "$1" status 2>/dev/null | sed -n 's/.*"version":"\([^"]*\)".*/\1/p' || true
}
kept() { # machine: the version of the worker kept there; empty when none is
    case "$1" in
    linux) on linux '[ ! -x ~/.cache/mc-previous/mc-agent ] || ~/.cache/mc-previous/mc-agent --version' | cut -d' ' -f2 ;;
    windows) on windows 'if exist "%LOCALAPPDATA%\mc-previous\mc-agent.exe" "%LOCALAPPDATA%\mc-previous\mc-agent.exe" --version' | cut -d' ' -f2 ;;
    esac
}
# Keeps a worker's installed programs in a folder of their own, all or nothing.
keep() { # machine folder
    if [ "$1" = linux ]; then
        on linux "set -e; n=~/.cache/$2.new; rm -rf \$n; mkdir -p \$n; cp -p ~/.local/bin/mc-agent ~/Desktop/master-control \$n/; rm -rf ~/.cache/$2; mv \$n ~/.cache/$2"
    else
        on windows "(if exist \"%LOCALAPPDATA%\\$2.new\" rmdir /s /q \"%LOCALAPPDATA%\\$2.new\") & mkdir \"%LOCALAPPDATA%\\$2.new\" && copy /y \"%LOCALAPPDATA%\\Programs\\Master Control\\mc-agent.exe\" \"%LOCALAPPDATA%\\$2.new\\\" >nul && copy /y \"%USERPROFILE%\\Desktop\\Master Control.exe\" \"%LOCALAPPDATA%\\$2.new\\\" >nul && (if exist \"%LOCALAPPDATA%\\$2\" rmdir /s /q \"%LOCALAPPDATA%\\$2\") && move \"%LOCALAPPDATA%\\$2.new\" \"%LOCALAPPDATA%\\$2\" >nul"
    fi >/dev/null || die "the old programs on $1 couldn't be kept; nothing was replaced"
}
# Starts a command that replaces the worker, outside it and beside the three minutes' wait, so one that hangs is undone
# too. The worker kept in the folder is put back unless `confirmed` appears in it.
swap() { # machine folder command
    if [ "$1" = linux ]; then
        on linux "rm -f ~/.cache/$2/confirmed; systemd-run --user --collect --quiet --expand-environment=no --unit=mc-place-$(date +%s) sh -c '($3) & n=0; while [ \$n -lt 36 ]; do [ -e \$HOME/.cache/$2/confirmed ] && exit 0; n=\$((n + 1)); sleep 5; done; \$HOME/.cache/$2/mc-agent start --name linux'"
    else
        { printf '@echo off\r\nstart "" /b cmd /c "%s" >"%%TEMP%%\\mc-place.log" 2>&1\r\n' "$3"
          printf 'for /l %%%%i in (1,1,36) do (\r\nif exist "%%LOCALAPPDATA%%\\%s\\confirmed" goto done\r\nping -n 6 127.0.0.1 >nul\r\n)\r\n' "$2"
          printf '"%%LOCALAPPDATA%%\\%s\\mc-agent.exe" start --name windows --any-network >>"%%TEMP%%\\mc-place-back.log" 2>&1\r\n' "$2"
          printf ':done\r\nschtasks /Delete /TN mc-place /F >nul 2>&1\r\n(goto) 2>nul & del "%%~f0"\r\n'; } >"$TAR"
        wtemp="$(on windows 'echo %TEMP%')"
        [ -n "$wtemp" ] || die "windows didn't answer"
        mc-exec "$WINDOWS_HOST" --put "$TAR" "$wtemp\\mc-place.cmd"
        on windows "del /q \"%LOCALAPPDATA%\\$2\\confirmed\" 2>nul & schtasks /Create /TN mc-place /TR \"%TEMP%\\mc-place.cmd\" /SC ONCE /ST 00:00 /RL HIGHEST /F >nul 2>&1 && schtasks /Run /TN mc-place >nul"
    fi || die "the replacement on $1 couldn't be started; nothing was replaced"
}
# Waits for the worker to answer with a version, at most two minutes, and says so through it: that stops it being put back.
settled() { # machine folder version
    tries=0
    while [ "$tries" -lt 40 ] && [ "$(running "$1")" != "$3" ]; do tries=$((tries + 1)); sleep 3; done
    if [ "$(running "$1")" = "$3" ] && { if [ "$1" = linux ]; then on linux "touch ~/.cache/$2/confirmed"; else on windows "echo yes>\"%LOCALAPPDATA%\\$2\\confirmed\""; fi; }; then
        echo "  $1's worker: $3"
        return 0
    fi
    echo "place.sh: the worker on $1 didn't come back as $3; it is being put back as it was" >&2
    tries=0
    while [ "$tries" -lt 60 ]; do
        sleep 5
        now="$(running "$1")"
        [ -n "$now" ] && [ "$now" != "$3" ] && die "$1 is on $now again; its app wasn't touched"
        tries=$((tries + 1))
    done
    die "$1 still doesn't answer, or answers as $3 without taking commands"
}
# The window's check and the copy, one command: prints `open` and changes nothing when the window is open.
app_there() { # machine source
    if [ "$1" = linux ]; then
        on linux "set -e; if pgrep -f '[D]esktop/master-control\$' >/dev/null; then echo open; else cp -p $2 ~/Desktop/master-control.new; mv -f ~/Desktop/master-control.new ~/Desktop/master-control; ~/Desktop/master-control --version; fi"
    else
        on windows "tasklist /FI \"IMAGENAME eq Master Control.exe\" /NH | find \"Master Control.exe\" >nul && echo open || (copy /y \"$2\" \"%USERPROFILE%\\Desktop\\Master Control.exe\" >nul && \"%USERPROFILE%\\Desktop\\Master Control.exe\" --version)"
    fi
}
app_put() { # machine source version
    said="$(app_there "$1" "$2" | head -1)" || said=""
    [ "$said" = open ] && die "Master Control's window is open on $1: its worker is $3, its app wasn't replaced. Close it and run this again"
    [ "${said#* }" = "$3" ] || die "$1's app says \"$said\", not $3"
    echo "  $1's app: $3"
}
mac_app() { # source: the window's check and the copy together
    if pgrep -f "^$APP/Contents/MacOS/master-control$" >/dev/null; then die "Master Control's window is open on the Mac: not replaced"; else rsync -a --delete "$1/" "$APP/"; fi
    codesign -v "$APP"
}
number() { "$@" --version | cut -d' ' -f2; }

case "$MODE" in
drill)
    for machine in "$@"; do
        [ "$machine" != mac ] || die "a drill is for linux or windows"
        before="$(running "$machine")"
        [ -n "$before" ] || die "$machine doesn't answer"
        keep "$machine" mc-drill
        if [ "$machine" = linux ]; then swap linux mc-drill 'systemctl --user stop master-control; sleep 900'
        else swap windows mc-drill 'schtasks /End /TN "Master Control" & taskkill /F /IM mc-agent.exe & ping -n 200 127.0.0.1'; fi
        sleep 20
        [ -z "$(running "$machine")" ] || die "the worker on $machine wasn't stopped: the drill proves nothing"
        echo "  $machine: stopped by a replacement that hangs; waiting for it to come back by itself"
        tries=0
        while [ "$tries" -lt 60 ] && [ "$(running "$machine")" != "$before" ]; do tries=$((tries + 1)); sleep 5; done
        [ "$(running "$machine")" = "$before" ] || die "$machine didn't come back"
        echo "  $machine: back on $before"
        if [ "$machine" = linux ]; then on linux 'rm -rf ~/.cache/mc-drill'; else on windows 'rmdir /s /q "%LOCALAPPDATA%\mc-drill"'; fi
    done
    exit
    ;;
back)
    for machine in "$@"; do
        if [ "$machine" = mac ]; then
            [ -x "$KEPT/mctl" ] && [ -d "$KEPT/Master Control.app" ] || die "nothing is kept on the Mac"
            mac_app "$KEPT/Master Control.app"
            cp -p "$KEPT/mctl" "$MASTER.new" && mv -f "$MASTER.new" "$MASTER"
            echo "  mac: master $(number "$MASTER"), app $(number "$APP/Contents/MacOS/master-control")"
            continue
        fi
        old="$(kept "$machine")"
        [ -n "$old" ] || die "nothing is kept on $machine"
        if [ "$(running "$machine")" = "$old" ]; then
            echo "  $machine's worker: $old already"
        elif [ "$machine" = linux ]; then
            swap linux mc-previous '$HOME/.cache/mc-previous/mc-agent start --name linux'
            settled linux mc-previous "$old"
        else
            swap windows mc-previous '"%LOCALAPPDATA%\mc-previous\mc-agent.exe" start --name windows --any-network'
            settled windows mc-previous "$old"
        fi
        if [ "$machine" = linux ]; then app_put linux '~/.cache/mc-previous/master-control' "$old"; else app_put windows '%LOCALAPPDATA%\mc-previous\Master Control.exe' "$old"; fi
    done
    exit
    ;;
esac

[ -z "$(git status --porcelain)" ] || { echo "place.sh: there are uncommitted changes; commit first (the other machines get the last commit)" >&2; exit 2; }
echo "placing $VERSION ($COMMIT)"
for machine in "$@"; do
    case "$machine" in
    mac)
        cargo build --quiet --release -p mctl
        macos/scripts/build.sh >/dev/null
        BUILT="$ROOT/dist/Master Control.app"
        [ "$(number target/release/mctl)" = "$VERSION" ] && [ "$(number "$BUILT/Contents/MacOS/master-control")" = "$VERSION" ] || die "the Mac's build doesn't say it's $VERSION"
        if [ "$(number "$MASTER")" != "$VERSION" ] && [ "$(number "$APP/Contents/MacOS/master-control")" != "$VERSION" ]; then
            rm -rf "$KEPT.new" && mkdir -p "$KEPT.new" && cp -p "$MASTER" "$KEPT.new/mctl" && ditto "$APP" "$KEPT.new/Master Control.app" && rm -rf "$KEPT" && mv "$KEPT.new" "$KEPT"
        fi
        mac_app "$BUILT"
        # A new file moved into place: copying over the old one leaves a signature macOS then kills it for.
        cp target/release/mctl "$MASTER.new" && mv -f "$MASTER.new" "$MASTER"
        [ "$(number "$MASTER")" = "$VERSION" ] && [ "$(number "$APP/Contents/MacOS/master-control")" = "$VERSION" ] || die "the Mac's copies don't say they're $VERSION"
        echo "  the Mac's master and app: $VERSION"
        ;;
    linux)
        git archive HEAD >"$TAR"
        mc-exec "$LINUX_HOST" --put "$TAR" "/tmp/$DIR.tar"
        NEW='$HOME/.cache/mc-check-target/x86_64-unknown-linux-musl/release/master-control'
        on linux "rm -rf /tmp/$DIR; mkdir -p /tmp/$DIR && tar -m -x -C /tmp/$DIR -f /tmp/$DIR.tar && rm -f /tmp/$DIR.tar && cd /tmp/$DIR && PATH=\$HOME/.cargo/bin:\$PATH CARGO_TARGET_DIR=\$HOME/.cache/mc-check-target MC_VERSION=$VERSION cargo build --quiet --release -p master-control --target x86_64-unknown-linux-musl 2>&1; code=\$?; cd /; rm -rf /tmp/$DIR; exit \$code" || die "the build on linux failed; nothing was replaced"
        [ "$(on linux "$NEW --version" | cut -d' ' -f2)" = "$VERSION" ] || die "linux's build doesn't say it's $VERSION; nothing was replaced"
        now="$(running linux)"
        [ -n "$now" ] || die "linux doesn't answer; nothing was replaced"
        if [ "$now" = "$VERSION" ]; then
            echo "  linux's worker: $VERSION already"
        else
            keep linux mc-previous
            swap linux mc-previous "$NEW agent start --name linux"
            settled linux mc-previous "$VERSION"
        fi
        app_put linux "$NEW" "$VERSION"
        ;;
    windows)
        wtemp="$(on windows 'echo %TEMP%')"
        [ -n "$wtemp" ] || die "windows didn't answer; nothing was replaced"
        git archive HEAD >"$TAR"
        mc-exec "$WINDOWS_HOST" --put "$TAR" "$wtemp\\$DIR.tar"
        # Each program by name: with --bin for one, cargo builds only that one.
        built=0
        on windows "(if exist %TEMP%\\$DIR rmdir /s /q %TEMP%\\$DIR) & mkdir %TEMP%\\$DIR && tar -m -x -C %TEMP%\\$DIR -f %TEMP%\\$DIR.tar && del /q %TEMP%\\$DIR.tar && cd /d %TEMP%\\$DIR && set CARGO_TARGET_DIR=%LOCALAPPDATA%\\mc-check-target&& set MC_VERSION=$VERSION&& cargo build --quiet --release -p mc-agent --bin mc-agent 2>&1 && cargo build --quiet --release -p master-control 2>&1" || built=$?
        on windows "cd /d %TEMP% & rmdir /s /q %TEMP%\\$DIR" || true
        [ "$built" = 0 ] || die "the build on windows failed; nothing was replaced"
        for program in mc-agent master-control; do
            [ "$(on windows "\"%LOCALAPPDATA%\\mc-check-target\\release\\$program.exe\" --version" | cut -d' ' -f2)" = "$VERSION" ] || die "windows' $program doesn't say it's $VERSION; nothing was replaced"
        done
        now="$(running windows)"
        [ -n "$now" ] || die "windows doesn't answer; nothing was replaced"
        if [ "$now" = "$VERSION" ]; then
            echo "  windows' worker: $VERSION already"
        else
            keep windows mc-previous
            swap windows mc-previous '"%LOCALAPPDATA%\mc-check-target\release\mc-agent.exe" start --name windows --any-network'
            settled windows mc-previous "$VERSION"
        fi
        app_put windows '%LOCALAPPDATA%\mc-check-target\release\master-control.exe' "$VERSION"
        ;;
    esac
done
echo "placed $VERSION on: $*"
