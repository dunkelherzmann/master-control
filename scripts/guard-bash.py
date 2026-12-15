#!/usr/bin/env python3
"""Claude Code PreToolUse hook (Bash): blocks starting or cleaning up a master built here without MC_AGENTS_HOME, which
edits the real settings of every AI agent on the machine (it happened on 2026-11-11). Put GUARD_OK=1 before a command
the project's owner approved. `guard-bash.py --test` runs its cases."""
import json
import re
import sys

BUILT = re.compile(r"""(?:target/\S*/|dist/)(?:mctl|master-control|Master\\? Control\.app/Contents/MacOS/master-control)["']?\s+(?:master\s+)?(?:start|cleanup|agents)\b""")


def check(command):
    if re.match(r"\s*GUARD_OK=1\b", command) or "MC_AGENTS_HOME=" in command:
        return None
    if BUILT.search(command):
        return "a master built here needs MC_AGENTS_HOME=<scratch folder>, or it edits the AI agents' real settings"
    return None


def test():
    cases = [("target/debug/mctl start", True), ("./target/release/mctl cleanup", True), ("target/debug/master-control master start", True),
             ("MC_AGENTS_HOME=/tmp/x target/debug/mctl start", False), ("target/debug/mctl machines", False),
             ("target/debug/master-control agent start", False), ("cargo test", False), ("GUARD_OK=1 target/debug/mctl start", False)]
    bad = [command for command, blocked in cases if (check(command) is not None) != blocked]
    print(f"{len(cases) - len(bad)}/{len(cases)} passed", *bad)
    return 1 if bad else 0


if sys.argv[1:] == ["--test"]:
    sys.exit(test())
try:
    found = check(json.load(sys.stdin).get("tool_input", {}).get("command", ""))
except Exception:
    found = None
if found:
    print(f"scripts/guard-bash.py: {found}", file=sys.stderr)
    sys.exit(2)
