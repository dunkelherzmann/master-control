// scripts/keep-failed-log.sh, which scripts/check.sh runs for each machine that failed: the next run overwrites
// .build/check/<machine>.log, so a failed run's log is copied to .build/check/failed/ first and its path printed
// (master-control's first Windows panic was lost to a re-run, 2026-12-05). Run by check.sh on the Mac:
//   node --test scripts/keep-failed-log-test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("./keep-failed-log.sh", import.meta.url));
const checkSh = fileURLToPath(new URL("./check.sh", import.meta.url));

function withLogs(fn) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "mc-keep-failed-log-"));
    try {
        return fn(dir);
    } finally {
        fs.rmSync(dir, { recursive: true });
    }
}
const keep = (...args) => spawnSync("sh", [script, ...args], { encoding: "utf8" });

test("a failed log is copied under failed/ with the machine, time and commit, and its path printed", () =>
    withLogs((dir) => {
        const log = path.join(dir, "windows.log");
        fs.writeFileSync(log, "thread 'main' panicked\n");
        const run = keep(log, "windows", "abc1234");
        assert.equal(run.status, 0, run.stderr);
        const kept = run.stdout.trim();
        assert.match(kept, new RegExp(`^${dir}/failed/windows-\\d{8}-\\d{6}-abc1234\\.log$`));
        assert.equal(fs.readFileSync(kept, "utf8"), "thread 'main' panicked\n");
        // The next run overwrites the machine's log; the copy stays.
        fs.writeFileSync(log, "passed\n");
        assert.equal(fs.readFileSync(kept, "utf8"), "thread 'main' panicked\n");
    }));

test("only the newest ten of a machine's failed logs are kept, other machines' left alone", () =>
    withLogs((dir) => {
        const failed = path.join(dir, "failed");
        fs.mkdirSync(failed);
        const old = [];
        for (let i = 10; i < 22; i++) old.push(`windows-202611${i}-120000-0000000.log`);
        for (const f of [...old, "mac-20261101-120000-0000000.log", "linux-20261101-120000-0000000.log"])
            fs.writeFileSync(path.join(failed, f), "old\n");
        const log = path.join(dir, "windows.log");
        fs.writeFileSync(log, "new\n");
        const run = keep(log, "windows", "abc1234");
        assert.equal(run.status, 0, run.stderr);
        const left = fs.readdirSync(failed).sort();
        const windows = left.filter((f) => f.startsWith("windows-"));
        assert.equal(windows.length, 10);
        assert.ok(windows.includes(path.basename(run.stdout.trim())), "the new copy is kept");
        // The three oldest went: twelve old plus the new one, ten kept.
        for (const gone of old.slice(0, 3)) assert.ok(!left.includes(gone), `${gone} should be removed`);
        for (const stays of old.slice(3)) assert.ok(left.includes(stays), `${stays} should stay`);
        assert.ok(left.includes("mac-20261101-120000-0000000.log"));
        assert.ok(left.includes("linux-20261101-120000-0000000.log"));
    }));

test("with no log to keep, the log's own path is printed", () =>
    withLogs((dir) => {
        const log = path.join(dir, "mac.log");
        const run = keep(log, "mac", "abc1234");
        assert.equal(run.status, 0, run.stderr);
        assert.equal(run.stdout.trim(), log);
    }));

test("check.sh names the kept copy in every failure line", () => {
    const text = fs.readFileSync(checkSh, "utf8");
    assert.match(text, /kept\(\) \{ sh "\$ROOT\/scripts\/keep-failed-log\.sh" "\$LOGS\/\$1\.log" "\$1" "\$COMMIT"/);
    const failures = text.split("\n").filter((l) => /echo ".*FAILED/.test(l));
    assert.ok(failures.length >= 2);
    for (const line of failures) assert.match(line, /see \$\(kept [a-z$]+\)"$/, line);
});
