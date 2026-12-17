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
    tar -C "$stage" -xzf "$stage/package" master-control
    # Keep the published single-file archive format. CI compares this with design/icon.svg.
    cat > "$stage/icon.svg" <<'SVG'
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512">
<defs>
  <linearGradient id="bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#2E2E31"/><stop offset="1" stop-color="#1C1C1E"/></linearGradient>
  <linearGradient id="disc" x1="0" y1="0" x2="0" y2="1"></linearGradient>
  <linearGradient id="blue" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#3FA2FF"/><stop offset="1" stop-color="#0A6CF0"/></linearGradient>
</defs>
<rect x="28" y="28" width="456" height="456" rx="104" fill="url(#bg)"/>
<rect x="28.5" y="28.5" width="455" height="455" rx="103.5" fill="none" stroke="#FFFFFF" stroke-opacity="0.10"/>
<circle cx="256" cy="256" r="180" fill="none" stroke="#0A84FF" stroke-width="16" stroke-linecap="round" stroke-dasharray="150 981" transform="rotate(-82 256 256)"/><circle cx="256" cy="256" r="180" fill="none" stroke="#30D158" stroke-width="16" stroke-linecap="round" stroke-dasharray="150 981" transform="rotate(-22 256 256)"/><circle cx="256" cy="256" r="180" fill="none" stroke="#FFD60A" stroke-width="16" stroke-linecap="round" stroke-dasharray="150 981" transform="rotate(38 256 256)"/><circle cx="256" cy="256" r="180" fill="none" stroke="#FF9F0A" stroke-width="16" stroke-linecap="round" stroke-dasharray="150 981" transform="rotate(98 256 256)"/><circle cx="256" cy="256" r="180" fill="none" stroke="#FF375F" stroke-width="16" stroke-linecap="round" stroke-dasharray="150 981" transform="rotate(158 256 256)"/><circle cx="256" cy="256" r="180" fill="none" stroke="#BF5AF2" stroke-width="16" stroke-linecap="round" stroke-dasharray="150 981" transform="rotate(218 256 256)"/>
<g transform="translate(256,216) scale(0.98)"><g transform="scale(1,1)">
<path d="M-9,-96 C-40,-110 -74,-96 -82,-68 C-110,-62 -124,-34 -112,-8 C-128,16 -120,48 -96,58 C-92,82 -64,96 -40,86 C-30,98 -14,94 -9,82 Z" fill="#FFFFFF14" stroke="#F2F2F7" stroke-width="9" stroke-linejoin="round"/>
<path d="M-9,-52 H-40 V-74" fill="none" stroke="#F2F2F7" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/>
<circle cx="-40" cy="-74" r="10" fill="#0A84FF" stroke="#F2F2F7" stroke-width="4"/>
<path d="M-9,-6 H-50 L-74,-28" fill="none" stroke="#F2F2F7" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/>
<circle cx="-74" cy="-28" r="10" fill="#30D158" stroke="#F2F2F7" stroke-width="4"/>
<path d="M-9,40 H-44 V62" fill="none" stroke="#F2F2F7" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/>
<circle cx="-44" cy="62" r="10" fill="#FFD60A" stroke="#F2F2F7" stroke-width="4"/>
<path d="M-58,10 H-92" fill="none" stroke="#F2F2F7" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/>
<circle cx="-92" cy="10" r="10" fill="#64D2FF" stroke="#F2F2F7" stroke-width="4"/>
<path d="M-34,112 H-78 L-104,138" fill="none" stroke="#F2F2F7" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/>
<circle cx="-104" cy="138" r="10" fill="#FFD60A" stroke="#F2F2F7" stroke-width="4"/>
<path d="M-34,136 H-66 V168" fill="none" stroke="#F2F2F7" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/>
<circle cx="-66" cy="168" r="10" fill="#64D2FF" stroke="#F2F2F7" stroke-width="4"/>
</g>
<g transform="scale(-1,1)">
<path d="M-9,-96 C-40,-110 -74,-96 -82,-68 C-110,-62 -124,-34 -112,-8 C-128,16 -120,48 -96,58 C-92,82 -64,96 -40,86 C-30,98 -14,94 -9,82 Z" fill="#FFFFFF14" stroke="#F2F2F7" stroke-width="9" stroke-linejoin="round"/>
<path d="M-9,-52 H-40 V-74" fill="none" stroke="#F2F2F7" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/>
<circle cx="-40" cy="-74" r="10" fill="#BF5AF2" stroke="#F2F2F7" stroke-width="4"/>
<path d="M-9,-6 H-50 L-74,-28" fill="none" stroke="#F2F2F7" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/>
<circle cx="-74" cy="-28" r="10" fill="#FF375F" stroke="#F2F2F7" stroke-width="4"/>
<path d="M-9,40 H-44 V62" fill="none" stroke="#F2F2F7" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/>
<circle cx="-44" cy="62" r="10" fill="#FF9F0A" stroke="#F2F2F7" stroke-width="4"/>
<path d="M-58,10 H-92" fill="none" stroke="#F2F2F7" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/>
<circle cx="-92" cy="10" r="10" fill="#30D158" stroke="#F2F2F7" stroke-width="4"/>
<path d="M-34,112 H-78 L-104,138" fill="none" stroke="#F2F2F7" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/>
<circle cx="-104" cy="138" r="10" fill="#FF9F0A" stroke="#F2F2F7" stroke-width="4"/>
<path d="M-34,136 H-66 V168" fill="none" stroke="#F2F2F7" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/>
<circle cx="-66" cy="168" r="10" fill="#30D158" stroke="#F2F2F7" stroke-width="4"/>
</g>
<path d="M0,158 V186" fill="none" stroke="#F2F2F7" stroke-width="7" stroke-linecap="round"/>
<circle cx="0" cy="186" r="10" fill="#FFD60A" stroke="#F2F2F7" stroke-width="4"/>
<rect x="-40" y="92" width="80" height="66" rx="14" fill="#0A84FF" stroke="#F2F2F7" stroke-width="9"/>
<text x="0" y="138" font-family="SF Pro Rounded, SF Pro Display, Helvetica Neue, Arial, sans-serif" font-weight="800" font-size="34" text-anchor="middle" fill="#FFFFFF">MC</text></g>
</svg>
SVG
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
