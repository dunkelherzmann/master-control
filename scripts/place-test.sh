#!/bin/bash
# Runs place.sh's own functions against a stand-in machine, and tries every way a replacement can end. Needs no machine
# and replaces nothing (place.sh --drill is the test on real ones). scripts/check.sh runs it on the Mac.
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
forty="$(for _ in $(seq 41); do printf 'none '; done)"
SAYS="" ANSWERS="none none 9 9"; try "the new worker answers" ok "worker: 9" yes settled linux mc-previous 9
ANSWERS="none"; try "nothing answers" fail "doesn't answer" no settled linux mc-previous 9
ANSWERS="$forty 8"; try "the old worker is put back" fail "on 8 again" no settled linux mc-previous 9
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
[ "$(running linux)" = 1.2.3 ] && echo "ok   the version is read" || { echo "FAIL the version is read: $(running linux)"; FAILED=1; }
exit $FAILED
