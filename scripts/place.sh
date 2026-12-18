#!/bin/sh
# Builds the commit of origin/main, checked out here, and puts it everywhere Master Control is installed, then proves each copy is the new one
# by asking it for its version:
#   the Mac      the master (~/.local/opt/master-control/lib/mctl, behind its launcher mctl) and /Applications/Master Control.app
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
#   - What is kept is never the version being placed, so a second run can't lose the way back: the worker, the master
#     and the app are each judged by their own version.
#   - The Mac's master and app are put back when their replacement fails.
#   - A worker's replacement runs outside the worker (its own systemd unit, its own scheduled task): mc-exec talks
#     through that very worker. It puts the kept worker back by itself after three minutes unless `confirmed` is
#     written, through the new worker, once it answers with the new version. It is only started when the worker
#     doesn't already have that version, so an old answer can't be taken for the new one's; one that has it (a run that
#     was interrupted) is confirmed, so a wait still under way doesn't undo it, if it was this commit
#     that was being placed (kept beside the old programs: two builds of one commit needn't be the same bytes).
#   - The window's check and the copy of the app are one command: a window opened meanwhile is never replaced.
#   - The Mac's master runs behind a launcher (mctl/src/bin/mctl-launch.rs) that macOS's Accessibility and Screen
#     Recording are given to: it is put in place once, and again only when its source changes, so a new master keeps
#     both. A launcher put in place says so: the two permissions are then given again.
#   - Each is signed with Master Control's own identity when this Mac has it (scripts/mac-signing.sh), then known to
#     macOS by its certificate rather than its bytes; without it, ad hoc, with a warning that says how to make it.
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
APP="${MC_PLACE_APP:-/Applications/Master Control.app}"  # another place only in scripts/place-test.sh
KEPT="$HOME/.local/opt/master-control/previous"
REAL="$HOME/.local/opt/master-control/lib/mctl"  # the master itself, behind the launcher at $MASTER
STAMP="$HOME/.local/opt/master-control/lib/launcher.sum"  # the source of the launcher in place
VERSION="$(scripts/version.sh)"
COMMIT="$(git rev-parse HEAD)"
DIR="mc-place-$(git rev-parse --short HEAD)"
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
    case "$1" in linux) host="$LINUX_HOST" ;; windows) host="$WINDOWS_HOST" ;; *) host="$1" ;; esac
    "$MASTER" call "$host" status 2>/dev/null | sed -n 's/.*"version":"\([^"]*\)".*/\1/p' || true
}
kept() { # machine: the version of the worker kept there; empty when none is
    case "$1" in
    linux) on linux '[ ! -x ~/.cache/mc-previous/mc-agent ] || ~/.cache/mc-previous/mc-agent --version' | cut -d' ' -f2 ;;
    windows) on windows 'if exist "%LOCALAPPDATA%\mc-previous\mc-agent.exe" "%LOCALAPPDATA%\mc-previous\mc-agent.exe" --version' | cut -d' ' -f2 ;;
    esac
}
# Keeps a worker's installed programs, each one unless it is already the version being placed (a drill keeps both).
keep() { # machine folder version
    if [ "$1" = linux ]; then
        on linux "set -e; mkdir -p ~/.cache/$2; for f in ~/.local/bin/mc-agent ~/Desktop/master-control; do v=\$(\$f --version | cut -d' ' -f2); [ -n \"\$v\" ]; if [ \"\$v\" != '$3' ]; then cp -p \$f ~/.cache/$2/\${f##*/}.new; mv -f ~/.cache/$2/\${f##*/}.new ~/.cache/$2/\${f##*/}; fi; done"
    else
        on windows "powershell -NoProfile -Command \"\$ErrorActionPreference='Stop'; \$d=\$env:LOCALAPPDATA+'\\$2'; New-Item -Force -ItemType Directory \$d | Out-Null; foreach (\$f in (\$env:LOCALAPPDATA+'\\Programs\\Master Control\\mc-agent.exe'),(\$env:USERPROFILE+'\\Desktop\\Master Control.exe')) { \$v=(& \$f --version | Out-String).Trim().Split(' ')[-1]; if (-not \$v) { throw 'no version' }; if (\$v -ne '$3') { \$n=\$d+'\\'+(Split-Path \$f -Leaf); Copy-Item -LiteralPath \$f (\$n+'.new') -Force; Move-Item -LiteralPath (\$n+'.new') \$n -Force } }\""
    fi >/dev/null || die "the old programs on $1 couldn't be kept; nothing was replaced"
}
# Starts a command that replaces the worker, outside it and beside the three minutes' wait, so one that hangs is undone
# too. The worker kept in the folder is put back unless `confirmed` appears in it.
swap() { # machine folder command
    if [ "$1" = linux ]; then under_way="$(on linux "systemctl --user list-units --no-legend 'mc-place-*'")" || die "linux didn't answer; nothing was replaced"
    else under_way="$(on windows "powershell -NoProfile -Command \"if ((Get-ScheduledTask -TaskName mc-place -ErrorAction SilentlyContinue).State -eq 'Running') { 'yes' }\"")" || die "windows didn't answer; nothing was replaced"; fi
    [ -z "$(printf %s "$under_way" | tr -d ' \n')" ] || die "an earlier replacement on $1 is still under way; run this again in three minutes"
    if [ "$1" = linux ]; then
        on linux "rm -f ~/.cache/$2/confirmed; systemd-run --user --collect --quiet --expand-environment=no --unit=mc-place-$(date +%s) sh -c '($3) & n=0; while [ \$n -lt 36 ]; do [ -e \$HOME/.cache/$2/confirmed ] && exit 0; n=\$((n + 1)); sleep 5; done; \$HOME/.cache/$2/mc-agent start --name linux'"
    else
        { printf '@echo off\r\nstart "" /b cmd /c "%s" >"%%TEMP%%\\mc-place.log" 2>&1\r\n' "$3"
          printf 'for /l %%%%i in (1,1,36) do (\r\nif exist "%%LOCALAPPDATA%%\\%s\\confirmed" goto done\r\nping -n 6 127.0.0.1 >nul\r\n)\r\n' "$2"
          printf '"%%LOCALAPPDATA%%\\%s\\mc-agent.exe" start --name windows --any-network >>"%%TEMP%%\\mc-place-back.log" 2>&1\r\n' "$2"
          printf ':done\r\nschtasks /Delete /TN mc-place /F >nul 2>&1\r\n(goto) 2>nul & del "%%~f0"\r\n'; } >"$TAR"
        wtemp="$(on windows 'echo %TEMP%')"
        [ -n "$wtemp" ] || die "windows didn't answer"
        mc-exec "$WINDOWS_HOST" --put "$TAR" "$wtemp\\mc-place.cmd" || die "the replacement on windows couldn't be sent; nothing was replaced"
        on windows "del /q \"%LOCALAPPDATA%\\$2\\confirmed\" 2>nul & schtasks /Create /TN mc-place /TR \"%TEMP%\\mc-place.cmd\" /SC ONCE /ST 00:00 /RL HIGHEST /F >nul 2>&1 && schtasks /Run /TN mc-place >nul"
    fi || die "the replacement on $1 couldn't be started; nothing was replaced"
}
# Waits for the worker to answer with a version, at most two minutes, and says so through it: that stops it being put back.
settled() { # machine folder version
    # By the clock, and well inside the three minutes: a late answer must not be confirmed as it's being put back.
    until=$(($(date +%s) + ${MC_PLACE_WAIT:-110}))
    while [ "$(date +%s)" -lt "$until" ] && [ "$(running "$1")" != "$3" ]; do sleep 3; done
    if [ "$(running "$1")" = "$3" ] && { if [ "$1" = linux ]; then on linux "mkdir -p ~/.cache/$2 && touch ~/.cache/$2/confirmed"; else on windows "(if not exist \"%LOCALAPPDATA%\\$2\" mkdir \"%LOCALAPPDATA%\\$2\") & echo yes>\"%LOCALAPPDATA%\\$2\\confirmed\""; fi; }; then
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
        on windows "powershell -NoProfile -Command \"if (Get-Process | Where-Object { \$_.Path -eq (\$env:USERPROFILE + '\\Desktop\\Master Control.exe') }) { exit 1 }\" && (copy /y \"$2\" \"%USERPROFILE%\\Desktop\\Master Control.exe\" >nul && \"%USERPROFILE%\\Desktop\\Master Control.exe\" --version || echo not copied) || echo open"
    fi
}
app_put() { # machine source version
    said="$(app_there "$1" "$2" | head -1)" || said=""
    [ "$said" = open ] && die "Master Control's window is open on $1: its worker is $3, its app wasn't replaced. Close it and run this again"
    [ -n "$3" ] && [ "${said#* }" = "$3" ] || die "$1's app says \"$said\", not $3"
    echo "  $1's app: $3"
}
mac_app() { # source: the window's check and the copy together
    if pgrep -f "^$APP/Contents/MacOS/master-control$" >/dev/null; then die "Master Control's window is open on the Mac: not replaced"; else rsync -a --checksum --delete "$1/" "$APP/" && codesign -v "$APP"; fi
}
# Moved into place: a copy over the old file keeps a signature that macOS kills it for.
# Writable by no one else: the launcher refuses to start a master others could change.
# A new build is signed with Master Control's own identity (scripts/mac-signing.sh), so its permissions outlive it; a
# copy put back is already signed as it was.
mac_master() { # source [sign]
    t="$MASTER"; [ ! -e "$REAL" ] || t="$REAL"
    cp -p "$1" "$t.new" && chmod go-w "$t.new" && { [ -z "${2:-}" ] || scripts/mac-signing.sh sign "$t.new" org.mastercontrol.mctl; } && mv -f "$t.new" "$t"
}
# With the identity made, every copy on the Mac must carry it: one signed ad hoc would lose its permissions again.
mac_signed() { ! scripts/mac-signing.sh identity >/dev/null || scripts/mac-signing.sh check "$MASTER" "$REAL" "$APP"; }
mac_launcher() { # the launcher in front of the master: put in place once, and again only when its source changed
    # The stamp holds the launcher's source and the file put in place, so a launcher overwritten since is put back.
    sum="$(cksum <mctl/src/bin/mctl-launch.rs)"
    # Put in place again, too, when the identity has been made since: signed ad hoc, it is known by its bytes only.
    [ "$(cat "$STAMP" 2>/dev/null)" = "$sum $(cksum <"$MASTER")" ] && { ! scripts/mac-signing.sh identity >/dev/null || scripts/mac-signing.sh check "$MASTER" 2>/dev/null; } && return 0
    # Hardened runtime: the launcher ignores DYLD_* variables, so nothing can be loaded into it to borrow its permissions.
    cp -p target/release/mctl-launch "$MASTER.new" && chmod go-w "$MASTER.new" && scripts/mac-signing.sh sign "$MASTER.new" org.mastercontrol.mctl-launch -o runtime && mv -f "$MASTER.new" "$MASTER" && echo "$sum $(cksum <"$MASTER")" >"$STAMP" || return 1
    echo "  the Mac's launcher is new: in System Settings > Privacy & Security, give $MASTER Accessibility and Screen Recording (remove an old entry with -, then add it with +)"
}
app_number() { number "$1/Contents/MacOS/master-control"; }
number() { "$@" --version | cut -d' ' -f2; }

case "$MODE" in
drill)
    for machine in "$@"; do
        [ "$machine" != mac ] || die "a drill is for linux or windows"
        before="$(running "$machine")"
        [ -n "$before" ] || die "$machine doesn't answer"
        keep "$machine" mc-drill none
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
            mac_app "$KEPT/Master Control.app" && mac_master "$KEPT/mctl" || die "the Mac couldn't be put back"
            [ "$(number "$MASTER")" = "$(number "$KEPT/mctl")" ] && [ "$(app_number "$APP")" = "$(app_number "$KEPT/Master Control.app")" ] || die "the Mac's copies aren't the kept ones"
            echo "  mac: master $(number "$MASTER"), app $(app_number "$APP")"
            continue
        fi
        old="$(kept "$machine")"
        [ -n "$old" ] || die "nothing is kept on $machine"
        if [ "$(running "$machine")" = "$old" ]; then
            settled "$machine" mc-previous "$old"
        elif [ "$machine" = linux ]; then
            swap linux mc-previous '$HOME/.cache/mc-previous/mc-agent start --name linux'
            settled linux mc-previous "$old"
        else
            swap windows mc-previous '"%LOCALAPPDATA%\mc-previous\mc-agent.exe" start --name windows --any-network'
            settled windows mc-previous "$old"
        fi
        if [ "$machine" = linux ]; then
            app_put linux '~/.cache/mc-previous/master-control' "$(on linux '~/.cache/mc-previous/master-control --version' | cut -d' ' -f2)"
        else
            app_put windows '%LOCALAPPDATA%\mc-previous\Master Control.exe' "$(on windows '"%LOCALAPPDATA%\mc-previous\Master Control.exe" --version' | cut -d' ' -f2)"
        fi
    done
    exit
    ;;
esac

[ -z "$(git status --porcelain)" ] || { echo "place.sh: there are uncommitted changes; commit first (the other machines get the last commit)" >&2; exit 2; }
# Only main's commit: the version is a count of commits, so another branch's can have the same number.
git fetch -q origin main || die "the trunk (origin) can't be reached; nothing was replaced"
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || die "HEAD isn't origin/main; nothing was replaced"
echo "placing $VERSION ($COMMIT)"
for machine in "$@"; do
    case "$machine" in
    mac)
        cargo build --quiet --release -p mctl || die "the build on the Mac failed; nothing was replaced"
        macos/scripts/build.sh >/dev/null || die "the build on the Mac failed; nothing was replaced"
        BUILT="$ROOT/dist/Master Control.app"
        [ "$(number target/release/mctl)" = "$VERSION" ] && [ "$(app_number "$BUILT")" = "$VERSION" ] || die "the Mac's build doesn't say it's $VERSION; nothing was replaced"
        # What this run finds, to go back to if it fails; then what `--back` goes back to, unless it is this version.
        FOUND="$KEPT.found"
        [ -n "$(number "$MASTER")" ] && [ -n "$(app_number "$APP")" ] || die "the Mac's installed copies don't say what they are; nothing was replaced"
        # Once: the master moves behind the launcher, which mac_launcher puts where it was.
        [ -e "$REAL" ] || { mkdir -p "$(dirname "$REAL")" && cp -p "$MASTER" "$REAL"; } || die "the Mac's master couldn't be moved behind its launcher; nothing was replaced"
        rm -rf "$FOUND" && mkdir -p "$FOUND" "$KEPT" && cp -p "$REAL" "$FOUND/mctl" && ditto "$APP" "$FOUND/Master Control.app" || die "the Mac's copies couldn't be kept; nothing was replaced"
        if [ "$(number "$MASTER")" != "$VERSION" ]; then
            cp -p "$FOUND/mctl" "$KEPT/mctl.new" && mv -f "$KEPT/mctl.new" "$KEPT/mctl" || die "the Mac's master couldn't be kept; nothing was replaced"
        fi
        if [ "$(app_number "$APP")" != "$VERSION" ]; then
            rm -rf "$KEPT/new.app" && ditto "$FOUND/Master Control.app" "$KEPT/new.app" && rm -rf "$KEPT/Master Control.app" && mv "$KEPT/new.app" "$KEPT/Master Control.app" || die "the Mac's app couldn't be kept; nothing was replaced"
        fi
        if mac_app "$BUILT" && mac_master target/release/mctl sign && mac_launcher && mac_signed && [ "$(number "$MASTER")" = "$VERSION" ] && [ "$(app_number "$APP")" = "$VERSION" ]; then rm -rf "$FOUND"; else
            # mac_app checks the window again: one opened in these seconds isn't replaced.
            if mac_master "$FOUND/mctl" && { (mac_app "$FOUND/Master Control.app") || true; } && diff -rq "$FOUND/Master Control.app" "$APP" >/dev/null && cmp -s "$FOUND/mctl" "$REAL"; then die "the Mac's replacement failed; it was put back as it was"; fi
            die "the Mac's replacement failed, and it couldn't be put back; what was there is in $FOUND"
        fi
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
            [ "$(on linux 'cat ~/.cache/mc-previous/commit 2>/dev/null || true')" = "$COMMIT" ] || die "linux's worker says it's $VERSION but wasn't placed from this commit; nothing was replaced"
            settled linux mc-previous "$VERSION"
        else
            keep linux mc-previous "$VERSION"
            on linux "echo $COMMIT >~/.cache/mc-previous/commit" || die "linux didn't answer; nothing was replaced"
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
        on windows "(if exist %TEMP%\\$DIR rmdir /s /q %TEMP%\\$DIR) & mkdir %TEMP%\\$DIR && tar -m -x -C %TEMP%\\$DIR -f %TEMP%\\$DIR.tar && del /q %TEMP%\\$DIR.tar && cd /d %TEMP%\\$DIR && set CARGO_TARGET_DIR=%LOCALAPPDATA%\\mc-check-target&& set MC_VERSION=$VERSION&& call windows\\scripts\\build.cmd --worker 2>&1" || built=$?
        on windows "cd /d %TEMP% & rmdir /s /q %TEMP%\\$DIR" || true
        [ "$built" = 0 ] || die "the build on windows failed; nothing was replaced"
        for program in mc-agent master-control; do
            [ "$(on windows "\"%LOCALAPPDATA%\\mc-check-target\\release\\$program.exe\" --version" | cut -d' ' -f2)" = "$VERSION" ] || die "windows' $program doesn't say it's $VERSION; nothing was replaced"
        done
        now="$(running windows)"
        [ -n "$now" ] || die "windows doesn't answer; nothing was replaced"
        if [ "$now" = "$VERSION" ]; then
            [ "$(on windows 'type "%LOCALAPPDATA%\mc-previous\commit" 2>nul || ver >nul' | tr -d ' ')" = "$COMMIT" ] || die "windows's worker says it's $VERSION but wasn't placed from this commit; nothing was replaced"
            settled windows mc-previous "$VERSION"
        else
            keep windows mc-previous "$VERSION"
            on windows "echo $COMMIT>\"%LOCALAPPDATA%\\mc-previous\\commit\"" || die "windows didn't answer; nothing was replaced"
            swap windows mc-previous '"%LOCALAPPDATA%\mc-check-target\release\mc-agent.exe" start --name windows --any-network'
            settled windows mc-previous "$VERSION"
        fi
        app_put windows '%LOCALAPPDATA%\mc-check-target\release\master-control.exe' "$VERSION"
        ;;
    esac
done
echo "placed $VERSION on: $*"
