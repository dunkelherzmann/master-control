// scripts/mutants.sh takes the Mac's slot a few mutants at a time, so whoever waits for it isn't held up for the
// whole run. Run here on a throwaway repository with a stand-in cargo and a stand-in slot.py:
//   node --test scripts/mutants-test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("./mutants.sh", import.meta.url));

// Lists MUTANTS mutants; a run reports its shard's mutants (every third one missed) and logs its arguments and the
// source it saw. The first run also edits the worktree, as a session may between two chunks.
const cargo = `#!/bin/sh
[ "$2" = --version ] && exit 0
case " $* " in *" --list "*) i=0; while [ $i -lt $MUTANTS ]; do echo "m$i"; i=$((i+1)); done; exit 0 ;; esac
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

const slot = `import os, subprocess, sys
log = os.environ["LOG"]
open(log, "a").write("take %s\\n" % sys.argv[sys.argv.index("--who") + 1])
code = subprocess.call(sys.argv[sys.argv.index("--") + 1:])
open(log, "a").write("release\\n")
sys.exit(code)
`;

function mutants(count, { withSlot = true, branch = false, env = {} } = {}) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "mc-mutants-test-"));
    try {
        const repo = path.join(dir, "repo"), home = path.join(dir, "home"), log = path.join(dir, "log");
        const write = (file, text, mode) => { fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, text, { mode }); };
        write(path.join(repo, "scripts/mutants.sh"), fs.readFileSync(script));
        write(path.join(repo, "src.rs"), "original\n");
        write(path.join(home, ".cargo/bin/cargo"), cargo, 0o755);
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
        const clean = { ...process.env, HOME: home, LOG: log, MUTANTS: String(count), WORKTREE: repo, FAIL_SHARD: "", SECOND: "", STOP: "", MUTANTS_BASE: "base", ...env };
        for (const name of ["SLOT_HELD", "MUTANTS_CHUNK", "MUTANTS_JOBS"]) if (!(name in env)) delete clean[name];
        const run = spawnSync("sh", [path.join(repo, "scripts/mutants.sh"), ...(branch ? [] : ["--all"])], { encoding: "utf8", env: clean });
        const read = (file) => { try { return fs.readFileSync(file, "utf8").trim().split("\n"); } catch { return []; } };
        return {
            status: run.status, out: run.stdout + run.stderr, log: read(log),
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

test("a stopped single run leaves what it found in mutants.out", posix, () => {
    const r = mutants(12, { env: { SLOT_HELD: "1", STOP: "1" } });
    assert.notEqual(r.status, 0, r.out);
    assert.deepEqual(r.missed, ["m0"]);
});
