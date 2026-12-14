#!/usr/bin/env bash
# Live end-to-end smoke test for eget-rs against real GitHub releases.
#
# Mirrors test/test_eget.go plus the plan's verification commands. Runs against
# the real GitHub API and release CDN.
#
# GITHUB_TOKEN / EGET_GITHUB_TOKEN: optional but recommended (unauthenticated
# GitHub API is limited to 60 req/hour; this script makes ~20 API calls). If
# either is set in the environment, the client uses it automatically.
#
# Usage:
#   cargo build --release && ./scripts/smoke.sh
#   EGET_RS_BIN=/path/to/eget-rs ./scripts/smoke.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# Build (or locate) the binary.
BIN="${EGET_RS_BIN:-}"
if [ -z "$BIN" ]; then
  (cd "$ROOT" && cargo build --release >/dev/null 2>&1) || { echo "release build failed" >&2; exit 1; }
  BIN="$ROOT/target/release/eget-rs"
fi
BIN="$(realpath "$BIN")"
[ -x "$BIN" ] || { echo "binary not executable: $BIN" >&2; exit 1; }

SCRATCH="$(mktemp -d)"
cleanup() { rm -rf "$SCRATCH"; }
trap cleanup EXIT

# Isolate state: installs land in $SCRATCH and record to $SCRATCH/.eget.installed.toml
# so the user's real ~/.eget.installed.toml is untouched. EGET_BIN empty -> cwd.
# EGET_CONFIG points at a file that does not exist, so a real ~/.eget.toml or
# EGET_CONFIG of the caller (with its upgrade_only, asset_filters, ...) is not read.
export HOME="$SCRATCH"
export XDG_CONFIG_HOME="$SCRATCH/.config"
export EGET_BIN=""
export EGET_CONFIG="$SCRATCH/no-such-config.toml"
cd "$SCRATCH"

fail() { echo "FAIL: $*" >&2; exit 1; }
must_file() { [ -f "$1" ] || fail "expected file to exist: $1"; echo "ok: $1 exists"; }

echo "using binary: $BIN"
echo "scratch dir:  $SCRATCH"

echo "== install pandoc (linux/amd64) =="
"$BIN" --system linux/amd64 jgm/pandoc >/dev/null
must_file "pandoc"

echo "== install fd (darwin/amd64) =="
"$BIN" --system darwin/amd64 sharkdp/fd >/dev/null
must_file "fd"

echo "== install ripgrep (windows/amd64, windows-gnu) =="
"$BIN" --system windows/amd64 --asset windows-gnu BurntSushi/ripgrep >/dev/null
must_file "rg.exe"

echo "== extract eget.1 =="
"$BIN" -f eget.1 zyedidia/eget >/dev/null
must_file "eget.1"

echo "== sha256 of a direct download =="
SUM_OUT="$("$BIN" --sha256 --download-only \
  https://github.com/junegunn/fzf/releases/download/0.44.0/fzf-0.44.0-linux_amd64.tar.gz 2>/dev/null)"
echo "$SUM_OUT" | grep -Eq '^[0-9a-f]{64}$' || fail "expected a 64-hex sha256, got: $SUM_OUT"
echo "ok: sha256 $SUM_OUT"

echo "== list-installed =="
LIST_OUT="$("$BIN" --list-installed)"
for repo in jgm/pandoc sharkdp/fd BurntSushi/ripgrep zyedidia/eget; do
  echo "$LIST_OUT" | grep -q "$repo" || fail "list-installed missing: $repo"
done
echo "ok: 4 packages listed"

echo "== upgrade-all --dry-run =="
UP_OUT="$("$BIN" --upgrade-all --dry-run 2>/dev/null)"
echo "$UP_OUT" | grep -q "Dry run" || fail "expected a 'Dry run' report"
echo "ok: dry-run report produced"

echo "== several matching assets without a terminal =="
# uv ships a gnu and a musl build for linux/amd64, so one has to be chosen.
# stdin is closed: the install must stop and say how to choose.
if "$BIN" --system linux/amd64 astral-sh/uv </dev/null >uv.log 2>&1; then
  fail "expected a non-zero exit when several assets match and stdin is not a terminal"
fi
grep -q -- "--asset <FILTER>" uv.log || fail "expected the error to suggest --asset: $(cat uv.log)"
grep -q "linux-musl" uv.log || fail "expected the error to list the candidates: $(cat uv.log)"
echo "ok: stops with a message that names the candidates"

echo "== download-all =="
cat > "$SCRATCH/many.toml" <<EOF
[global]
target = "$SCRATCH"

["sharkdp/fd"]
asset_filters = ["musl"]

["jqlang/jq"]
asset_filters = ["amd64"]
EOF
DL_OUT="$(EGET_CONFIG="$SCRATCH/many.toml" "$BIN" --download-all --dry-run --system linux/amd64 </dev/null 2>/dev/null)"
echo "$DL_OUT" | grep -q "Summary: 2 would be installed, 0 errors" || fail "expected both packages in the report: $DL_OUT"
echo "ok: download-all --dry-run names an asset for both packages"
EGET_CONFIG="$SCRATCH/many.toml" "$BIN" --download-all --quiet --system linux/amd64 </dev/null >/dev/null 2>&1 || fail "download-all failed"
must_file "fd"
must_file "jq"
echo "ok: download-all installed both packages without a terminal"

echo
echo "ALL TESTS PASS"
