#!/bin/sh
# Mutation testing with cargo-mutants on the Rust core: changes the code in small ways (a `+` to `-`,
# a function body to `Default::default()`) and checks that some test fails. A "missed" mutant is code
# the tests don't really check. Reports only; it doesn't block a merge.
#
#   scripts/mutants.sh            mutants in what this branch changes against BASE
#   scripts/mutants.sh --all      every mutant in the core (slow)
#   scripts/mutants.sh -f FILE    mutants in one file (path relative to the repo root)
#
# MUTANTS_BASE and MUTANTS_JOBS override the base branch and the number of parallel jobs (1 unless set).
# MUTANTS_MEM_GB (4) caps the memory of each build or test process of the run: a mutant can make a test allocate
# without end, so a watchdog kills any process the run started that goes above it and logs it in
# .build/mutants/memory.log; a killed test counts as caught.
# On Herbert's Mac the run takes the mac slot MUTANTS_CHUNK mutants at a time (5) and queues again after each chunk,
# so whoever waits for the slot goes next instead of after the whole run. The chunks test a copy of the tree taken
# at the start: edits made meanwhile don't reach them.
# Results: .build/mutants/mutants.out/ (missed.txt, caught.txt, timeout.txt), filled chunk by chunk; each chunk's own
# logs are in .build/mutants/chunks/ (MUTANTS_OUT moves .build/mutants). Needs `cargo install --locked cargo-mutants`.
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SLOT="$HOME/.agents/library/herberts-preferences/scripts/slot.py"
PACKAGE="mc-core"
PATH="$HOME/.cargo/bin:$PATH"
cd "$ROOT" || exit 2

# NAME VALUE LEAST: stops unless VALUE is a whole number, LEAST or more (no leading zero: the shell reads it as octal).
whole() {
    case $2 in
        *[!0-9]*|0?*) ;;
        *) [ "$2" -ge "$3" ] && return 0 ;;
    esac
    echo "mutants: $1 must be a whole number, $3 or more, not \"$2\""
    exit 2
}
whole MUTANTS_MEM_GB "${MUTANTS_MEM_GB:-4}" 0
whole MUTANTS_CHUNK "${MUTANTS_CHUNK:-5}" 1
whole MUTANTS_JOBS "${MUTANTS_JOBS:-1}" 1

# A chunk whose script was force-killed (its trap never ran) must not run on, or start once its slot comes.
orphaned() { [ -n "${MUTANTS_OWNER:-}" ] && ! kill -0 "$MUTANTS_OWNER" 2>/dev/null; }

# DIR ARGS...: one cargo-mutants run of this tree, results and logs in DIR, no process it starts above the cap.
cargo_run() {
    dir=$1
    shift
    orphaned && return 143
    mkdir -p "$dir"
    : >"$dir/memory.log"
    # One job by default: each job copies the tree and runs the tests, and parallel jobs beside other heavy runs
    # can take the Mac past the 24 GB Herbert allows them.
    cargo mutants --package "$PACKAGE" --output "$dir" --no-shuffle --jobs "${MUTANTS_JOBS:-1}" "$@" >"$dir/run.log" 2>&1 &
    run=$!
    trap 'kill "$run" 2>/dev/null; wait "$run" 2>/dev/null; exit 143' INT TERM HUP
    cap=$(( ${MUTANTS_MEM_GB:-4} * 1048576 ))
    # The run's processes are those descended from it, whatever their commands name (a target folder outside the copy
    # of the tree, a checkout elsewhere with the same folder name), and those left without their parent in a process
    # group a descendant had (cargo-mutants gives each cargo it starts its own). The run's own group is also its
    # caller's, so it isn't one of them; a group is forgotten once empty, so a reused number isn't taken for it.
    groups=" "
    while kill -0 "$run" 2>/dev/null; do
        orphaned && kill "$run" 2>/dev/null
        seen="$(ps -axwwo pid=,ppid=,pgid=,rss=,command= | RUN="$run" GROUPS_SEEN="$groups" CAP="$cap" awk '
            { parent[$1] = $2; group[$1] = $3; rss[$1] = $4; line[$1] = $0 }
            END {
                run = ENVIRON["RUN"]
                if (!(run in parent)) exit # a failed listing: keep the groups known so far
                n = split(ENVIRON["GROUPS_SEEN"], g, " ")
                for (i = 1; i <= n; i++) known[g[i]] = 1
                for (p in parent) {
                    q = p
                    for (depth = 0; depth < 64 && (q in parent) && q != run; depth++) q = parent[q]
                    if (p != run && q == run) {
                        ours[p] = 1
                        if ((run in group) && group[p] != group[run] && group[p] > 1) known[group[p]] = 1
                    }
                }
                for (p in parent) if (group[p] in known) { ours[p] = 1; live[group[p]] = 1 }
                kept = " "
                for (i in live) kept = kept i " "
                print "groups" kept
                for (p in ours) if (rss[p] > ENVIRON["CAP"] + 0) {
                    cmd = line[p]
                    sub(/^ *[0-9]+ +[0-9]+ +[0-9]+ +[0-9]+ +/, "", cmd)
                    print p, rss[p], cmd
                }
            }')"
        while read -r pid kb cmd; do
            case $pid in
                groups) groups=" $kb $cmd " ;;
                ?*) kill -9 "$pid" 2>/dev/null &&
                    echo "$(date '+%H:%M:%S') killed $pid at $(( kb / 1048576 )) GB: $(printf '%s' "$cmd" | cut -c1-200)" >>"$dir/memory.log" ;;
            esac
        done <<LIST
$seen
LIST
        sleep 1
    done
    wait "$run"
}

# One chunk, run again by this script under slot.py from the copy of the tree.
if [ "${1:-}" = --chunk ]; then
    shift
    cargo_run "$@"
    exit
fi

BASE="${MUTANTS_BASE:-main}"
OUT="${MUTANTS_OUT:-$ROOT/.build/mutants}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)" || exit 2 # absolute: the chunks run from the copy of the tree
R="$OUT/mutants.out"
if ! cargo mutants --version >/dev/null 2>&1; then
    echo "mutants: cargo-mutants isn't installed; run: cargo install --locked cargo-mutants"
    exit 2
fi
# Claimed before anything is written in $OUT: a second run must leave the first one's diff and results alone.
# The pid counts only while it is still this script: after a force-killed run another program can get the number.
owner="$(cat "$OUT/run.pid" 2>/dev/null)"
if [ -n "$owner" ] && kill -0 "$owner" 2>/dev/null && ps -ww -p "$owner" -o command= | grep -q 'mutants\.sh'; then
    echo "mutants: a run is already going in this worktree (pid $owner); wait for it or stop it"
    exit 2
fi
echo $$ >"$OUT/run.pid"
# A run killed with SIGKILL can't remove its snapshot (below): remove those whose run has gone and that nothing uses.
in_use() { ps -axwwo command= | OLD="/${1##*/}/" awk 'index($0, ENVIRON["OLD"]) { found = 1 } END { exit !found }'; }
for old in "${TMPDIR:-/tmp}"/mc-mutants.*.*; do
    [ -d "$old" ] || continue
    owner="${old##*/mc-mutants.}"
    owner="${owner%%.*}"
    case $owner in ""|*[!0-9]*) continue ;; esac # not a run's snapshot
    kill -0 "$owner" 2>/dev/null && continue
    in_use "$old" || rm -rf "$old" 2>/dev/null
done
# Snapshots from before they carried a pid (mc-mutants.XXXXXX) don't say whose they are: one goes when it holds a copy
# of the tree, is over a day old and nothing uses it.
for old in "${TMPDIR:-/tmp}"/mc-mutants.??????; do
    case ${old##*/mc-mutants.} in *[!A-Za-z0-9]*) continue ;; esac
    for copy in "$old"/*/scripts/mutants.sh; do
        [ -f "$copy" ] && [ -n "$(find "$old" -maxdepth 0 -mmin +1440)" ] && ! in_use "$old" && rm -rf "$old" 2>/dev/null
    done
done
SNAPSHOT=""
child=""
pending=""
# Adds a chunk's results and logs to the run's: after each chunk, and on the way out of a stopped one.
collect() {
    [ -n "$pending" ] || return 0
    for list in caught missed timeout unviable; do
        [ -f "$pending/mutants.out/$list.txt" ] && cat "$pending/mutants.out/$list.txt" >>"$R/$list.txt"
    done
    [ -f "$pending/run.log" ] && cat "$pending/run.log" >>"$OUT/run.log"
    [ -f "$pending/memory.log" ] && cat "$pending/memory.log" >>"$OUT/memory.log"
    pending=""
}
trap 'collect; rm -rf "$OUT/run.pid" ${SNAPSHOT:+"$SNAPSHOT"}' EXIT
trap '[ -n "$child" ] && kill "$child" 2>/dev/null && wait "$child" 2>/dev/null; exit 130' INT TERM HUP
case "${1:-}" in
    --all) shift ;;
    -f) ;;
    *)
        git diff "$BASE"...HEAD -- '*.rs' >"$OUT/branch.diff"
        if [ ! -s "$OUT/branch.diff" ]; then
            echo "mutants: no Rust changes against $BASE"
            exit 0
        fi
        set -- --in-diff "$OUT/branch.diff" "$@" ;;
esac
if ! listed="$(cargo mutants --package "$PACKAGE" --list "$@" 2>"$OUT/run.log")"; then
    echo "mutants: cargo-mutants couldn't list the mutants; see .build/mutants/run.log"
    tail -5 "$OUT/run.log"
    exit 1
fi
total=$(printf '%s' "$listed" | grep -c .)
rm -rf "$R" "$R.old" "$OUT/chunks"
if [ "$total" = 0 ]; then
    echo "mutants: nothing to mutate in $PACKAGE's changes"
    exit 0
fi
mkdir -p "$R"
: >"$OUT/run.log"
: >"$OUT/memory.log"

# Chunks only where there is a slot to give back; a caller that holds one already gets a single run.
chunks=1
if [ -z "${SLOT_HELD:-}" ] && [ -f "$SLOT" ]; then
    size="${MUTANTS_CHUNK:-5}"
    chunks=$(( (total + size - 1) / size ))
    # Named after this run's pid, so a later run can tell when it's gone.
    SNAPSHOT="$(mktemp -d "${TMPDIR:-/tmp}/mc-mutants.$$.XXXXXX")" || exit 2
    tree="$SNAPSHOT/$(basename "$ROOT")"
    mkdir "$tree"
    # What cargo-mutants would copy: tracked and new files, not ignored ones.
    git ls-files -z --cached --others --exclude-standard | perl -0 -ne 'chomp; print "$_\0" if -e || -l' |
        tar --null -T - -cf - | tar -xf - -C "$tree"
    [ -f "$tree/scripts/mutants.sh" ] || { echo "mutants: couldn't copy the tree to $tree"; exit 1; }
    branch="$(git branch --show-current)"
fi

timeout=""
k=0
while [ "$k" -lt "$chunks" ]; do
    dir="$OUT/chunks/$k"
    pending=$dir
    # The first chunk tests the unchanged tree and sets the time limit; the later ones reuse its limit.
    if [ -n "$timeout" ]; then limit="--baseline skip --timeout $timeout"; else limit="--timeout-multiplier 3"; fi
    if [ -n "$SNAPSHOT" ]; then
        # shellcheck disable=SC2086
        SLOT_HELD=1 MUTANTS_OWNER=$$ python3 "$SLOT" run mac --gb $(( ${MUTANTS_JOBS:-1} * 4 )) --who "mutants.sh $branch $(( k + 1 ))/$chunks" -- \
            sh "$tree/scripts/mutants.sh" --chunk "$dir" --shard "$k/$chunks" $limit "$@" &
        child=$!
        wait "$child"
        code=$?
        child=""
    else
        # shellcheck disable=SC2086
        cargo_run "$dir" --shard 0/1 $limit "$@"
        code=$?
    fi
    collect
    # cargo-mutants exits 2 when mutants were missed and 3 on timeouts; that's a report, not a failure.
    case $code in
        0|2|3) ;;
        *)
            echo "mutants: cargo-mutants failed (exit $code) in chunk $(( k + 1 ))/$chunks; the earlier chunks' results are in .build/mutants/mutants.out; see .build/mutants/run.log"
            tail -5 "$OUT/run.log"
            exit 1 ;;
    esac
    if [ "$k" = 0 ] && [ "$chunks" -gt 1 ]; then
        # cargo-mutants' own rule: three times the baseline's test time, at least 20 s. Unread, every chunk runs it.
        timeout="$(python3 -I -c 'import json, math, sys
for o in json.load(open(sys.argv[1]))["outcomes"]:
    if o["scenario"] == "Baseline":
        print(max(20, math.ceil(3 * sum(p["duration"] for p in o["phase_results"] if p["phase"] == "Test"))))' \
            "$dir/mutants.out/outcomes.json" 2>/dev/null)"
    fi
    k=$(( k + 1 ))
done

[ -s "$OUT/memory.log" ] && echo "mutants: $(grep -c . "$OUT/memory.log") process(es) killed above ${MUTANTS_MEM_GB:-4} GB; see .build/mutants/memory.log"
count() { n=$(grep -c . "$R/$1" 2>/dev/null); echo "${n:-0}"; }
echo "mutants: $(count caught.txt) caught, $(count missed.txt) missed, $(count timeout.txt) timed out, $(count unviable.txt) unviable"
[ -s "$R/missed.txt" ] && sed 's/^/    missed: /' "$R/missed.txt" | head -20
exit 0
