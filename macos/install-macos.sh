#!/bin/sh
# Keep the entire installer inside a subshell so a truncated pipe cannot run it.
(
    set -eu
    fail() { echo "$*" >&2; exit 1; }
    repo=https://github.com/dunkelherzmann/master-control/releases
    url=$repo/latest/download
    version=
    if [ "$#" -gt 0 ]; then
        [ "$#" = 2 ] && [ "$1" = --version ] || fail 'Usage: --version 1.2.3'
        version=${2#v}
        case $version in ''|*[!0-9.]*) fail 'Invalid version' ;; esac
        url=$repo/download/v$version
    fi
    [ "$(uname -s)" = Darwin ] || fail 'This installer requires Darwin'
    system=/Applications
    parent=$system
    if [ ! -w "$system" ] || [ -d "$HOME/Applications/Master Control.app" ]; then
        parent=$HOME/Applications
        mkdir -p "$parent"
    fi
    stage=$(mktemp -d "$parent/.mc-install.XXXXXXXX")
    trap 'rm -rf "$stage"' EXIT
    curl -fsSL "$url/SHA256SUMS.txt" -o "$stage/sums"
    asset=$(awk '$2 ~ /^Master-Control-[0-9]+[.][0-9]+[.][0-9]+-macOS[.]zip$/ {print $2}' "$stage/sums")
    case "$asset" in ''|*[!A-Za-z0-9._-]*) fail 'Expected one Darwin package' ;; esac
    [ -z "$version" ] || [ "$asset" = "Master-Control-$version-macOS.zip" ] || fail 'Wrong release'
    echo "Downloading $asset"
    curl -fsSL "$url/$asset" -o "$stage/package"
    expected=$(awk -v file="$asset" '$2 == file {print $1}' "$stage/sums")
    hash=$(shasum -a 256 < "$stage/package")
    [ "${hash%% *}" = "$expected" ] || fail 'Checksum mismatch. Nothing installed.'

    target="$parent/Master Control.app"
    bundle="$stage/Master Control.app"
    ditto -x -k "$stage/package" "$stage"
    [ -x "$bundle/Contents/MacOS/master-control" ] || fail 'Missing application'
    is_master_control() {
        [ "$(plutil -extract CFBundleIdentifier raw "$1/Contents/Info.plist")" = org.mastercontrol.app ]
    }
    is_master_control "$bundle" || fail 'Wrong package identifier'
    if [ -e "$target" ] || [ -L "$target" ]; then
        if [ -L "$target" ] || ! is_master_control "$target"; then fail "Refusing to replace unrelated app at $target"; fi
    fi
    xattr -dr com.apple.quarantine "$bundle"
    # Ask only the application at this path to quit, even with multiple copies.
    running=$(osascript -l JavaScript - "$target" <<'JXA'
ObjC.import('AppKit')
function run(argv) {
    var apps = $.NSWorkspace.sharedWorkspace.runningApplications
    var closed = false
    for (var i = 0; i < apps.count; i++) {
        var app = apps.objectAtIndex(i)
        if (ObjC.unwrap(app.bundleURL.path) !== argv[0]) continue
        if (!app.terminate) throw Error('Could not quit Master Control')
        for (var n = 0; !app.terminated && n < 100; n++) delay(0.1)
        if (!app.terminated) throw Error('Master Control is still open')
        closed = true
    }
    return closed ? 'yes' : 'no'
}
JXA
    )
    if [ -e "$target" ]; then
        mv "$target" "$stage/previous"
        trap 'if [ ! -e "$target" ]; then mv "$stage/previous" "$target" || exit 1; fi; rm -rf "$stage"' EXIT
    fi
    mv "$bundle" "$target"
    echo "Installed $target"
    if [ "$running" = yes ]; then open "$target"; fi
)
