// scripts/mutants.sh takes the Mac's slot a few mutants at a time, so whoever waits for it isn't held up for the
// whole run. Run here on a throwaway repository with a stand-in cargo and a stand-in slot.py:
//   node --test scripts/mutants-test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("./mutants.sh", import.meta.url));

// Lists MUTANTS mutants; a run reports its shard's mutants (every third one missed) and logs its arguments and the
// source it saw. The first run also edits the worktree, as a session may between two chunks.
const cargo = `#!/bin/sh
[ "$2" = --version ] && exit 0
case " $* " in *" --list "*) [ -n "$FAIL_LIST" ] && exit 1; i=0; while [ $i -lt $MUTANTS ]; do echo "m$i"; i=$((i+1)); done; exit 0 ;; esac
out= shard=0/1 skip= diff=
while [ $# -gt 0 ]; do
    case $1 in
        --output) out=$2; shift ;;
        --in-diff) diff=$2; shift ;;
        --shard) shard=$2; shift ;;
        --baseline) skip=$2; shift ;;
        --timeout) echo "timeout $2" >>"$LOG"; shift ;;
    esac
    shift
done
echo "run $shard baseline=\${skip:-run} source=$(cat src.rs)" >>"$LOG"
if [ -n "$WATCH" ]; then
    # Three oversized processes of this run: one in its copy of the tree, one built into a target folder outside it,
    # and one left without its parent in a process group of its own (as cargo-mutants gives each cargo it starts).
    copy="$WATCH/cargo-mutants-$(basename "$WORKTREE")-Ab12Cd.tmp"
    for hog in "$copy/big" "$WATCH/target/debug/deps/big" "$WATCH/orphan/late"; do
        mkdir -p "$(dirname "$hog")"
        echo 'echo $$ >"$0.pid"; while :; do sleep 1; done' >"$hog"
    done
    sh "$copy/big" & own=$!
    sh "$WATCH/target/debug/deps/big" & target=$!
    perl -e 'setpgrp; if (fork) { sleep 2; exit } exec "sh", $ARGV[0]' "$WATCH/orphan/late"
    : >"$WATCH/grown"
    sleep 3
    for pair in own:$own target:$target "orphan:$(cat "$WATCH/orphan/late.pid")"; do
        if kill -0 \${pair#*:} 2>/dev/null; then echo "\${pair%:*} alive" >>"$LOG"; kill -9 \${pair#*:}; else echo "\${pair%:*} killed" >>"$LOG"; fi
    done
fi
[ -n "$KILLTOP" ] && kill -KILL "$(cat "$WORKTREE/.build/mutants/run.pid")"
echo edited >"$WORKTREE/src.rs"
[ -n "$diff" ] && echo "diff $(grep -c '^+original' "$diff")" >>"$LOG"
if [ -n "$SECOND" ] && [ "\${shard%/*}" = 0 ]; then
    # The base moves up to HEAD (the branch got merged) and the script is started again in the same worktree.
    git -C "$WORKTREE" update-ref refs/heads/base HEAD
    sh "$WORKTREE/scripts/mutants.sh" >>"$LOG.second" 2>&1
    echo "second exit $?" >>"$LOG"
fi
[ "$shard" = "$FAIL_SHARD" ] && exit 4
mkdir -p "$out/mutants.out"
[ -z "$skip" ] && printf '{"outcomes":[{"scenario":"Baseline","phase_results":[{"phase":"Build","duration":9},{"phase":"Test","duration":40.2}]}]}' >"$out/mutants.out/outcomes.json"
if [ -n "$STOP" ]; then
    mkdir -p "$out/mutants.out"
    echo m0 >"$out/mutants.out/missed.txt"
    kill -TERM $PPID
    exec sleep 3
fi
k=\${shard%/*} n=\${shard#*/} i=0 code=0
while [ $i -lt $MUTANTS ]; do
    if [ $((i * n / MUTANTS)) = $k ]; then
        if [ $((i % 3)) = 0 ]; then echo "m$i" >>"$out/mutants.out/missed.txt"; code=2; else echo "m$i" >>"$out/mutants.out/caught.txt"; fi
    fi
    i=$((i+1))
done
exit $code
`;

// The real ps, but a shell running a script named "big" is shown as 8 GB, and one running "late" once $WATCH/grown is
// there: the watchdog sees oversized processes without any being made. The first listing after that fails. Without -ww
// it cuts its lines at COLUMNS, as Linux's ps does even into a pipe.
const ps = `#!/bin/sh
case "$2" in *rss=*) [ -f "$WATCH/grown" ] && [ ! -f "$WATCH/failed" ] && { : >"$WATCH/failed"; exit 1; } ;; esac
case "$*" in *ww*) width=1- ;; *) width=1-\${COLUMNS:-} ;; esac
/bin/ps "$@" | awk -v spec="$2" -v watch="$WATCH" -v grown="$([ -f "$WATCH/grown" ] && echo 1)" '
    BEGIN { n = split(spec, column, ","); for (i = 1; i <= n; i++) if (column[i] == "rss=") rss = i }
    rss && watch != "" && ($0 ~ /[ \\/]sh [^ ]*\\/big$/ || (grown && $0 ~ /[ \\/]sh [^ ]*\\/late$/)) { $rss = 8388608 }
    { print }' | cut -c"$width"
`;

const slot = `import os, subprocess, sys
log = os.environ["LOG"]
open(log, "a").write("take %s\\n" % sys.argv[sys.argv.index("--who") + 1])
if os.environ.get("ORPHAN"):  # the script is force-killed while this chunk still waits for the slot
    import signal, time
    os.kill(os.getppid(), signal.SIGKILL)
    time.sleep(0.5)
code = subprocess.call(sys.argv[sys.argv.index("--") + 1:])
open(log, "a").write("release\\n")
sys.exit(code)
`;

function mutants(count, { withSlot = true, branch = false, env = {}, then = null, before = () => {} } = {}) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "mc-mutants-test-"));
    try {
        // Named after its own temporary folder: a watchdog test running at the same time elsewhere must not match it.
        const repo = path.join(dir, path.basename(dir)), home = path.join(dir, "home"), log = path.join(dir, "log"), tmp = path.join(dir, "tmp");
        fs.mkdirSync(tmp);
        before(tmp, repo);
        const write = (file, text, mode) => { fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, text, { mode }); };
        write(path.join(repo, "scripts/mutants.sh"), fs.readFileSync(script));
        write(path.join(repo, "src.rs"), "original\n");
        write(path.join(home, ".cargo/bin/cargo"), cargo, 0o755);
        if (env.WATCH || env.COLUMNS) write(path.join(home, ".cargo/bin/ps"), ps, 0o755);
        if (withSlot) write(path.join(home, ".agents/library/herberts-preferences/scripts/slot.py"), slot);
        const git = (...args) => spawnSync("git", ["-C", repo, "-c", "user.name=t", "-c", "user.email=t@t", ...args]);
        spawnSync("git", ["init", "-q", repo]);
        if (branch) {
            // src.rs differs from the branch "base", and the chunks must still see "original".
            write(path.join(repo, "src.rs"), "before\n");
            write(path.join(repo, ".gitignore"), ".build/\n");
            git("add", ".gitignore", "src.rs", "scripts/mutants.sh"); git("commit", "-qm", "base"); git("branch", "base");
            write(path.join(repo, "src.rs"), "original\n"); git("commit", "-qam", "change");
        }
        const clean = { ...process.env, HOME: home, LOG: log, TMPDIR: tmp, MUTANTS: String(count), WORKTREE: repo, FAIL_SHARD: "", FAIL_LIST: "", SECOND: "", STOP: "", ORPHAN: "", WATCH: "", KILLTOP: "", MUTANTS_BASE: "base", ...env };
        for (const name of ["SLOT_HELD", "MUTANTS_CHUNK", "MUTANTS_JOBS"]) if (!(name in env)) delete clean[name];
        const start = (vars) => spawnSync("sh", [path.join(repo, "scripts/mutants.sh"), ...(branch ? [] : ["--all"])], { encoding: "utf8", env: vars });
        const snapshots = () => fs.readdirSync(tmp).filter((name) => name.startsWith("mc-mutants.")).sort();
        const run = start(clean);
        const left = snapshots();
        const again = then && start({ ...clean, ...then });
        const read = (file) => { try { return fs.readFileSync(file, "utf8").trim().split("\n"); } catch { return []; } };
        return {
            name: path.basename(repo), status: run.status, out: run.stdout + run.stderr, log: read(log), left,
            againStatus: again?.status, againLeft: then ? snapshots() : undefined,
            memory: read(path.join(repo, ".build/mutants/memory.log")),
            caught: read(path.join(repo, ".build/mutants/mutants.out/caught.txt")),
            missed: read(path.join(repo, ".build/mutants/mutants.out/missed.txt")),
        };
    } finally {
        fs.rmSync(dir, { recursive: true, force: true });
    }
}

const posix = { skip: process.platform === "win32" };

test("a long run releases the slot after every chunk and loses no results", posix, () => {
    const r = mutants(12);
    assert.equal(r.status, 0, r.out);
    assert.deepEqual(r.log.map((l) => l.split(" ")[0]).filter((w) => w !== "timeout"),
        ["take", "run", "release", "take", "run", "release", "take", "run", "release"], r.log.join("\n"));
    assert.equal(r.caught.length + r.missed.length, 12);
    assert.equal(new Set([...r.caught, ...r.missed]).size, 12);
    assert.match(r.out, /8 caught, 4 missed, 0 timed out, 0 unviable/);
});

test("later chunks skip the baseline, keep its timeout, and test the source the run started with", posix, () => {
    const r = mutants(12);
    const runs = r.log.filter((l) => l.startsWith("run "));
    assert.deepEqual(runs, ["run 0/3 baseline=run source=original", "run 1/3 baseline=skip source=original", "run 2/3 baseline=skip source=original"]);
    assert.deepEqual(r.log.filter((l) => l.startsWith("timeout ")), ["timeout 121", "timeout 121"]);
});

test("a failing chunk stops the run and keeps the results before it", posix, () => {
    const r = mutants(12, { env: { FAIL_SHARD: "1/3" } });
    assert.equal(r.status, 1, r.out);
    assert.equal(r.caught.length + r.missed.length, 4);
    assert.equal(r.log.filter((l) => l.startsWith("run ")).length, 2);
});

test("without slot.py, or inside a slot already, it is one run", posix, () => {
    for (const options of [{ withSlot: false }, { env: { SLOT_HELD: "1" } }]) {
        const r = mutants(12, options);
        assert.equal(r.status, 0, r.out);
        assert.deepEqual(r.log, ["run 0/1 baseline=run source=original"]);
        assert.equal(r.caught.length + r.missed.length, 12);
    }
});

test("nothing to mutate takes no slot", posix, () => {
    const r = mutants(0);
    assert.equal(r.status, 0, r.out);
    assert.deepEqual(r.log, []);
});

test("a second run in the same worktree is refused and changes nothing", posix, () => {
    const r = mutants(12, { branch: true, env: { SECOND: "1" } });
    assert.equal(r.status, 0, r.out);
    assert.deepEqual(r.log.filter((l) => l.startsWith("second ")), ["second exit 2"]);
    assert.deepEqual(r.log.filter((l) => l.startsWith("diff ")), ["diff 1", "diff 1", "diff 1"], r.log.join("\n"));
});

test("a second run is refused too where COLUMNS would cut the first one's command short", posix, () => {
    const r = mutants(12, { branch: true, env: { SECOND: "1", COLUMNS: "20" } });
    assert.equal(r.status, 0, r.out);
    assert.deepEqual(r.log.filter((l) => l.startsWith("second ")), ["second exit 2"]);
});

test("a stopped single run leaves what it found in mutants.out", posix, () => {
    const r = mutants(12, { env: { SLOT_HELD: "1", STOP: "1" } });
    assert.notEqual(r.status, 0, r.out);
    assert.deepEqual(r.missed, ["m0"]);
});

test("a chunk still queued when the script is force-killed never runs", posix, () => {
    const r = mutants(12, { env: { ORPHAN: "1" } });
    assert.deepEqual(r.log.filter((l) => l.startsWith("run ")), [], r.log.join("\n"));
});

test("MUTANTS_OUT moves the results", posix, () => {
    const out = fs.mkdtempSync(path.join(os.tmpdir(), "mc-mutants-out-"));
    try {
        const r = mutants(4, { env: { MUTANTS_OUT: out } });
        assert.equal(r.status, 0, r.out);
        assert.equal(r.caught.length + r.missed.length, 0);
        assert.ok(fs.existsSync(path.join(out, "mutants.out/caught.txt")));
    } finally {
        fs.rmSync(out, { recursive: true, force: true });
    }
});

test("messages name the folder MUTANTS_OUT moved the results to", posix, () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "mc-mutants-said-"));
    try {
        const out = path.join(dir, "out"), env = { MUTANTS_OUT: out, SLOT_HELD: "1" };
        for (const [more, file] of [[{ FAIL_LIST: "1" }, "run.log"], [{ FAIL_SHARD: "0/1" }, "mutants.out"], [{ WATCH: path.join(dir, "watch") }, "memory.log"]]) {
            const r = mutants(3, { env: { ...env, ...more } });
            assert.ok(r.out.includes(path.join(out, file)), r.out);
            assert.ok(!r.out.includes(".build/mutants"), r.out);
        }
    } finally {
        fs.rmSync(dir, { recursive: true, force: true });
    }
});

test("a relative MUTANTS_OUT keeps the results", posix, () => {
    const name = "mc-mutants-rel-" + process.pid;
    const out = path.join(process.cwd(), name);
    try {
        const r = mutants(4, { env: { MUTANTS_OUT: name } });
        assert.equal(r.status, 0, r.out);
        assert.match(r.out, /2 caught, 2 missed/, r.out);
    } finally {
        fs.rmSync(out, { recursive: true, force: true });
    }
});

const running = (pid) => /^[^Z]/.test(spawnSync("ps", ["-o", "stat=", "-p", String(pid)], { encoding: "utf8" }).stdout.trim());
const idle = (file) => {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, "while :; do sleep 1; done\n");
    return spawn("sh", [file], { stdio: "ignore" });
};

test("the memory watchdog kills this run's processes wherever they are, and not a same-named checkout's", posix, () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "mc-mutants-watch-"));
    let other, alive;
    try {
        const r = mutants(3, { env: { SLOT_HELD: "1", WATCH: dir }, before: (tmp, repo) => {
            // Oversized and named like this run's copy, but another run's: a checkout of the same name elsewhere.
            other = idle(path.join(dir, "elsewhere", `cargo-mutants-${path.basename(repo)}-Zz99Zz.tmp`, "big"));
        } });
        alive = running(other.pid);
        assert.equal(r.status, 0, r.out);
        assert.deepEqual(r.log.filter((l) => /^(own|target|orphan) /.test(l)), ["own killed", "target killed", "orphan killed"], r.log.join("\n"));
        assert.ok(alive, r.memory.join("\n"));
        assert.equal(r.memory.length, 3, r.memory.join("\n"));
        assert.match(r.out, /3 process\(es\) killed above 4 GB/);
    } finally {
        other?.kill("SIGKILL");
        fs.rmSync(dir, { recursive: true, force: true });
    }
});

test("a setting that isn't a whole number is named, and nothing runs", posix, () => {
    const bad = [["MUTANTS_MEM_GB", "4.5"], ["MUTANTS_MEM_GB", "four"], ["MUTANTS_MEM_GB", "08"], ["MUTANTS_CHUNK", "2.5"], ["MUTANTS_CHUNK", "0"], ["MUTANTS_JOBS", "two"], ["MUTANTS_JOBS", "0"]];
    for (const [name, value] of bad) {
        const r = mutants(12, { env: { [name]: value } });
        assert.equal(r.status, 2, `${name}=${value}: ${r.out}`);
        assert.ok(r.out.startsWith(`mutants: ${name} must be a whole number`) && r.out.includes(`"${value}"`), `${name}=${value}: ${r.out}`);
        assert.deepEqual(r.log, [], `${name}=${value}`);
    }
});

test("a run.pid whose pid another program has taken doesn't refuse a run", posix, () => {
    let other;
    try {
        const r = mutants(3, { env: { SLOT_HELD: "1" }, before: (tmp, repo) => {
            other = spawn("sleep", ["30"], { stdio: "ignore" });
            fs.mkdirSync(path.join(repo, ".build/mutants"), { recursive: true });
            fs.writeFileSync(path.join(repo, ".build/mutants/run.pid"), `${other.pid}\n`);
        } });
        assert.equal(r.status, 0, r.out);
        assert.equal(r.caught.length + r.missed.length, 3);
    } finally {
        other?.kill("SIGKILL");
    }
});

test("snapshots named the old way go once a day old, unless in use or not a copy of the tree", posix, () => {
    const gone = "mc-mutants.Ab12Cd", fresh = "mc-mutants.Ef34Gh", used = "mc-mutants.Ij56Kl", other = "mc-mutants.backup";
    const twoDaysAgo = new Date(Date.now() - 2 * 86400e3);
    let chunk;
    try {
        const r = mutants(3, { env: { SLOT_HELD: "1" }, before: (tmp) => {
            for (const name of [gone, fresh]) {
                fs.mkdirSync(path.join(tmp, name, "repo/scripts"), { recursive: true });
                fs.writeFileSync(path.join(tmp, name, "repo/scripts/mutants.sh"), "");
            }
            chunk = idle(path.join(tmp, used, "repo/scripts/mutants.sh"));
            fs.mkdirSync(path.join(tmp, other));
            for (const name of [gone, used, other]) fs.utimesSync(path.join(tmp, name), twoDaysAgo, twoDaysAgo);
        } });
        assert.equal(r.status, 0, r.out);
        assert.deepEqual(r.left, [fresh, used, other]);
    } finally {
        chunk?.kill("SIGKILL");
    }
});

test("the next run removes the snapshot a killed run left behind, and leaves a live run's and other folders alone", posix, () => {
    const live = `mc-mutants.${process.pid}.Ab12Cd`, other = "mc-mutants.backup.d";
    const r = mutants(12, { env: { KILLTOP: "1" }, then: { KILLTOP: "" }, before: (tmp) => { fs.mkdirSync(path.join(tmp, live)); fs.mkdirSync(path.join(tmp, other)); } });
    assert.equal(r.left.length, 3, r.left.join(" "));
    assert.equal(r.againStatus, 0);
    assert.deepEqual(r.againLeft, [live, other]);
});

test("a snapshot whose run has gone but a chunk still uses is left alone", posix, () => {
    // 99999 is above the Mac's highest pid, so its run is gone; the chunk left running from it still reads the copy.
    const used = "mc-mutants.99999.Ab12Cd";
    let chunk;
    try {
        const r = mutants(3, { env: { SLOT_HELD: "1" }, before: (tmp) => {
            const hog = path.join(tmp, used, "repo/scripts/mutants.sh");
            fs.mkdirSync(path.dirname(hog), { recursive: true });
            fs.writeFileSync(hog, "while :; do sleep 1; done\n");
            chunk = spawn("sh", [hog], { stdio: "ignore" });
        } });
        assert.equal(r.status, 0, r.out);
        assert.deepEqual(r.left, [used]);
    } finally {
        chunk?.kill("SIGKILL");
    }
});
