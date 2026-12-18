#!/bin/sh
# Install eget-rs from a GitHub release of gmatheu/eget-rs.
#
# Downloads the archive for this machine, checks it against the `.sha256`
# file of the release, and moves the binary into a directory on PATH.
#
#   sh install.sh                               # latest release
#   EGET_RS_TAG=v0.1.0 sh install.sh            # a given release tag
#   EGET_INSTALL_DIR=~/bin sh install.sh        # where the binary goes
#   EGET_RS_RELEASES_URL=<url> sh install.sh    # another mirror of the release files
#
# Needs curl or wget, tar, and sha256sum or shasum.

set -eu

REPO="${EGET_RS_REPO:-gmatheu/eget-rs}"
TAG="${EGET_RS_TAG:-}"
INSTALL_DIR="${EGET_INSTALL_DIR:-}"
RELEASES_URL="${EGET_RS_RELEASES_URL:-https://github.com/$REPO/releases/download}"

fail() {
  echo "eget-rs install: $*" >&2
  exit 1
}

os=$(uname -s | tr '[:upper:]' '[:lower:]')
case "$os" in
  linux) ;;
  darwin) fail "no macOS archive is published; build it with: cargo build --release" ;;
  *) fail "unsupported operating system: $os" ;;
esac

arch=$(uname -m)
case "$arch" in
  x86_64 | amd64) arch=amd64 ;;
  aarch64 | arm64) arch=arm64 ;;
  *) fail "unsupported architecture: $arch" ;;
esac

if command -v curl >/dev/null 2>&1; then
  download() { curl -fsSL "$1" -o "$2"; }
  latest_tag() { curl -fsSL -o /dev/null -w '%{url_effective}' "$1" | sed 's|.*/tag/||'; }
elif command -v wget >/dev/null 2>&1; then
  download() { wget -q "$1" -O "$2"; }
  latest_tag() { wget -q -S --spider "$1" 2>&1 | sed -n 's|.*[Ll]ocation: .*/tag/\([^[:space:]]*\).*|\1|p' | tail -n 1; }
else
  fail "need curl or wget"
fi

command -v tar >/dev/null 2>&1 || fail "need tar"

if command -v sha256sum >/dev/null 2>&1; then
  sha256_of() { sha256sum "$1" | awk '{print $1}'; }
elif command -v shasum >/dev/null 2>&1; then
  sha256_of() { shasum -a 256 "$1" | awk '{print $1}'; }
else
  fail "need sha256sum or shasum"
fi

if [ -z "$TAG" ]; then
  # `releases/latest` redirects to the page of the latest release, so no API
  # request is needed.
  TAG=$(latest_tag "https://github.com/$REPO/releases/latest")
  [ -n "$TAG" ] || fail "could not find the latest release of $REPO"
fi

version=${TAG#v}
archive="eget-rs-$version-${os}_${arch}.tar.gz"
base="$RELEASES_URL/$TAG"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

echo "Downloading $TAG for $os/$arch"
download "$base/$archive" "$tmp/$archive" \
  || fail "could not download $base/$archive"
download "$base/$archive.sha256" "$tmp/$archive.sha256" \
  || fail "could not download $base/$archive.sha256"

expected=$(awk 'NR == 1 { print $1 }' "$tmp/$archive.sha256")
actual=$(sha256_of "$tmp/$archive")
[ -n "$expected" ] && [ "$actual" = "$expected" ] \
  || fail "checksum mismatch for $archive: expected $expected, got $actual"
echo "Checksum verified"

tar -xzf "$tmp/$archive" -C "$tmp" eget-rs
chmod +x "$tmp/eget-rs"

if [ -z "$INSTALL_DIR" ]; then
  for dir in "$HOME/.local/bin" /usr/local/bin; do
    if mkdir -p "$dir" 2>/dev/null && [ -w "$dir" ]; then
      INSTALL_DIR=$dir
      break
    fi
  done
fi
[ -n "$INSTALL_DIR" ] || fail "found no writable install directory; set EGET_INSTALL_DIR"
mkdir -p "$INSTALL_DIR"
mv "$tmp/eget-rs" "$INSTALL_DIR/eget-rs" \
  || fail "could not move the binary to $INSTALL_DIR; set EGET_INSTALL_DIR"

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) echo "Add $INSTALL_DIR to PATH to run eget-rs" ;;
esac
"$INSTALL_DIR/eget-rs" --version
