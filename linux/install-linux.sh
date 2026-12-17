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
    [ "$(uname -s)" = Linux ] || fail 'This installer requires Linux'
    [ "$(uname -m)" = x86_64 ] || fail 'Requires x86_64'
    parent=$HOME/.local/bin
    mkdir -p "$parent"
    stage=$(mktemp -d "$parent/.mc-install.XXXXXXXX")
    trap 'rm -rf "$stage"' EXIT
    curl -fsSL "$url/SHA256SUMS.txt" -o "$stage/sums"
    asset=$(awk '$2 ~ /^Master-Control-[0-9]+[.][0-9]+[.][0-9]+-linux-x86_64[.]tar[.]gz$/ {print $2}' "$stage/sums")
    case "$asset" in ''|*[!A-Za-z0-9._-]*) fail 'Expected one Linux package' ;; esac
    [ -z "$version" ] || [ "$asset" = "Master-Control-$version-linux-x86_64.tar.gz" ] || fail 'Wrong release'
    echo "Downloading $asset"
    curl -fsSL "$url/$asset" -o "$stage/package"
    expected=$(awk -v file="$asset" '$2 == file {print $1}' "$stage/sums")
    hash=$(sha256sum < "$stage/package")
    [ "${hash%% *}" = "$expected" ] || fail 'Checksum mismatch. Nothing installed.'

    target=$parent/master-control
    case ${XDG_DATA_HOME:-} in
        /*) share=$XDG_DATA_HOME ;;
        *) share=$HOME/.local/share ;;
    esac
    icons=$share/icons/hicolor/scalable/apps
    mkdir -p "$icons" "$share/applications"
    tar -C "$stage" -xzf "$stage/package" master-control icon.svg
    chmod 755 "$stage/master-control"
    # The GUI starts without arguments. Keep CLI sessions using the same binary alive.
    uid=$(id -u)
    running=no
    for link in /proc/[0-9]*/exe; do
        [ "$link" -ef "$target" ] || continue
        proc=${link%/exe}
        [ "$(stat -c %u "$proc")" = "$uid" ] || continue
        [ "$(tr -cd '\000' < "$proc/cmdline" | wc -c)" -eq 1 ] || continue
        [ "$(readlink "$link")" = "$target" ] || continue
        pid=${link#/proc/}
        pid=${pid%/exe}
        kill -TERM "$pid"
        running=yes
        tries=0
        while [ "$link" -ef "$target" ]; do
            tries=$((tries + 1))
            [ "$tries" -le 10 ] || fail 'Master Control is still open'
            sleep 1
        done
    done
    mv -fT "$stage/master-control" "$target"
    chmod 644 "$stage/icon.svg"
    mv -fT "$stage/icon.svg" "$icons/master-control.svg"
    cat > "$stage/master-control.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Master Control
Exec="$target"
Icon=master-control
Categories=Utility;
EOF
    chmod 644 "$stage/master-control.desktop"
    mv -fT "$stage/master-control.desktop" "$share/applications/master-control.desktop"
    echo "Installed $target and added Master Control to the applications menu"
    if [ "$running" = yes ]; then
        nohup "$target" </dev/null >/dev/null 2>&1 &
    fi
)
