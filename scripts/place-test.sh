#!/bin/bash
# Tries the ways an install can end, first on place.sh's own functions, then on the whole script with stand-in machines.
# It needs no machine and replaces nothing (place.sh --drill is the test on real ones). Windows' own commands are only
# run on Windows. scripts/check.sh runs it on the Mac.
set -u
cd "$(dirname "$0")/.." || exit 2
TMP="$(mktemp -d)"
TAR="$TMP/t"
trap 'rm -rf "$TMP"' EXIT
sed -n '/^die()/,/^number()/p' scripts/place.sh >"$TMP/functions.sh"
. "$TMP/functions.sh"
sleep() { :; }
on() { echo "$2" >>"$TMP/log"; [ -z "${DEAF:-}" ] || return 1; case "$2" in *pgrep*) echo "$SAYS" ;; esac; }
# Each call gives the next of the versions in ANSWERS, the last one for ever; `none` is no answer.
running() {
    local n=0; [ -f "$TMP/n" ] && n="$(cat "$TMP/n")"
    local -a all=($ANSWERS); [ "$n" -lt "${#all[@]}" ] || n=$((${#all[@]} - 1))
    echo $((n + 1)) >"$TMP/n"; [ "${all[$n]}" = none ] || echo "${all[$n]}"
}
FAILED=0
try() { # what, ok or fail, text it must say, whether `confirmed` is written, command...
    local what="$1" want="$2" text="$3" marks="$4" got=ok out; shift 4
    rm -f "$TMP/n" "$TMP/log"; touch "$TMP/log"
    out="$( ("$@") 2>&1)" || got=fail
    local said=no; grep -q 'touch.*confirmed' "$TMP/log" && said=yes
    if [ "$got" = "$want" ] && [[ "$out" == *"$text"* ]] && [ "$said" = "$marks" ]; then echo "ok   $what"; else echo "FAIL $what: $got, confirmed $said: $out"; FAILED=1; fi
}
MC_PLACE_WAIT=1
forty="none none none none"
SAYS="" ANSWERS="none none 9 9"; try "the new worker answers" ok "worker: 9" yes settled linux mc-previous 9
ANSWERS="none"; try "nothing answers" fail "doesn't answer" no settled linux mc-previous 9
ANSWERS="$forty 8"; date() { [ -f "$TMP/clock" ] || echo 0 >"$TMP/clock"; n=$(($(cat "$TMP/clock") + 1)); echo $n >"$TMP/clock"; echo $n; }; try "the old worker is put back" fail "on 8 again" no settled linux mc-previous 9
ANSWERS="8 8 8"; try "the old worker keeps answering" fail "on 8 again" no settled linux mc-previous 9
DEAF=1 ANSWERS="9 9"; try "the new worker answers but takes no command" fail "without taking commands" yes settled linux mc-previous 9; DEAF=
SAYS=open; try "the window is open" fail "window is open" no app_put linux new 9
SAYS="master-control 8"; try "the app says another version" fail "not 9" no app_put linux new 9
SAYS="master-control 9"; try "the app says the version" ok "app: 9" no app_put linux new 9
SAYS=""; try "the app says nothing" fail "not 9" no app_put linux new 9
DEAF=1; try "the machine can't be reached" fail "not 9" no app_put linux new 9; DEAF=
# The version is read from a worker's answer, wherever in it it stands.
MASTER="$TMP/mctl"; printf '#!/bin/sh\necho '"'"'{"os":"linux","version":"1.2.3","x":"y"}'"'"'\n' >"$MASTER"; chmod +x "$MASTER"
unset -f running; . "$TMP/functions.sh"
LINUX_HOST=linux WINDOWS_HOST=windows
[ "$(running linux)" = 1.2.3 ] && echo "ok   the version is read" || { echo "FAIL the version is read: $(running linux)"; FAILED=1; }

# ---- The whole script, from start to finish, on stand-in machines: a folder each, whose "worker" is a file holding the
# version it answers with. mc-exec runs the Linux commands here, in the stand-in's home.
REAL="$PWD"
machines() { # old version everywhere
    F="$TMP/full"; rm -rf "$F"; mkdir -p "$F/bin" "$F/repo/scripts" "$F/repo/macos/scripts" "$F/home/.local/opt/master-control" "$F/lin/.local/bin" "$F/lin/Desktop" "$F/app/Contents/MacOS"
    cp "$REAL/scripts/place.sh" "$REAL/scripts/mac-signing.sh" "$F/repo/scripts/"; mkdir -p "$F/repo/mctl/src/bin"; echo "// launcher 1" >"$F/repo/mctl/src/bin/mctl-launch.rs"; printf '#!/bin/sh\necho 9\n' >"$F/repo/scripts/version.sh"
    program() { printf '#!/bin/sh\n[ "${1:-}" = --version ] && echo "prog %s" && exit\n[ "${NOSTART:-}" ] && [ %s = 9 ] && exit 0\nrm -f "$HOME/.local/bin/mc-agent"; cp "$0" "$HOME/.local/bin/mc-agent"; echo %s >"$HOME/running"\n' "$2" "$2" "$2" >"$1"; chmod +x "$1"; touch -t 202601010000 "$1"; }  # same size and time, as a build's can be: only the contents tell
    program "$F/lin/.local/bin/mc-agent" 8; program "$F/lin/Desktop/master-control" 8; echo 8 >"$F/lin/running"
    printf '#!/bin/sh\n[ "$1" = --version ] && echo "mctl 8" && exit\n[ "$1" = call ] && echo "$2" >>"%s/asked" && [ "$2" = box ] && echo "{\\"version\\":\\"$(cat %s/lin/running)\\"}"\n' "$F" "$F" >"$F/home/.local/opt/master-control/mctl"
    program "$F/app/Contents/MacOS/master-control" 8
    cat >"$F/bin/mc-exec" <<'X'
#!/bin/bash
F="$(dirname "$(dirname "$0")")"; echo "$*" >>"$F/sent"; m="$1"; shift
[ "$1" = --put ] && { [ -z "${NOPUT:-}" ] && cp "$2" "$F/put"; exit $?; }
[ "$1" = --timeout ] && shift 2
[ "$m" = box ] || { case "$1" in *Get-ScheduledTask*) echo "${WINTASK:-}" ;; *TEMP*) echo 'C:\T' ;; *) echo "${WINSAYS:-mc-agent 9}" ;; esac; exit 0; }
case "$1" in *"cargo build"*) [ -z "${NOBUILD:-}" ] || exit 1; mkdir -p "$F/lin/.cache/mc-check-target/x86_64-unknown-linux-musl/release"; cp "$F/new" "$F/lin/.cache/mc-check-target/x86_64-unknown-linux-musl/release/master-control"; exit ;; esac
HOME="$F/lin" PATH="$F/bin:$PATH" sh -c "$1"
X
    printf '#!/bin/bash\nwhile [ "$1" != sh ]; do shift; done\n"$@" >/dev/null 2>&1 &\n' >"$F/bin/systemd-run"
    printf '#!/bin/sh\n[ "$2" = list-units ] && echo "${UNDERWAY:-}"\nexit 0\n' >"$F/bin/systemctl"
    printf '#!/bin/sh\n[ -n "${OPENS:-}" ] && { echo x >>"%s/pg"; [ "$(wc -l <"%s/pg")" -ge 2 ]; exit; }\nexit ${WINDOW_OPEN:-1}\n' "$F" "$F" >"$F/bin/pgrep"
    # codesign: what it signs, in "signed"; a copy reads as signed the way it last was (its ".new" counts), ad hoc
    # always when ADHOC is set. An app is copied whole after it is signed, so it reads as the last app signed. security: lists the identity when IDENTITY is set.
    cat >"$F/bin/codesign" <<'X'
#!/bin/bash
F="$(dirname "$(dirname "$0")")"; echo "$*" >>"$F/signed"
if [[ "$*" == *-r-* ]]; then
    file="${!#}"; if [ -d "$file" ]; then last="$(grep -F -- "--sign " "$F/signed" | grep -F org.mastercontrol.app | tail -1)"; else last="$(grep -F -- "--sign " "$F/signed" | grep -E -- " $file(\.new)?$" | tail -1)"; fi
    if [ -z "${ADHOC:-}" ] && [ -n "$last" ] && [[ "$last" != *"--sign -"* ]]; then echo 'designated => identifier "x" and certificate leaf = H"abc"'; else echo 'designated => cdhash H"00"'; fi
fi
[ "$1" != -v ] || exit ${BADSIGN:-0}  # BADSIGN: the app copied into place fails its check
X
    printf '#!/bin/sh\n[ -z "${IDENTITY:-}" ] || echo "  1) ABC \\"Master Control Local\\" (CSSMERR_TP_NOT_TRUSTED)"\n' >"$F/bin/security"
    printf '#!/bin/sh\n[ -z "${NODITTO:-}" ] && cp -Rp "$1" "$2"\n' >"$F/bin/ditto"; printf '#!/bin/sh\n/bin/sleep 0.02\n' >"$F/bin/sleep"
    printf '#!/bin/sh\n[ "$1" = status ] && exit; [ "$1" = archive ] && exit; [ "$1" = fetch ] && exit ${NONET:-0}; [ "$2" = HEAD ] && [ -n "${BRANCH:-}" ] && echo def && exit; echo abc\n' >"$F/bin/git"
    printf '#!/bin/sh\n[ -z "${NOBUILD:-}" ] || exit 1; mkdir -p target/release; sed "s/mctl 8/mctl 9/" "%s/mctl8" >target/release/mctl; printf "#!/bin/sh\\nexec \\"\\$(dirname \\"\\$0\\")/lib/mctl\\" \\"\\$@\\"\\n" >target/release/mctl-launch; chmod +x target/release/mctl target/release/mctl-launch\n' "$F" >"$F/bin/cargo"
    printf '#!/bin/sh\nmkdir -p "dist/Master Control.app/Contents/MacOS"; cp -p "%s/new" "dist/Master Control.app/Contents/MacOS/master-control"; scripts/mac-signing.sh sign "dist/Master Control.app" org.mastercontrol.app\n' "$F" >"$F/repo/macos/scripts/build.sh"
    cp "$F/home/.local/opt/master-control/mctl" "$F/mctl8"
    program "$F/new" 9; chmod +x "$F"/bin/* "$F/repo/macos/scripts/build.sh" "$F/repo/scripts/"* "$F/home/.local/opt/master-control/mctl"
}
place() { OUT="$(cd "$F/repo" && env HOME="$F/home" PATH="$F/bin:$PATH" MC_PLACE_APP="$F/app" MC_LINUX_HOST=box MC_WINDOWS_HOST=pc MC_PLACE_WAIT="${WAIT:-3}" "$@" 2>&1)" && GOT=ok || GOT=fail; }
v() { [ -e "$1" ] && "$1" --version | cut -d' ' -f2 || echo none; }
state() { echo "worker $(cat "$F/lin/running") app $(v "$F/lin/Desktop/master-control") kept $(v "$F/lin/.cache/mc-previous/mc-agent")/$(v "$F/lin/.cache/mc-previous/master-control") mac $(v "$F/home/.local/opt/master-control/mctl")/$(v "$F/app/Contents/MacOS/master-control") kept $(v "$F/home/.local/opt/master-control/previous/mctl")/$(v "$F/home/.local/opt/master-control/previous/Master Control.app/Contents/MacOS/master-control")"; }
expect() { # what, ok or fail, state, text
    local is; is="$(state)"
    if [ "$GOT" = "$2" ] && [ "$is" = "$3" ] && [[ "$OUT" == *"$4"* ]]; then echo "ok   $1"; else echo "FAIL $1: $GOT, $is: $OUT"; FAILED=1; fi
}
OLDMAC="mac 8/8 kept none/none" NEWMAC="mac 9/9 kept 8/8"
machines; place scripts/place.sh linux; expect "linux: placed, the old kept" ok "worker 9 app 9 kept 8/8 $OLDMAC" "placed 9"
grep -qx box "$F/asked" && ! grep -qx linux "$F/asked" && echo "ok   the machine is asked by its own name" || { echo "FAIL the machine's name"; FAILED=1; }
/bin/sleep 2; place true; expect "linux: not undone afterwards" ok "worker 9 app 9 kept 8/8 $OLDMAC" ""
place scripts/place.sh linux; expect "linux: a second run keeps the way back" ok "worker 9 app 9 kept 8/8 $OLDMAC" "placed 9"
place scripts/place.sh --back linux; expect "linux: put back" ok "worker 8 app 8 kept 8/8 $OLDMAC" "app: 8"
machines; place env NOBUILD=1 scripts/place.sh linux; expect "linux: a failed build replaces nothing" fail "worker 8 app 8 kept none/none $OLDMAC" "nothing was replaced"
machines; WAIT=1; place env NOSTART=1 scripts/place.sh linux; WAIT=3; expect "linux: a worker that doesn't start leaves the app alone" fail "worker 8 app 8 kept 8/8 $OLDMAC" "app wasn't touched"
machines; place env WINDOW_OPEN=0 scripts/place.sh linux; expect "linux: an open window's app isn't replaced" fail "worker 9 app 8 kept 8/8 $OLDMAC" "window is open"
echo "# built again, other bytes" >>"$F/new"; place scripts/place.sh linux; expect "linux: and the run after it finishes, its build differing" ok "worker 9 app 9 kept 8/8 $OLDMAC" "placed 9"
machines; mkdir -p "$F/lin/.cache/mc-previous"; echo 9 >"$F/lin/running"; cp "$F/new" "$F/lin/.local/bin/mc-agent"; echo abc >"$F/lin/.cache/mc-previous/commit"; place scripts/place.sh linux; [ -e "$F/lin/.cache/mc-previous/confirmed" ] || GOT="unconfirmed"; expect "linux: after an interrupted run the worker is confirmed" ok "worker 9 app 9 kept none/none $OLDMAC" "placed 9"
machines; program "$F/lin/.local/bin/mc-agent" 9; echo "# another build" >>"$F/lin/.local/bin/mc-agent"; echo 9 >"$F/lin/running"; place scripts/place.sh linux; expect "linux: the same number from another build isn't taken for this one" fail "worker 9 app 8 kept none/none $OLDMAC" "wasn't placed from this commit"
machines; place env BRANCH=1 scripts/place.sh linux; expect "a commit that isn't main's isn't placed" fail "worker 8 app 8 kept none/none $OLDMAC" "isn't origin/main"
machines; place env NONET=1 scripts/place.sh linux; expect "nothing is placed when main can't be asked" fail "worker 8 app 8 kept none/none $OLDMAC" "can't be reached"
machines; place env UNDERWAY=mc-place-1 scripts/place.sh linux; expect "linux: not on top of a replacement under way" fail "worker 8 app 8 kept 8/8 $OLDMAC" "still under way"
machines; printf '#!/bin/sh\nexit 1\n' >"$F/lin/.local/bin/mc-agent"; place scripts/place.sh linux; expect "linux: a program that says no version isn't kept" fail "worker 8 app 8 kept none/none $OLDMAC" "couldn't be kept"
machines; place scripts/place.sh linux; rm "$F/lin/.cache/mc-previous/master-control"; place scripts/place.sh --back linux; expect "linux: --back says when there's no kept app" fail "worker 8 app 9 kept 8/none $OLDMAC" "not "
machines; place scripts/place.sh linux; echo 8 >"$F/lin/running"; program "$F/lin/.local/bin/mc-agent" 8; place scripts/place.sh linux; expect "linux: an old worker beside a new app keeps the old app" ok "worker 9 app 9 kept 8/8 $OLDMAC" "placed 9"
OLDLIN="worker 8 app 8 kept none/none"
machines; place scripts/place.sh mac; expect "mac: placed, the old kept" ok "$OLDLIN $NEWMAC" "placed 9"
place scripts/place.sh mac; expect "mac: a second run keeps the way back" ok "$OLDLIN $NEWMAC" "placed 9"
place scripts/place.sh --back mac; expect "mac: put back" ok "$OLDLIN mac 8/8 kept 8/8" "master 8, app 8"
# The launcher: put in front of the master once, kept while its source is the same, put in place again when it changes.
M="$F/home/.local/opt/master-control"
machines; place scripts/place.sh mac; grep -q 'lib/mctl' "$M/mctl" && [ "$(v "$M/lib/mctl")" = 9 ] && [[ "$OUT" == *"launcher is new"* ]] && echo "ok   mac: the master moves behind the launcher" || { echo "FAIL mac launcher: $OUT"; FAILED=1; }
place scripts/place.sh mac; [[ "$OUT" != *"launcher is new"* ]] && [ "$(v "$M/mctl")" = 9 ] && echo "ok   mac: a new master leaves the launcher as it was" || { echo "FAIL mac launcher kept: $OUT"; FAILED=1; }
echo "# given its permissions" >>"$M/mctl"; place scripts/place.sh mac; ! grep -q 'given its permissions' "$M/mctl" && [[ "$OUT" == *"launcher is new"* ]] && grep -q 'lib/mctl' "$M/mctl" && [ "$(v "$M/mctl")" = 9 ] && echo "ok   mac: a launcher overwritten since is put back" || { echo "FAIL mac launcher overwritten: $OUT"; FAILED=1; }
echo "// launcher 2" >"$F/repo/mctl/src/bin/mctl-launch.rs"; place scripts/place.sh mac; [[ "$OUT" == *"launcher is new"* ]] && echo "ok   mac: a changed launcher is put in place and said" || { echo "FAIL mac launcher changed: $OUT"; FAILED=1; }
machines; place env NODITTO=1 scripts/place.sh mac; expect "mac: what can't be kept isn't replaced" fail "$OLDLIN $OLDMAC" "nothing was replaced"
machines; place scripts/place.sh mac; printf '#!/bin/sh\nexit 1\n' >"$F/home/.local/opt/master-control/mctl"; place scripts/place.sh mac; expect "mac: a program that says no version isn't kept" fail "$OLDLIN mac /9 kept 8/8" "nothing was replaced"
machines; place scripts/place.sh mac; program "$F/app/Contents/MacOS/master-control" 8; place env BADSIGN=1 scripts/place.sh mac; expect "mac: put back to what this run found, not to what is kept" fail "$OLDLIN mac 9/8 kept 8/8" "put back as it was"
machines; place env BADSIGN=1 scripts/place.sh mac; expect "mac: a failed replacement is put back" fail "$OLDLIN mac 8/8 kept 8/8" "put back as it was"
machines; place env BADSIGN=1 OPENS=1 scripts/place.sh mac; expect "mac: a window opened before the way back is said, and where the copies are" fail "$OLDLIN mac 8/9 kept 8/8" "what was there is in"
machines; place env NOBUILD=1 scripts/place.sh mac; expect "mac: a failed build replaces nothing" fail "$OLDLIN $OLDMAC" "nothing was replaced"
machines; place env WINDOW_OPEN=0 scripts/place.sh mac; expect "mac: an open window isn't replaced" fail "$OLDLIN mac 8/8 kept 8/8" "window is open"
machines; sed 's/^case "\$MODE" in$/swap windows mc-previous x; exit; case x in/' "$F/repo/scripts/place.sh" >"$F/repo/scripts/p.sh"; chmod +x "$F/repo/scripts/p.sh"; place env NOPUT=1 scripts/p.sh windows; [ "$GOT" = fail ] && ! grep -q "schtasks /Create" "$F/sent" && echo "ok   windows: what can't be sent isn't started" || { echo "FAIL windows put: $OUT"; FAILED=1; }
# Signing: with Master Control's own identity when the Mac has it, ad hoc with a warning when it hasn't.
said() { grep -q -- "$1" "$F/signed"; }
machines; place scripts/place.sh mac; [ "$GOT" = ok ] && [[ "$OUT" == *"signed ad hoc"*"mac-signing.sh make"* ]] && said "--sign - --identifier org.mastercontrol.mctl-launch -o runtime" && said "--sign - --identifier org.mastercontrol.mctl " && echo "ok   mac: with no identity, placed ad hoc and said so" || { echo "FAIL mac ad hoc: $GOT $OUT"; FAILED=1; }
rm -f "$F/signed"; place env IDENTITY=1 scripts/place.sh mac; [ "$GOT" = ok ] && [[ "$OUT" == *"launcher is new"* ]] && [[ "$OUT" != *"ad hoc"* ]] && said "--sign ABC --identifier org.mastercontrol.mctl-launch -o runtime" && said "--sign ABC --identifier org.mastercontrol.mctl " && echo "ok   mac: once the identity is made, an ad hoc launcher is put in place again, signed with it" || { echo "FAIL mac identity: $GOT $OUT"; FAILED=1; }
place env IDENTITY=1 scripts/place.sh mac; [ "$GOT" = ok ] && [[ "$OUT" != *"launcher is new"* ]] && echo "ok   mac: a launcher signed with the identity is kept" || { echo "FAIL mac identity kept: $GOT $OUT"; FAILED=1; }
machines; place env IDENTITY=1 ADHOC=1 scripts/place.sh mac; expect "mac: a copy still ad hoc beside the identity fails, put back" fail "$OLDLIN mac 8/8 kept 8/8" "put back as it was"

# The real thing, on a Mac, in a keychain of its own: an identity made by mac-signing.sh gives two different programs
# the same requirement, which its check accepts and an ad hoc one's it refuses.
if [ "$(uname)" = Darwin ]; then
    K="$TMP/test.keychain-db"
    security create-keychain -p test "$K" && trap 'security delete-keychain "$K" 2>/dev/null; rm -rf "$TMP"' EXIT
    export MC_SIGN_KEYCHAIN="$K"
    cp /bin/echo "$TMP/one"; cp /bin/cat "$TMP/two"
    scripts/mac-signing.sh sign "$TMP/one" org.mastercontrol.test 2>"$TMP/warned"; adhoc=$?
    if [ "$adhoc" = 0 ] && grep -q "signed ad hoc" "$TMP/warned" && ! scripts/mac-signing.sh check "$TMP/one" 2>/dev/null; then echo "ok   signing: none yet, ad hoc and refused by the check"; else echo "FAIL signing ad hoc"; FAILED=1; fi
    scripts/mac-signing.sh make >/dev/null && scripts/mac-signing.sh make | grep -q "already there" || { echo "FAIL signing: make"; FAILED=1; }
    ! scripts/mac-signing.sh check "$TMP/one" 2>/dev/null || { echo "FAIL signing: an ad hoc copy passes beside the identity"; FAILED=1; }
    scripts/mac-signing.sh sign "$TMP/one" org.mastercontrol.test -o runtime 2>"$TMP/warned" && scripts/mac-signing.sh sign "$TMP/two" org.mastercontrol.test 2>>"$TMP/warned"
    r1="$(codesign -d -r- "$TMP/one" 2>&1 | grep designated)"; r2="$(codesign -d -r- "$TMP/two" 2>&1 | grep designated)"
    if [ ! -s "$TMP/warned" ] && [ -n "$r1" ] && [ "$r1" = "$r2" ] && [[ "$r1" == *"certificate leaf"* ]] && scripts/mac-signing.sh check "$TMP/one" "$TMP/two" && [ "$("$TMP/one" hi)" = hi ]; then echo "ok   signing: two programs, one requirement, and they still run"; else echo "FAIL signing: $r1 / $r2"; FAILED=1; fi
    unset MC_SIGN_KEYCHAIN
fi
exit $FAILED
