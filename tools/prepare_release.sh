#!/usr/bin/env bash
# Prepare a local release. Leave the files available for review before the commit and tag.
set -euo pipefail

usage() {
    echo "Run $0 X.Y.Z or $0 vX.Y.Z to update the version, changelog and screenshots, then run the full release tests."
}

if [[ ${1:-} == --help || ${1:-} == -h ]]; then
    usage
    exit 0
fi

number='(0|[1-9][0-9]*)'
if [[ $# != 1 || ! $1 =~ ^v?$number\.$number\.$number$ ]]; then
    usage >&2
    exit 2
fi
version=${1#v}
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."

# Check both files before editing either one. A repeat run can use the same version.
current=$(sed -nE '/^\[package\]$/,/^\[/{s/^version = "([^"]+)"$/\1/p;}' Cargo.toml)
if [[ ! $current =~ ^$number\.$number\.$number$ ]]; then
    echo "Cannot read the package version in Cargo.toml." >&2
    exit 1
fi
if ! printf '%s\n' "$current" "$version" | sort -VC; then
    echo "Version $version is older than $current." >&2
    exit 1
fi

heading=$(grep -m1 '^## ' CHANGELOG.md || true)
if [[ $heading == '## Unreleased' ]]; then
    if grep -Fxq "## $version" CHANGELOG.md; then
        echo "CHANGELOG.md already has a section for $version. Select a new version." >&2
        exit 1
    fi
    sed -i "0,/^## Unreleased$/s//## $version/" CHANGELOG.md
elif [[ $heading != "## $version" ]]; then
    echo "Put the release notes under '## Unreleased' at the top of CHANGELOG.md." >&2
    exit 1
fi

if [[ $current != "$version" ]]; then
    sed -i '/^\[package\]$/,/^\[/s/^version = ".*"$/version = "'"$version"'"/' Cargo.toml
fi
cargo update --workspace --offline
make screenshots
if [[ $(target/release/root-browser --version) != "ROOT browser v$version" ]]; then
    echo "The release executable does not report version $version." >&2
    exit 1
fi
make release-tests
echo "Release checks passed for v$version. Review the local changes before you commit and tag the release."
