#!/usr/bin/env python3
"""Keeps NOTICES' list of Rust crates the same as Cargo.lock: every crate the programs are built with, with its
version, licence and repository.

    scripts/notices.py           writes the list
    scripts/notices.py --check   fails, naming the differences, when the list isn't Cargo.lock's
"""
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
CRATE = re.compile(r"^(\S+) (\d\S*)  \|")


def wanted():
    out = subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked"], cwd=ROOT, capture_output=True, text=True, check=True).stdout
    return sorted({f"{p['name']} {p['version']}  |  {p['license']}  |  {p['repository']}" for p in json.loads(out)["packages"] if p["source"]})


def main():
    path = ROOT / "NOTICES"
    lines = path.read_text(encoding="utf-8").splitlines()
    places = [i for i, line in enumerate(lines) if CRATE.match(line)]
    if not places:
        sys.exit("NOTICES: the list of crates isn't there")
    listed, now = [line for line in lines[places[0]:places[-1] + 1] if line.strip()], wanted()
    if sys.argv[1:] != ["--check"]:
        path.write_text("\n".join(lines[:places[0]] + now + lines[places[-1] + 1:]) + "\n", encoding="utf-8")
    elif listed != now:
        for line in sorted(set(listed) ^ set(now)):
            print(("missing: " if line in now else "left over: ") + line)
        sys.exit("NOTICES isn't Cargo.lock's list: run scripts/notices.py")


main()
