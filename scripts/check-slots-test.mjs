// scripts/check.sh runs each machine's work inside that machine's slot (`slot.py run mac|linux|windows`), so a check
// queues behind another session's run on the same machine (a mutation run on Windows failed two checks beside it,
// 2026-12-06) instead of running beside it. Run on a throwaway repository with stand-ins for slot.py, mc-exec and the
// Mac's tools, each of which logs the slot it ran in.
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const scripts = path.dirname(fileURLToPath(import.meta.url));

// The stand-in slot.py: run logs its resource and options and runs the command with SLOT_RES set (and for a pooled
// resource SLOT_LANE: $STUB_LANE, else its first lane); nothing is down.
const slot = `import os, subprocess, sys
a = sys.argv[1:]
if a[0] == "run":
    cut = a.index("--")
    open(os.environ["LOG"], "a").write("slot %s\\n" % " ".join(a[1:cut]))
    lanes = a[1].split("|")
    env = {**os.environ, "SLOT_RES": lanes[0] if len(lanes) == 1 else os.environ.get("STUB_LANE") or lanes[0]}
    if len(lanes) > 1: env["SLOT_LANE"] = env["SLOT_RES"]
    sys.exit(subprocess.call(a[cut + 1:], env=env))
if a[0] == "down":
    sys.exit(1)
sys.exit(2)
`;
// A stand-in tool: logs its name, first word and slot, and reports a passing test.
const tool = (name) => `#!/bin/sh
echo "${name} \${1:-} in \${SLOT_RES:-none}" >>"$LOG"
[ -n "\${FAIL_HOST:-}" ] && [ "\${1:-}" = "$FAIL_HOST" ] && { echo "error: failed"; exit 1; }
echo "test result: ok. 3 passed; 0 failed"
exit 0
`;

function check(args, failHost = "", extra = {}) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "check-slots-test-"));
    try {
        const repo = path.join(dir, "repo"), home = path.join(dir, "home"), bin = path.join(dir, "bin"), log = path.join(dir, "log");
        const write = (file, text, mode = 0o755) => { fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, text, { mode }); };
        for (const name of ["check.sh", "keep-failed-log.sh"]) write(path.join(repo, "scripts", name), fs.readFileSync(path.join(scripts, name)));
        write(path.join(repo, "scripts/mc-exec"), tool("mc-exec"));
        write(path.join(repo, "scripts/place-test.sh"), tool("place-test"));
        write(path.join(repo, "scripts/notices.py"), tool("notices"));
        for (const name of ["node", "cargo", "gitleaks"]) write(path.join(bin, name), tool(name));
        write(path.join(repo, ".gitignore"), ".build/\n");
        write(path.join(home, ".agents/library/owner-preferences/scripts/slot.py"), slot);
        const git = (...a) => spawnSync("git", ["-c", "user.name=t", "-c", "user.email=t@t", "-C", repo, ...a]);
        spawnSync("git", ["init", "-q", "-b", "main", repo]);
        git("add", "."); git("commit", "-qm", "base");
        const env = { ...process.env, HOME: home, PATH: `${bin}:${path.join(repo, "scripts")}:${process.env.PATH}`, LOG: log, FAIL_HOST: failHost };
        for (const name of Object.keys(env)) if (/(^|_)(LINUX|WINDOWS)_HOST$|^SLOT_|^STUB_/.test(name)) delete env[name];
        Object.assign(env, extra);
        const run = spawnSync("sh", [path.join(repo, "scripts/check.sh"), ...args], { encoding: "utf8", env, cwd: repo });
        let lines = [];
        try { lines = fs.readFileSync(log, "utf8").trim().split("\n"); } catch {}
        return { status: run.status, out: run.stdout + run.stderr, lines };
    } finally {
        fs.rmSync(dir, { recursive: true, force: true });
    }
}

test("every machine's work runs inside its own slot, the Mac's with a memory reserve", () => {
    const r = check([]);
    assert.equal(r.status, 0, r.out);
    for (const m of ["mac", "linux", "windows"]) assert.match(r.out, new RegExp(`^${m}: passed`, "m"));
    const slots = r.lines.filter((l) => l.startsWith("slot ")).sort();
    assert.equal(slots.length, 3, r.lines.join("\n"));
    assert.match(slots[0], /^slot linux\|linux-vm --who check\.sh /);
    assert.match(slots[1], /^slot mac --gb [1-9][0-9]* --who check\.sh /);
    assert.match(slots[2], /^slot windows --who check\.sh /);
    // The Mac's tests and every Master Control call, the Windows clean-up included, run in their machine's slot.
    const mcExec = r.lines.filter((l) => l.startsWith("mc-exec "));
    assert.ok(mcExec.length >= 5, r.lines.join("\n"));
    for (const l of mcExec) assert.match(l, /^mc-exec (linux in linux|windows in windows)$/);
    for (const name of ["place-test ", "node --test", "cargo test", "cargo clippy"]) {
        assert.ok(r.lines.includes(`${name} in mac`), `${name} ran outside the mac slot:\n${r.lines.join("\n")}`);
    }
});

test("security runs outside the slots: it is light and needs no machine to itself", () => {
    const r = check(["mac"]);
    assert.equal(r.status, 0, r.out);
    assert.match(r.out, /^security: passed/m);
    assert.ok(r.lines.includes("gitleaks detect in none"), r.lines.join("\n"));
    assert.ok(r.lines.includes("cargo audit in none"), r.lines.join("\n"));
});

test("a failing machine still fails the run through its slot", () => {
    const r = check(["linux"], "linux");
    assert.equal(r.status, 1, r.out);
    assert.match(r.out, /^linux: FAILED/m);
    assert.deepEqual(r.lines.filter((l) => l.startsWith("slot ")).map((l) => l.split(" ")[1]), ["linux|linux-vm"]);
});

test("the Linux run takes linux or linux-vm and goes to the lane it was given", () => {
    const r = check(["linux"], "", { STUB_LANE: "linux-vm" });
    assert.equal(r.status, 0, r.out);
    assert.match(r.out, /^linux: passed/m);
    const mcExec = r.lines.filter((l) => l.startsWith("mc-exec "));
    assert.ok(mcExec.length >= 2, r.lines.join("\n"));
    for (const l of mcExec) assert.equal(l, "mc-exec linux-vm in linux-vm");
});

test("a set MC_LINUX_HOST pins the Linux run to that machine and its own slot", () => {
    for (const [pin, res] of [["linux", "linux"], ["linux-vm", "linux-vm"], ["other-linux", "linux"]]) {
        const r = check(["linux"], "", { MC_LINUX_HOST: pin });
        assert.equal(r.status, 0, r.out);
        assert.deepEqual(r.lines.filter((l) => l.startsWith("slot ")).map((l) => l.split(" ")[1]), [res], pin);
        for (const l of r.lines.filter((l) => l.startsWith("mc-exec "))) assert.equal(l, `mc-exec ${pin} in ${res}`);
    }
});
