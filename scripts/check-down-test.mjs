// scripts/check.sh skips a machine marked down (`slot.py down`: reroute and don't hold work for a
// machine that stops answering), prints "<machine>: skipped (down), owed", records the owed check (`slot.py owe`) and
// passes if the machines that answer pass. Run on a throwaway repository with stand-ins for slot.py and mc-exec.
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const scripts = path.dirname(fileURLToPath(import.meta.url));

// The stand-in slot.py: run executes the command (a pooled one on its first lane not down, named in SLOT_LANE), down
// answers from $STUB_DOWN, owe prints and logs.
const slot = `import os, subprocess, sys
a = sys.argv[1:]
down = os.environ.get("STUB_DOWN", "").split()
if a[0] == "run":
    lanes = a[1].split("|")
    lane = ([l for l in lanes if l not in down] or lanes)[0]
    env = {**os.environ, "SLOT_LANE": lane} if len(lanes) > 1 else os.environ
    sys.exit(subprocess.call(a[a.index("--") + 1:], env=env))
if a[0] == "down":
    sys.exit(0 if a[1] in down else 1)
if a[0] == "owe":
    open(os.environ["LOG"], "a").write("owe %s %s\\n" % (a[1], os.path.realpath(a[2])))
    print("%s: skipped (down), owed" % a[1])
    sys.exit(0)
sys.exit(2)
`;
// The stand-in mc-exec: logs the machine, reports passing tests, fails on $FAIL_HOST.
const mcExec = `#!/bin/sh
echo "mc-exec $1" >>"$LOG"
[ "$1" = "$FAIL_HOST" ] && { echo "error: failed"; exit 1; }
echo "test result: ok. 3 passed; 0 failed"
echo "test stub ... ok"
echo "ok 1 - stub"
exit 0
`;

function check(machines, { down = "", failHost = "", pin = "", noSlot = false, lane = "" } = {}) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "check-down-test-"));
    try {
        const repo = path.join(dir, "repo"), home = path.join(dir, "home"), log = path.join(dir, "log");
        const write = (file, text, mode = 0o755) => { fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, text, { mode }); };
        for (const name of ["check.sh", "keep-failed-log.sh"]) {
            if (fs.existsSync(path.join(scripts, name))) write(path.join(repo, "scripts", name), fs.readFileSync(path.join(scripts, name)));
        }
        write(path.join(repo, "scripts/mc-exec"), mcExec);
        write(path.join(repo, ".gitignore"), ".build/\n");
        if (!noSlot) write(path.join(home, ".agents/library/owner-preferences/scripts/slot.py"), slot);
        const git = (...args) => spawnSync("git", ["-c", "user.name=t", "-c", "user.email=t@t", "-C", repo, ...args]);
        spawnSync("git", ["init", "-q", "-b", "main", repo]);
        git("add", "."); git("commit", "-qm", "base");
        const env = { ...process.env, HOME: home, PATH: `${path.join(repo, "scripts")}:${process.env.PATH}`, LOG: log, STUB_DOWN: down, FAIL_HOST: failHost };
        for (const name of Object.keys(env)) if (/(^|_)(LINUX|WINDOWS)_HOST$|^SLOT_/.test(name)) delete env[name];
        if (pin) env.MC_LINUX_HOST = pin;
        if (lane) env.SLOT_LANE = lane;
        const run = spawnSync("sh", [path.join(repo, "scripts/check.sh"), ...machines], { encoding: "utf8", env, cwd: repo });
        let calls = [];
        try { calls = [...new Set(fs.readFileSync(log, "utf8").trim().split("\n"))].sort(); } catch {}
        return { status: run.status, out: run.stdout + run.stderr, calls, repo: fs.realpathSync(repo) };
    } finally {
        fs.rmSync(dir, { recursive: true, force: true });
    }
}

test("Linux and Windows up: both run and pass, nothing is owed", () => {
    const r = check(["linux", "windows"]);
    assert.equal(r.status, 0, r.out);
    assert.match(r.out, /^linux: passed/m);
    assert.match(r.out, /^windows: passed/m);
    assert.deepEqual(r.calls, ["mc-exec linux", "mc-exec windows"]);
});

test("Windows down: skipped and owed, and the run passes on Linux", () => {
    const r = check(["linux", "windows"], { down: "windows" });
    assert.equal(r.status, 0, r.out);
    assert.match(r.out, /^linux: passed/m);
    assert.match(r.out, /^windows: skipped \(down\), owed$/m);
    assert.doesNotMatch(r.out, /^windows: (passed|FAILED)/m);
    assert.deepEqual(r.calls, ["mc-exec linux", `owe windows ${r.repo}`]);
});

test("Windows down and Linux failing: the run still fails", () => {
    const r = check(["linux", "windows"], { down: "windows", failHost: "linux" });
    assert.equal(r.status, 1, r.out);
    assert.match(r.out, /^linux: FAILED/m);
    assert.match(r.out, /^windows: skipped \(down\), owed$/m);
});

test("Linux worker down: the Linux run goes to linux-vm and nothing is owed", () => {
    const r = check(["linux", "windows"], { down: "linux" });
    assert.equal(r.status, 0, r.out);
    assert.match(r.out, /^linux: passed/m);
    assert.deepEqual(r.calls, ["mc-exec linux-vm", "mc-exec windows"]);
});

test("Linux pinned to the worker and it is down: skipped and owed, linux-vm is not used", () => {
    const r = check(["linux"], { down: "linux", pin: "linux" });
    assert.equal(r.status, 0, r.out);
    assert.match(r.out, /^linux: skipped \(down\), owed$/m);
    assert.deepEqual(r.calls, [`owe linux ${r.repo}`]);
});

test("Both down: nothing runs, both owed, the run passes", () => {
    const r = check(["linux", "windows"], { down: "linux linux-vm windows" });
    assert.equal(r.status, 0, r.out);
    assert.match(r.out, /^linux: skipped \(down\), owed$/m);
    assert.match(r.out, /^windows: skipped \(down\), owed$/m);
    assert.deepEqual(r.calls, [`owe linux ${r.repo}`, `owe windows ${r.repo}`]);
});

test("Only Linux asked for and it is down: nothing runs, it is owed, and the run says nothing ran", () => {
    const r = check(["linux"], { down: "linux linux-vm" });
    assert.equal(r.status, 0, r.out);
    assert.match(r.out, /^linux: skipped \(down\), owed$/m);
    assert.match(r.out, /nothing ran/);
    assert.deepEqual(r.calls, [`owe linux ${r.repo}`]);
});

test("Windows down with -w: skipped, and nothing is owed for a working tree", () => {
    const r = check(["-w", "linux", "windows"], { down: "windows" });
    assert.equal(r.status, 0, r.out);
    assert.match(r.out, /^linux: passed/m);
    assert.match(r.out, /^windows: skipped \(down\), working tree: nothing owed$/m);
    assert.deepEqual(r.calls, ["mc-exec linux"]);
});

test("Without slot.py, a lane left over from an outer slot run does not steer Linux", () => {
    const r = check(["linux"], { noSlot: true, lane: "mac" });
    assert.equal(r.status, 0, r.out);
    assert.deepEqual(r.calls, ["mc-exec linux"]);
});

test("Without slot.py, a stale linux-vm lane does not steer Linux either: MC_LINUX_HOST or linux stands", () => {
    const r = check(["linux"], { noSlot: true, lane: "linux-vm" });
    assert.equal(r.status, 0, r.out);
    assert.deepEqual(r.calls, ["mc-exec linux"]);
});

test("With slot.py, an outer lane in the environment is replaced by the lane the pool grants", () => {
    const r = check(["linux"], { lane: "mac", down: "linux" });
    assert.equal(r.status, 0, r.out);
    assert.deepEqual(r.calls, ["mc-exec linux-vm"]);
});
