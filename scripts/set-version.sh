#!/usr/bin/env bash
# Rewrite the crate version everywhere it is written down:
# Cargo.toml, Cargo.lock, and the version line of README.md.
#
# Usage: scripts/set-version.sh X.Y.Z[-pre]
set -euo pipefail

version=${1:-}
if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]]; then
  echo "not a semantic version: '$version'" >&2
  exit 1
fi
cd "$(dirname "$0")/.."

# Rewrite the quoted version on the first line matching $1 in file $2.
# $3 is a regex matching the old version on that line.
set_first() {
  local pattern=$1 file=$2 old=$3
  if ! grep -qE "$pattern" "$file"; then
    echo "no line matching '$pattern' in $file" >&2
    exit 1
  fi
  awk -v v="$version" -v p="$pattern" -v o="$old" '
    $0 ~ p && !done { if (match($0, o)) $0 = substr($0, 1, RSTART) v substr($0, RSTART + RLENGTH - 1); done = 1 }
    { print }
  ' "$file" > "$file.tmp"
  cat "$file.tmp" > "$file"
  rm -f "$file.tmp"
}

set_first '^version = ' Cargo.toml '"[^"]*"'
# The lock file is alphabetical, so target the entry that follows eget-rs's name.
awk -v v="$version" '
  /^name = "eget-rs"$/ { own = 1 }
  own && /^version = / { sub(/".*"/, "\"" v "\""); own = 0 }
  { print }
' Cargo.lock > Cargo.lock.tmp
mv Cargo.lock.tmp Cargo.lock
set_first '^- Version `' README.md '`[^`]*`'

# Fail if any of the three did not take.
grep -qF "version = \"$version\"" Cargo.toml || { echo "Cargo.toml not updated" >&2; exit 1; }
awk -v v="version = \"$version\"" '
  /^name = "eget-rs"$/ { own = 1; next }
  own && /^version = / { ok = ($0 == v); own = 0 }
  END { exit ok ? 0 : 1 }
' Cargo.lock || { echo "Cargo.lock not updated" >&2; exit 1; }
grep -qF -- "- Version \`$version\`" README.md || { echo "README.md not updated" >&2; exit 1; }

echo "version set to $version"
