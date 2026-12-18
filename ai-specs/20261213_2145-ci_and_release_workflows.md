# CI and release workflows

**Date:** 20261213_2145
**Feature:** Two GitHub Actions workflows. `.github/workflows/ci.yml` runs the
repository checks on every push to `main`. `.github/workflows/release.yml`
builds one archive per platform when a GitHub release is published, uploads
them to that release, and then sets `main` to the next development version.

## Request

Add a workflow to build on push to `main`, and a workflow that builds and
publishes to GitHub releases when a release is generated, bumping the version
and setting the next development version on release.

## Clarifications

These decisions were made while implementing the request. Do not re-litigate
them without a reason.

- **A release is a published GitHub release with a `vX.Y.Z` tag.** The release
  workflow triggers on `release: published`. The tag must be `vX.Y.Z` or
  `vX.Y.Z-<pre>`; any other tag name fails the run instead of publishing
  binaries that report the wrong version.
- **Published binaries report the released version.** `eget-rs --version` and
  the HTTP user agent read `CARGO_PKG_VERSION`, so the build first runs
  `scripts/set-version.sh <version>` on a throwaway checkout of the tag. This
  covers a tag made on a commit whose `Cargo.toml` still says `<version>-dev`.
- **The next development version is committed to `main` after the assets are
  uploaded.** `scripts/next-dev-version.sh` prints it:
  - after a final release `X.Y.Z`, the next version is `X.(Y+1).0-dev`
    (changed from `X.Y.(Z+1)-dev` on 2026-12-18; see
    [20261218_1030-release_pipeline_fixes.md](./20261218_1030-release_pipeline_fixes.md));
  - after a pre-release `X.Y.Z-<pre>`, the next version is `X.Y.Z-dev`, because
    `X.Y.Z` itself has not been released yet.
- **The bump is idempotent and never moves `main` backwards.** The `bump` job
  compares the version in `main`'s `Cargo.toml` with the released version,
  ignoring any `-` suffix. If they differ, `main` was already bumped or the
  release is for an older tag, and the job exits without committing. A rerun
  of the workflow therefore changes nothing.
- **The version lives in three files, all updated together.** `Cargo.toml`,
  the `eget-rs` entry in `Cargo.lock`, and the `- Version \`X\`` line of
  `README.md`. `scripts/set-version.sh` rewrites all three and fails if one of
  them does not match the expected shape.
- **CI runs on every push to `main` and every pull request.** It runs the
  checks listed in `AGENTS.md`: `cargo fmt -- --check`, `cargo clippy
  --all-targets -- -D warnings`, `cargo test`, `cargo build --release`. The
  pull request trigger was added so a change cannot be merged without the
  checks having run on it.
- **Linux binaries are static.** They are built against `musl` so one archive
  runs on any glibc version. macOS and Windows binaries are built on their
  own platforms.
- **Asset names follow the `os_arch` convention the detector already
  matches.** `eget-rs-<version>-<os>_<arch>.tar.gz`, or `.zip` on Windows.
  Each archive has a sibling `<archive>.sha256` file in `sha256sum` format.
  The detector skips names ending in `.sha256`, so the checksum files do not
  become install candidates.
- **The workflow can also be started by hand with a release tag.** A run
  started by `release: published` uses the workflow file stored at the tag's
  commit, so fixing the workflow does not repair a failed run. Re-running is
  `gh workflow run release.yml -f tag=vX.Y.Z`, which uses the workflow file on
  `main` and uploads with `--clobber`. The version bump job is safe to repeat.
- **Checksums are written per platform.** Linux and macOS use `shasum`. Windows
  uses PowerShell `Get-FileHash`, because Git Bash on the Windows runner ships
  neither `sha256sum` nor `shasum`. Every file has the `sha256sum` layout,
  `<hash>  <file>`.

## Implementation

|File|Responsibility|
|---|---|
|`.github/workflows/ci.yml`|Checks on push to `main`.|
|`.github/workflows/release.yml`|Calls `assets.yml`, then the `bump` job sets the next development version on `main`. The build matrix moved to `assets.yml` on 2026-12-14; see [20261214_0934-dev_release.md](./20261214_0934-dev_release.md).|
|`scripts/set-version.sh`|Rewrites the version in `Cargo.toml`, `Cargo.lock`, and `README.md`.|
|`scripts/next-dev-version.sh`|Prints the development version that follows a released one.|
|`.github/workflows/assets.yml`|Reusable workflow: five-target build matrix, packaging, and upload to a release.|

### Release targets

|Runner|Target|Asset|
|---|---|---|
|`ubuntu-latest`|`x86_64-unknown-linux-musl`|`eget-rs-<version>-linux_amd64.tar.gz`|
|`ubuntu-24.04-arm`|`aarch64-unknown-linux-musl`|`eget-rs-<version>-linux_arm64.tar.gz`|
|`macos-latest`|`aarch64-apple-darwin`|`eget-rs-<version>-darwin_arm64.tar.gz`|
|`macos-latest`|`x86_64-apple-darwin`|`eget-rs-<version>-darwin_amd64.tar.gz`|
|`windows-latest`|`x86_64-pc-windows-msvc`|`eget-rs-<version>-windows_amd64.zip`|

### Known limits

- A commit pushed by the `bump` job uses `GITHUB_TOKEN`, and GitHub does not
  run workflows for such pushes. The CI workflow does not run on the bump
  commit by itself; it runs on the next push to `main`.
- The `bump` job pushes directly to `main`. A branch protection rule that
  requires a pull request or a review makes that push fail, and the version
  has to be bumped by hand.
- The `bump` job does not bump when the released version does not match the
  version `main` is at, for example a patch release cut from a maintenance
  branch.

## Testing

- **Version scripts, run in a temporary clone:** `set-version.sh` updates the
  three files for a final and a pre-release version, is a no-op on a rerun,
  rejects a non-semantic version, and fails when the README line is missing.
  `cargo metadata --offline` accepts the rewritten lock file. The `bump` step's
  script bumps once, then skips on a rerun and on an older release tag.
- **Linux build, run in an `ubuntu:24.04` container:** `set-version.sh`,
  `cargo build --release --locked --target x86_64-unknown-linux-musl`, and the
  packaging commands produce a statically linked binary that prints the forced
  version and a checksum file that `sha256sum -c` accepts.
- **Asset names, checked against `detect::new_system_detector`:** with the
  five archives and their `.sha256` siblings as the asset list, every target
  system resolves to exactly its own archive.
- **First run on GitHub, release `v0.1.0`:** the Linux amd64, Linux arm64,
  macOS arm64, and macOS Intel jobs uploaded their archives and checksum
  files. `sha256sum -c` accepted each checksum file, and the Linux amd64
  archive held a statically linked binary printing `eget-rs version 0.1.0`.
  The Windows job failed with `shasum: command not found`, which is why the
  Windows checksum now comes from PowerShell. The Windows job has not run
  since that change, and the `Get-FileHash` call was only checked against a
  stand-in script.
