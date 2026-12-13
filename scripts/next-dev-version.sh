#!/usr/bin/env bash
# Print the development version that follows a released one.
#
#   0.1.0       -> 0.1.1-dev   (after a final release, the next patch is open)
#   0.2.0-rc.1  -> 0.2.0-dev   (after a pre-release, 0.2.0 is still to come)
#
# Usage: scripts/next-dev-version.sh X.Y.Z[-pre]
set -euo pipefail

released=${1:-}
if [[ ! "$released" =~ ^([0-9]+)\.([0-9]+)\.([0-9]+)(-[0-9A-Za-z.-]+)?$ ]]; then
  echo "not a semantic version: '$released'" >&2
  exit 1
fi
if [[ -n "${BASH_REMATCH[4]}" ]]; then
  echo "${BASH_REMATCH[1]}.${BASH_REMATCH[2]}.${BASH_REMATCH[3]}-dev"
else
  echo "${BASH_REMATCH[1]}.${BASH_REMATCH[2]}.$((BASH_REMATCH[3] + 1))-dev"
fi
