#!/usr/bin/env bash
# Set the Sounder desktop version everywhere it lives, ready to tag a release:
#   Cargo.toml ([workspace.package]), Cargo.lock, desktop/src-tauri/tauri.conf.json, desktop/package.json.
# Usage: ./scripts/bump-version.sh 0.1.1   (then commit, tag v0.1.1 and push the tag; see docs/RELEASING.md)
set -euo pipefail
cd "$(dirname "$0")/.."

version="${1:-}"
if ! printf '%s' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$'; then
  echo "usage: $0 X.Y.Z (no leading v), e.g. $0 0.1.1" >&2
  exit 1
fi

# In-place sed that works with both BSD (macOS) and GNU sed.
replace() {
  sed -i.bak "$1" "$2"
  rm -f "$2.bak"
}

replace "/^\[workspace\.package\]/,/^\[/ s/^version *= *\"[^\"]*\"/version = \"$version\"/" Cargo.toml
replace "s/^  \"version\": *\"[^\"]*\"/  \"version\": \"$version\"/" desktop/src-tauri/tauri.conf.json
replace "s/^  \"version\": *\"[^\"]*\"/  \"version\": \"$version\"/" desktop/package.json

# Workspace crates inherit the version; refresh their Cargo.lock entries (CI builds with --locked).
cargo update --workspace --quiet

cargo_version=$(sed -n '/^\[workspace\.package\]/,/^\[/ s/^version *= *"\([^"]*\)".*/\1/p' Cargo.toml)
conf_version=$(sed -n 's/^  "version": *"\([^"]*\)".*/\1/p' desktop/src-tauri/tauri.conf.json)
pkg_version=$(sed -n 's/^  "version": *"\([^"]*\)".*/\1/p' desktop/package.json)
if [ "$cargo_version" != "$version" ] || [ "$conf_version" != "$version" ] || [ "$pkg_version" != "$version" ]; then
  echo "version update failed: Cargo.toml=$cargo_version tauri.conf.json=$conf_version package.json=$pkg_version" >&2
  exit 1
fi

echo "Sounder is now $version. Next:"
echo "  git commit -am \"Release v$version\""
echo "  git tag -a v$version -m \"What changed in $version\""
echo "  git push origin main v$version"
