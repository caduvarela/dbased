#!/usr/bin/env bash
# Writes the licenses of everything compiled into DBased to the file given as the only argument.
# Needs cargo-about (the version CI pins), jq, and the repository root as working directory.
set -euo pipefail
output=$1

cargo about generate --locked --fail -m crates/app/Cargo.toml about.hbs -o "$output"

# @NOTE: cargo-about collects only the license of each crate. Notice and copyright files, and the
# licenses of assets a crate embeds (the Lucide icons), must be shipped too.
manifests=$(cargo metadata --locked --format-version 1 |
    jq -r '.packages[] | select(.source != null) | "\(.name) \(.version) \(.manifest_path)"' |
    sort)
while read -r name version manifest; do
    directory=$(dirname "$manifest")
    for file in "$directory"/{NOTICE,COPYRIGHT,LICENSE-LUCIDE,LICENSE-THIRD,THIRD}*; do
        [[ -f $file ]] || continue
        printf '\n%s\n%s %s: %s\n\n' "$(printf -- '-%.0s' {1..80})" \
            "$name" "$version" "$(basename "$file")" >>"$output"
        cat "$file" >>"$output"
    done
done <<<"$manifests"

# @NOTE: the icons are always embedded, so a missing notice means the collection broke.
grep -q 'LICENSE-LUCIDE' "$output"
