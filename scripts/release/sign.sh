#!/usr/bin/env bash
# Signs SHA256SUMS of a release, on the product owner's machine and before the draft is
# published (docs/PROJECT.md 7.3). Needs minisign, which asks for the key's password itself.
# Usage: sign.sh <version> <directory-with-the-release-files> <secret-key> <public-key-file>
set -euo pipefail

fail() {
    echo "sign.sh: $*" >&2
    exit 1
}

(($# == 4)) || fail "usage: sign.sh <version> <release-files> <secret-key> <public-key-file>"
version=$1
directory=$2
secret_key=$3
public_key=$4

[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] ||
    fail "not a version, written without a v: $version"
sums=$directory/SHA256SUMS
signature=$sums.minisig
[[ -f $sums ]] || fail "no SHA256SUMS in $directory"
[[ -f $secret_key ]] || fail "no secret key file"
[[ -f $public_key ]] || fail "no public key file"

# A signature the app cannot check would leave every installed copy where it is.
app_keys=$(dirname "${BASH_SOURCE[0]}")/../../crates/core/src/update/verify.rs
public_line=$(sed -n '2p' "$public_key" | tr -d '\r')
[[ -n $public_line ]] || fail "the public key file has no key on its second line"
sed -n '/const PUBLIC_KEYS/,/];/p' "$app_keys" | grep -qF "\"$public_line\"" ||
    fail "this public key is not in PUBLIC_KEYS of the app"

# The files must be the ones of this version, all of them, and whole.
expected=$(printf '%s\n' \
    "dbased-$version-linux-x64.tar.gz" \
    "dbased-$version-windows-x64-setup.exe" \
    "dbased-$version-windows-x64.zip" \
    "dbased_${version}_amd64.deb" | LC_ALL=C sort)
listed=$(sed -E 's/^[0-9a-fA-F]{64} [ *]//; s/\r$//' "$sums" | LC_ALL=C sort)
[[ $listed == "$expected" ]] ||
    fail "SHA256SUMS does not list exactly the files of version $version"
(cd "$directory" && sha256sum --check --strict --quiet SHA256SUMS) ||
    fail "a file differs from SHA256SUMS"

comment="dbased $version"
rm -f "$signature"
minisign -S -H -s "$secret_key" -m "$sums" -x "$signature" -t "$comment"

# The same check the app makes, so that a wrong key or format shows now.
if ! verified=$(minisign -V -H -Q -p "$public_key" -m "$sums" -x "$signature") ||
    [[ $verified != "$comment" ]]; then
    rm -f "$signature"
    fail "the signature does not verify with the public key"
fi

echo "Signed. Add it to the draft release:"
echo "  gh release upload v$version '$signature'"
