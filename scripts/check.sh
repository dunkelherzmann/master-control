#!/bin/sh
# Checks the current commit on the three machines: tests and clippy on the Mac, Linux and Windows. On Linux the
# screen and input tests use a private X server (Xvfb); on Windows they run in the signed-in desktop session.
# The commit's files are sent to the other two through Master Control (mc-exec), so neither needs a clone.
#
#   scripts/check.sh            every machine
#   scripts/check.sh mac linux  only those
#   scripts/check.sh -w ...      send the working tree as it is, uncommitted changes included
#
# Security, on the Mac only, before the machines and whenever the Mac is checked: `gitleaks detect` scans the whole
# git history for secrets and fails on any finding (a false positive goes in .gitleaksignore, with a comment), and
# `cargo audit` checks Cargo.lock against the RustSec advisories and fails on a vulnerability (warnings such as
# unmaintained crates are only printed). Both are installed on the Mac from ~/.agents/config/tools.json
# (`python3 ~/.agents/sync/agents.py tools --install`).
#
# Without -w, Linux and Windows test the last commit. Prints one line for security and one per machine and exits
# non-zero if any failed. Logs go to .build/check/<machine>.log and security.log, which the next run overwrites; a
# failed one is also copied to .build/check/failed/<machine>-<YYYYMMDD-HHMMSS>-<commit>.log (the newest ten a machine),
# and its failure line names that copy.
#
# Each machine's run takes that machine's slot first (`slot.py run mac|linux|windows`, in dunkelherzmann's setup): one heavy
# run at a time per machine, first come first served, so a check waits for another session's check or mutation run
# there instead of running beside it (two Windows checks failed beside a mutation run, 2026-12-06). It runs this script
# again for its machine (`check.sh --phase MACHINE`, with DIR and TAR in the environment) inside the slot. Security
# runs outside the slots. Without slot.py, runs go straight ahead.
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PATH="$ROOT/scripts:$PATH"  # mc-exec: the copy in this repository, so nothing beyond mctl is needed
cd "$ROOT" || exit 2
# The other two machines, by their Master Control names (`mctl machines`): linux and windows, or others put in
# scripts/hosts.env (not kept with the project) or the environment. See scripts/hosts.env.example.
[ -f "$ROOT/scripts/hosts.env" ] && . "$ROOT/scripts/hosts.env"
LINUX_HOST="${MC_LINUX_HOST:-linux}"
WINDOWS_HOST="${MC_WINDOWS_HOST:-windows}"
LOGS="$ROOT/.build/check"
SLOT="$HOME/.agents/library/owner-preferences/scripts/slot.py"

# One machine's run, with DIR (its folder there) and TAR (the files to test) from the run that started it.
phase() {
    case "$1" in
    mac)
        scripts/place-test.sh 2>&1 && node --test scripts/mutants-test.mjs scripts/keep-failed-log-test.mjs \
            scripts/check-down-test.mjs scripts/check-slots-test.mjs 2>&1 \
            && cargo test --workspace 2>&1 && cargo clippy --workspace --all-targets 2>&1
        ;;
    linux)
        mc-exec "$LINUX_HOST" --put "$TAR" "/tmp/$DIR.tar" \
         && mc-exec "$LINUX_HOST" --timeout 1900 "rm -rf /tmp/$DIR && mkdir -p /tmp/$DIR && tar -m -x -C /tmp/$DIR -f /tmp/$DIR.tar \
            && rm -f /tmp/$DIR.tar && cd /tmp/$DIR && PATH=\$HOME/.cargo/bin:\$PATH CARGO_TARGET_DIR=\$HOME/.cache/mc-check-target timeout 1800 sh -c 'cargo test --workspace 2>&1 && cargo clippy --workspace --all-targets 2>&1'; \
            code=\$?; rm -rf /tmp/$DIR /tmp/$DIR.tar; exit \$code"
        ;;
    windows)
        # Master Control runs it in the signed-in desktop session, which the screen and input tests need. The clean-up
        # stays inside the slot, so the next run finds nothing of this one.
        WTEMP="$(mc-exec "$WINDOWS_HOST" "echo %TEMP%" | tr -d '\r\n')" && [ -n "$WTEMP" ] \
         && mc-exec "$WINDOWS_HOST" --put "$TAR" "$WTEMP\\$DIR.tar" \
         && mc-exec "$WINDOWS_HOST" --timeout 3600 "(if exist %TEMP%\\$DIR rmdir /s /q %TEMP%\\$DIR) & mkdir %TEMP%\\$DIR \
            && tar -m -x -C %TEMP%\\$DIR -f %TEMP%\\$DIR.tar && del /q %TEMP%\\$DIR.tar && cd /d %TEMP%\\$DIR \
            && set CARGO_TARGET_DIR=%LOCALAPPDATA%\\mc-check-target&& cargo test --workspace 2>&1 && cargo clippy --workspace --all-targets 2>&1"
        code=$?
        mc-exec "$WINDOWS_HOST" "cd /d %TEMP% & rmdir /s /q %TEMP%\\$DIR & del /q %TEMP%\\$DIR.tar" >/dev/null 2>&1
        return $code
        ;;
    esac
}
if [ "${1:-}" = "--phase" ]; then
    phase "$2"
    exit $?
fi
# A machine's run inside its slot; the Mac's also waits for memory to spare (the workspace's tests and clippy).
in_slot() {
    if [ -f "$SLOT" ]; then
        if [ "$1" = mac ]; then gb="--gb 6"; else gb=""; fi
        # shellcheck disable=SC2086
        DIR="$DIR" TAR="$TAR" python3 "$SLOT" run "$1" $gb --who "check.sh master-control $COMMIT" -- sh "$ROOT/scripts/check.sh" --phase "$1"
    else
        phase "$1"
    fi
}

mkdir -p "$LOGS"
rm -f "$LOGS"/*.status
WORKTREE=0
if [ "${1:-}" = "-w" ]; then
    WORKTREE=1
    shift
fi
MACHINES="${*:-mac linux windows}"
for m in $MACHINES; do
    case "$m" in mac | linux | windows) ;; *) echo "check.sh: unknown machine $m (mac, linux, windows)" >&2; exit 2 ;; esac
done
# A machine marked down (`slot.py down`, from the agent queue's crew-slots.json: dunkelherzmann's rule, when a machine stops
# answering, reroute and don't hold work for it) isn't run: its line reads "<machine>: skipped (down), owed", and
# `slot.py owe` adds this commit to the queue's owed-checks.md, to run once it answers. Without slot.py all run.
DOWN=""
if [ -f "$SLOT" ]; then
    up=""
    for m in $MACHINES; do
        if [ "$m" != mac ] && python3 "$SLOT" down "$m"; then DOWN="$DOWN $m"; else up="$up $m"; fi
    done
    MACHINES="${up# }"
fi
# The files to test, as a tar stream: the last commit, or with -w every file git would track now.
send() {
    if [ "$WORKTREE" = 1 ]; then
        git ls-files -co --exclude-standard -z | COPYFILE_DISABLE=1 tar --no-xattrs -cf - --null -T -
    else
        git archive HEAD
    fi
}
if [ "$WORKTREE" = 0 ] && [ -n "$(git status --porcelain)" ]; then
    echo "check.sh: there are uncommitted changes; Linux and Windows test the last commit" >&2
fi
COMMIT="$(git rev-parse --short HEAD)"
# One folder per commit on the other machines, so two checks at once don't delete each other's files.
DIR="mc-check-$COMMIT"

# The tar both machines get, written once; mc-exec copies it there and the machine unpacks it. It is unpacked with
# -m (files dated now): with the sender's dates, a file older than that machine's last build into the shared target
# folder (an older commit, a working tree sent again) isn't rebuilt, and the old code is tested.
TAR="$LOGS/$DIR.tar"
case " $MACHINES " in *" linux "* | *" windows "*) send >"$TAR" ;; esac

# Security first, here on the Mac; its line is printed before the machines'. An ignored advisory gets a comment here
# saying why and until when.
case " $MACHINES " in *" mac "*)
    (PATH="$HOME/.local/bin:$PATH"; gitleaks detect --no-banner --no-color --redact 2>&1 \
        && cargo audit 2>&1 && scripts/notices.py --check 2>&1
     echo $? >"$LOGS/security.status") >"$LOGS/security.log" 2>&1 ;;
esac

for machine in $MACHINES; do
    (in_slot "$machine"; echo $? >"$LOGS/$machine.status") >"$LOGS/$machine.log" 2>&1 &
done
wait
rm -f "$TAR"

# The next run overwrites a log: a failed one is also copied to .build/check/failed/ (scripts/keep-failed-log.sh, the
# newest ten a machine), and its failure line names that copy.
kept() { sh "$ROOT/scripts/keep-failed-log.sh" "$LOGS/$1.log" "$1" "$COMMIT" || echo "$LOGS/$1.log"; }
failed=0
if [ -f "$LOGS/security.status" ]; then
    code="$(cat "$LOGS/security.status")"
    if [ "$code" = 0 ]; then
        echo "security: passed (gitleaks, cargo audit, NOTICES) at $COMMIT"
    else
        failed=1
        echo "security: FAILED (exit $code) at $COMMIT; see $(kept security)"
        grep -E 'leaks found|^(RuleID|File|Commit|Crate|ID):|^error|not found' "$LOGS/security.log" | head -12
    fi
fi
for machine in $MACHINES; do
    code="$(cat "$LOGS/$machine.status" 2>/dev/null || echo none)"
    passed="$(grep -E 'test result: ok' "$LOGS/$machine.log" | sed -E 's/.* ([0-9]+) passed.*/\1/' | paste -sd+ - | bc 2>/dev/null)"
    if [ "$code" = 0 ] && [ "${passed:-0}" -eq 0 ]; then
        failed=1
        echo "$machine: FAILED (no test ran) at $COMMIT; see $(kept $machine)"
    elif [ "$code" = 0 ]; then
        echo "$machine: passed ($passed tests) at $COMMIT"
    else
        failed=1
        echo "$machine: FAILED (exit $code) at $COMMIT; see $(kept $machine)"
        grep -E 'panicked|FAILED|^error|failed' "$LOGS/$machine.log" | head -12
    fi
done
# A working tree (-w) isn't a commit, so its skipped machines aren't owed; a run where every machine asked for is down
# says so, as its exit status alone would read as a pass.
for m in $DOWN; do
    if [ "${WORKTREE:-0}" = 1 ]; then echo "$m: skipped (down), working tree: nothing owed"
    else python3 "$SLOT" owe "$m" "$ROOT" || failed=1; fi
done
[ -n "$MACHINES" ] || echo "check.sh: every machine asked for is down: nothing ran"
exit $failed
