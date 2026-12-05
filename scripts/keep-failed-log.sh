#!/bin/sh
# Keeps a failed check's log: scripts/check.sh overwrites .build/check/<machine>.log on every run, so a re-run lost the
# log of the run that failed (master-control's first Windows panic, 2026-12-05). Copies LOG to
# <LOG's folder>/failed/NAME-YYYYMMDD-HHMMSS-COMMIT.log, removes NAME's oldest copies beyond the newest KEEP (default
# 10), and prints the copy's path; with no LOG to copy, it prints LOG.
#   scripts/keep-failed-log.sh LOG NAME COMMIT [KEEP]
set -eu
log=$1 name=$2 commit=$3 keep=${4:-10}
if [ ! -f "$log" ]; then
    printf '%s\n' "$log"
    exit 0
fi
dir="$(dirname "$log")/failed"
mkdir -p "$dir"
kept="$dir/$name-$(date +%Y%m%d-%H%M%S)-$commit.log"
cp "$log" "$kept"
# The names sort by time, so the newest come first in reverse order.
ls "$dir" | grep -E "^$name-[0-9]{8}-[0-9]{6}-.*\.log\$" | sort -r | tail -n +"$((keep + 1))" | while read -r old; do
    rm -f "$dir/$old"
done
printf '%s\n' "$kept"
