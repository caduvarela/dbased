#!/usr/bin/env bash
# Prints the version to release. Cargo.toml ([workspace.package]) is the only place it is set.
set -euo pipefail
cargo metadata --locked --no-deps --format-version 1 |
    jq -er '.packages[] | select(.name == "dbased-app") | .version'
