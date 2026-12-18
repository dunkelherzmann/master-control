#!/bin/sh
# Master Control's own signing identity on this Mac, "Master Control Local": a self-signed code-signing certificate
# in the login keychain. A program signed ad hoc is known to macOS by the hash of its bytes, so every new build lost
# the Accessibility and Screen Recording it was given. One signed with this identity and a fixed identifier is known
# by both instead, and keeps them from build to build.
#
#   scripts/mac-signing.sh make                       makes the identity, once (it changes the login keychain: only
#                                                     with dunkelherzmann's yes); says so and changes nothing when it exists
#   scripts/mac-signing.sh identity                   prints its SHA-1; nothing, and exit 1, when there is none
#   scripts/mac-signing.sh sign FILE ID [OPTIONS...]  signs FILE as ID with it (OPTIONS go to codesign); ad hoc, with a
#                                                     warning, when there is none or it can't be used
#   scripts/mac-signing.sh check FILE...              fails when a file isn't signed with it (ad hoc, or by another)
#
# The private key never leaves the keychain: it is made in a folder only this user can read and deleted from there at
# once. No trust setting is added: codesign signs with an untrusted self-signed certificate, and macOS checks the
# certificate's hash, not its trust. MC_SIGN_KEYCHAIN names another keychain (scripts/place-test.sh's).
set -eu
NAME="Master Control Local"
KEYCHAIN="${MC_SIGN_KEYCHAIN:-}"

identity() {
    # shellcheck disable=SC2086 # no keychain named: the user's search list
    security find-identity -p codesigning $KEYCHAIN 2>/dev/null | awk -v want="\"$NAME\"" 'index($0, want) { print $2; exit }'
}

warn_adhoc() { # file
    echo "warning: $1 is signed ad hoc: macOS forgets its Accessibility and Screen Recording at each update." >&2
    echo "  Make Master Control's signing identity once (it adds a key to the login keychain): scripts/mac-signing.sh make" >&2
}

case "${1:-}" in
identity)
    id="$(identity)"
    [ -n "$id" ] || exit 1
    echo "$id"
    ;;
sign)
    [ "$#" -ge 3 ] || { echo "usage: mac-signing.sh sign FILE ID [OPTIONS...]" >&2; exit 2; }
    file="$2" ident="$3"; shift 3
    id="$(identity)"
    # shellcheck disable=SC2086
    if [ -n "$id" ] && codesign --force --sign "$id" ${KEYCHAIN:+--keychain "$KEYCHAIN"} --identifier "$ident" "$@" "$file" >/dev/null 2>&1; then exit 0; fi
    [ -z "$id" ] || echo "warning: \"$NAME\" couldn't sign $file (is the keychain locked?)" >&2
    warn_adhoc "$file"
    codesign --force --sign - --identifier "$ident" "$@" "$file" >/dev/null 2>&1
    ;;
check)
    shift
    id="$(identity)" || true
    [ -n "$id" ] || { echo "mac-signing.sh: there is no \"$NAME\" identity: every copy is signed ad hoc" >&2; exit 1; }
    leaf="$(echo "$id" | tr 'A-F' 'a-f')"
    bad=0
    for file in "$@"; do
        req="$(codesign -d -r- "$file" 2>&1)" || { echo "mac-signing.sh: $file isn't signed" >&2; bad=1; continue; }
        case "$req" in
        *"cdhash H"*) echo "mac-signing.sh: $file is signed ad hoc" >&2; bad=1 ;;
        *"certificate leaf = H\"$leaf\""*) ;;
        *) echo "mac-signing.sh: $file is signed by another certificate" >&2; bad=1 ;;
        esac
    done
    exit "$bad"
    ;;
make)
    if id="$(identity)" && [ -n "$id" ]; then echo "\"$NAME\" is already there: $id"; exit 0; fi
    umask 077
    dir="$(mktemp -d)"
    trap 'rm -rf "$dir"' EXIT
    cat >"$dir/req.cnf" <<EOF
[req]
distinguished_name = dn
prompt = no
x509_extensions = ext
[dn]
CN = $NAME
[ext]
basicConstraints = critical, CA:false
keyUsage = critical, digitalSignature
extendedKeyUsage = critical, codeSigning
EOF
    /usr/bin/openssl req -x509 -newkey rsa:2048 -nodes -keyout "$dir/key.pem" -out "$dir/cert.pem" -days 36500 -config "$dir/req.cnf" 2>/dev/null
    # A passphrase for the one moment the key is a file to import: random, through the environment, then gone.
    MC_P12="$(/usr/bin/openssl rand -hex 24)"; export MC_P12
    # Keychain Services reads only the older PKCS#12 ciphers: OpenSSL 3 needs -legacy, LibreSSL (macOS's) has no such option.
    /usr/bin/openssl pkcs12 -export -legacy -inkey "$dir/key.pem" -in "$dir/cert.pem" -out "$dir/id.p12" -passout env:MC_P12 2>/dev/null ||
        /usr/bin/openssl pkcs12 -export -inkey "$dir/key.pem" -in "$dir/cert.pem" -out "$dir/id.p12" -passout env:MC_P12
    rm -f "$dir/key.pem"
    # shellcheck disable=SC2086
    security import "$dir/id.p12" ${KEYCHAIN:+-k "$KEYCHAIN"} -P "$MC_P12" -T /usr/bin/codesign >/dev/null
    id="$(identity)"
    [ -n "$id" ] || { echo "mac-signing.sh: the identity was imported but isn't found" >&2; exit 1; }
    echo "made \"$NAME\": $id"
    [ -n "$KEYCHAIN" ] || echo "Next: scripts/place.sh mac, then give $HOME/.local/opt/master-control/mctl Accessibility and Screen Recording once more (System Settings > Privacy & Security: remove the old entry with -, add it with +)."
    ;;
*)
    sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'
    exit 2
    ;;
esac
