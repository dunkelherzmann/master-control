#!/bin/sh
# Makes a release's files, each on its own system and all from one commit, into dist/release-<version>/ with their
# checksums, checks that every program says that version, and tags the commit here. Nothing leaves this computer
# unless it's asked to publish. Nothing is installed (scripts/place.sh does that).
#
#   scripts/release.sh                     build every file and tag v<version> locally
#   scripts/release.sh --try               build and check them from a branch; no tag
#   scripts/release.sh --publish NOTES.md  put the files already built on GitHub as a full release marked Latest
#
# The commit is main's, pushed and clean (any clean commit with --try). Its files go to Linux and Windows through
# Master Control (mc-exec), as scripts/check.sh sends them.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PATH="$ROOT/scripts:$PATH"
cd "$ROOT"
[ -f scripts/hosts.env ] && . scripts/hosts.env
LINUX_HOST="${MC_LINUX_HOST:-linux}" WINDOWS_HOST="${MC_WINDOWS_HOST:-windows}"
VERSION="$(scripts/version.sh)"
OUT="$ROOT/dist/release-$VERSION"
if [ "${1:-}" = "--publish" ]; then
    notes="${2:?the release notes file}"
    [ "$(git rev-parse "v$VERSION^{commit}")" = "$(git rev-parse HEAD)" ] || { echo "v$VERSION isn't this commit: build the release first" >&2; exit 1; }
    (cd "$OUT" && shasum -a 256 -c SHA256SUMS.txt)
    git push github "v$VERSION"  # origin is the local trunk (~/Git); GitHub is the remote "github"
    gh release create "v$VERSION" --verify-tag --latest --title "Master Control $VERSION" --notes-file "$notes" "$OUT"/*
    exit
fi
[ -z "$(git status --porcelain)" ] || { echo "there are uncommitted changes" >&2; exit 1; }
COMMIT="$(git rev-parse HEAD)"
if [ "${1:-}" != "--try" ]; then
    git fetch -q origin main
    [ "$COMMIT" = "$(git rev-parse origin/main)" ] || { echo "HEAD isn't origin/main" >&2; exit 1; }
fi
DIR="mc-release-$(git rev-parse --short HEAD)"
WORK="$(mktemp -d -t mc-release)"
trap 'rm -rf "$WORK"' EXIT
rm -rf "$OUT"
mkdir -p "$OUT"
git archive HEAD >"$WORK/source.tar"

# The Mac.
macos/scripts/build.sh >/dev/null
ditto -c -k --keepParent "dist/Master Control.app" "$OUT/Master-Control-$VERSION-macOS.zip"

# Linux: the one static program, which is the window, the master and the worker.
LHOME="$(mc-exec "$LINUX_HOST" 'echo $HOME')"
mc-exec "$LINUX_HOST" --put "$WORK/source.tar" "/tmp/$DIR.tar"
mc-exec "$LINUX_HOST" --timeout 1800 "set -e; rm -rf /tmp/$DIR; mkdir /tmp/$DIR; tar -m -x -C /tmp/$DIR -f /tmp/$DIR.tar; rm -f /tmp/$DIR.tar; cd /tmp/$DIR
    export PATH=\$HOME/.cargo/bin:\$PATH CARGO_TARGET_DIR=\$HOME/.cache/mc-check-target MC_VERSION=$VERSION
    cargo build --release -p master-control --target x86_64-unknown-linux-musl 2>&1 || { rm -rf /tmp/$DIR; exit 1; }
    cd /; rm -rf /tmp/$DIR" >"$WORK/linux.log" || { cat "$WORK/linux.log" >&2; exit 1; }
mc-exec "$LINUX_HOST" --get "$LHOME/.cache/mc-check-target/x86_64-unknown-linux-musl/release/master-control" "$WORK/master-control"
chmod +x "$WORK/master-control"
# No Mac file attributes (Linux tar warns about com.apple.provenance) and no local account name in the tarball.
COPYFILE_DISABLE=1 tar --no-xattrs --no-mac-metadata --uid 0 --gid 0 --uname root --gname root -C "$WORK" -czf "$OUT/Master-Control-$VERSION-linux-x86_64.tar.gz" master-control

# Windows.
WTEMP="$(mc-exec "$WINDOWS_HOST" 'echo %TEMP%' | tr -d '\r\n')" WLOCAL="$(mc-exec "$WINDOWS_HOST" 'echo %LOCALAPPDATA%' | tr -d '\r\n')"
mc-exec "$WINDOWS_HOST" --put "$WORK/source.tar" "$WTEMP\\$DIR.tar"
mc-exec "$WINDOWS_HOST" "(if exist %TEMP%\\$DIR rmdir /s /q %TEMP%\\$DIR) & mkdir %TEMP%\\$DIR && tar -m -x -C %TEMP%\\$DIR -f %TEMP%\\$DIR.tar && del /q %TEMP%\\$DIR.tar"
built=0
mc-exec "$WINDOWS_HOST" --timeout 1800 "cd /d %TEMP%\\$DIR && set CARGO_TARGET_DIR=%LOCALAPPDATA%\\mc-check-target&& set MC_VERSION=$VERSION&& call windows\\scripts\\build.cmd 2>&1" >"$WORK/windows.log" || built=$?
mc-exec "$WINDOWS_HOST" "cd /d %TEMP% & rmdir /s /q %TEMP%\\$DIR"
[ "$built" = 0 ] || { cat "$WORK/windows.log" >&2; exit 1; }
mc-exec "$WINDOWS_HOST" --get "$WLOCAL\\mc-check-target\\release\\master-control.exe" "$WORK/Master Control.exe"
(cd "$WORK" && zip -q "$OUT/Master-Control-$VERSION-windows-x86_64.zip" "Master Control.exe")

# version-check: every program, taken out of the file people download, has to say this version.
says() { LC_ALL=C grep -a -q -F "app-version:$VERSION;" "$1" || { echo "$1 doesn't say it's $VERSION" >&2; exit 1; }; }
mkdir "$WORK/out"
ditto -x -k "$OUT/Master-Control-$VERSION-macOS.zip" "$WORK/out"
tar -C "$WORK/out" -xzf "$OUT/Master-Control-$VERSION-linux-x86_64.tar.gz"
ditto -x -k "$OUT/Master-Control-$VERSION-windows-x86_64.zip" "$WORK/out"
says "$WORK/out/Master Control.app/Contents/MacOS/master-control"
says "$WORK/out/master-control"
says "$WORK/out/Master Control.exe"
[ "$(plutil -extract CFBundleShortVersionString raw "$WORK/out/Master Control.app/Contents/Info.plist")" = "$VERSION" ] || { echo "the Mac app's Info.plist doesn't say $VERSION" >&2; exit 1; }
python3 -c 'import sys; v = ("ProductVersion\0\0" + sys.argv[1] + "\0").encode("utf-16-le"); d = open(sys.argv[2], "rb").read(); sys.exit(v not in d and v.replace(b"n\0\0\0\0\0", b"n\0\0\0") not in d)' \
    "$VERSION" "$WORK/out/Master Control.exe" || { echo "the Windows program's details don't say $VERSION" >&2; exit 1; }

cp windows/install-windows.ps1 macos/install-macos.sh linux/install-linux.sh LICENSE NOTICES "$OUT/"
(cd "$OUT" && shasum -a 256 ./* | sed 's| \./| |' >SHA256SUMS.txt)
ls -l "$OUT"
if [ "${1:-}" = "--try" ]; then
    echo "Built $OUT from $COMMIT; nothing tagged"
else
    git tag -f -a "v$VERSION" -m "Master Control $VERSION" "$COMMIT"
    echo "Built $OUT from $COMMIT and tagged v$VERSION here. Publish: scripts/release.sh --publish NOTES.md"
fi
