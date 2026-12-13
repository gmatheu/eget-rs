# Install script and crates.io metadata

**Date:** 20261213_2232
**Feature:** `scripts/install.sh` installs the latest `eget-rs` release with
one command on Linux and macOS. `Cargo.toml` carries the metadata that
crates.io shows and lists what the crate contains.

## Request

Issue #3: the only ways to get `eget-rs` were downloading an archive from the
releases page or building from source. Go `eget` also offers an install
script, Homebrew, Chocolatey, and `go install`.

## Clarifications

These decisions were made while implementing the request. Do not re-litigate
them without a reason.

- **The script does not call the GitHub API.** The first version read
  `releases/latest` of the API for the tag and failed with a 403 when the
  unauthenticated limit of 60 requests per hour was used up. The script now
  follows the redirect of `https://github.com/<repo>/releases/latest`, which
  ends in the tag. An installer must work for people who share an IP address.
- **The checksum is checked before anything is extracted.** The archive is
  compared with the `.sha256` file of the release. A mismatch stops the
  script before the binary is written.
- **The script needs `curl` or `wget`, `tar`, and `sha256sum` or `shasum`.**
  It is POSIX `sh`, so it runs on a default macOS and on a minimal Linux.
- **Windows is not handled.** Its release is a `.zip`, and the script does not
  run in a plain Windows shell.
- **The install directory is `~/.local/bin`, else `/usr/local/bin`.** The
  first one that can be created and written to is used. `EGET_INSTALL_DIR`
  chooses another directory. The script prints a note when the directory is
  not on `PATH`.
- **`EGET_RS_TAG` selects a release and `EGET_RS_RELEASES_URL` another
  location of the release files.** The second one also makes the script
  testable against a local server.
- **The crate contains `src`, `README.md`, and `LICENSE`.** Without `include`
  it also packaged the specs, the workflows, and the scripts.

## Implementation

|File|Responsibility|
|---|---|
|`scripts/install.sh`|Finds the latest tag, downloads the archive and its checksum for the host, verifies the checksum, moves the binary to the install directory.|
|`Cargo.toml`|`description`, `repository`, `readme`, `keywords`, `categories`, and `include` for the crate.|
|`README.md`|The one-command install.|

## Testing

- **Install script, run on Linux amd64:**
  - with `curl` and with `wget` only, it installs `v0.1.0` and prints
    `eget-rs version 0.1.0`;
  - with `EGET_RS_TAG=v0.1.0` it installs that release;
  - without `EGET_INSTALL_DIR` it installs into `~/.local/bin` of the test
    `HOME`;
  - from a local server whose checksum file was changed, it stops with
    `checksum mismatch for eget-rs-0.1.0-linux_amd64.tar.gz` and writes no
    binary;
  - for a tag that has no release, it stops with `could not download`.
- **Crate:** `cargo publish --dry-run` packages 20 files and builds the
  package.

## Not done

- **Publishing to crates.io.** It needs the owner's registry token, so
  `cargo install eget-rs` does not work yet. The crate is ready: publishing
  from a checkout of a release tag is `cargo publish`.
- **Homebrew.** It needs a tap repository, which does not exist yet.
- **macOS.** The script was not run on macOS. Its macOS parts are the
  `darwin` name of the archive and the `shasum` fallback.
