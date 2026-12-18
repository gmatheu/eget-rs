# Release pipeline fixes, no macOS archives, next minor after a release

**Date:** 2026-12-18

**Feature:** The `Release` and `Dev release` workflows had never completed
since the build matrix moved to `assets.yml`
([20261214_0934-dev_release.md](./20261214_0934-dev_release.md)). This change
makes them pass, stops building macOS archives, and opens the next minor
version after a final release.

## Fixes

- **The build matrix is written on one line.** `$GITHUB_OUTPUT` takes one
  `key=value` per line. The `targets` job of `assets.yml` wrote the matrix
  pretty-printed, and every run failed with `Invalid format '  "include": ['`.
  `jq -c` prints it on one line.
- **The job that publishes the pre-release names the repository.** It has no
  checkout, so `gh` could not read the repository from git and
  `gh release edit` failed with `not a git repository`. `GH_REPO` is set to
  `${{ github.repository }}`.
- **A tag is deleted only when it exists.** GitHub creates the tag of a
  release when the release is published, not when the draft is opened. A
  draft left by a failed run has no tag, and `gh release delete --cleanup-tag`
  failed on it with `HTTP 422: Reference does not exist`. `dev-release.yml`
  asks the GitHub API for the tag before it passes `--cleanup-tag`, in both
  places that delete a release.

## No macOS archives

The macOS targets are removed from `.github/release-targets.json`. A final
release now publishes the two Linux archives and the Windows archive; the
pre-release of `main` publishes the two Linux archives, as before.

GitHub assigned no macOS runner to the `darwin/amd64` job and cancelled it
after 15 minutes with no step run, in every run that created it: runs
49835192715 and both attempts of 50273867180. The `darwin/arm64` job, which
uses the same `macos-latest` label, ran each time. The cause is not known.
The request for macOS archives stays open in
[#22](https://github.com/gmatheu/eget-rs/issues/22); to build them again, add
the two `darwin` lines to `.github/release-targets.json`.

`scripts/install.sh` refuses to run on macOS with a message that says to build
from source, because the archive it would download does not exist.

## Next version after a release

`scripts/next-dev-version.sh` prints `X.(Y+1).0-dev` after a final release
`X.Y.Z`. It printed `X.Y.(Z+1)-dev` before: the next patch was open after a
release. The next minor is open now. After a pre-release `X.Y.Z-<pre>` it
still prints `X.Y.Z-dev`, because `X.Y.Z` has not been released yet.

## Verification

- The `targets` step's script, run locally with `bash -e -o pipefail`: writes
  one `matrix=` line that parses as JSON, with 3 targets for `all` and 2 for
  `linux`, and exits 1 on any other value of `platforms`.
- `gh release list`, run from a directory that is not a git repository: fails
  with `failed to run git`, and succeeds with `GH_REPO` set.
- The tag lookup, run against the repository: finds the tags of `v0.3.0` and
  `v0.2.1-dev.6`, and reports none for the draft `v0.2.1-dev.5`.
- Dev release run 50275378373 on GitHub: opened the draft, built both Linux
  archives, published `v0.2.1-dev.7`, and deleted `v0.2.1-dev.6` and the
  `v0.2.1-dev.5` draft.
- `next-dev-version.sh`: `0.3.0` prints `0.4.0-dev`, `0.2.0-rc.1` prints
  `0.2.0-dev`.

## Known limits

- `v0.3.0` keeps the macOS arm64 archive that an earlier run uploaded. No
  later release has one.
- A rerun of a release published from a commit older than this change builds
  the targets of that commit, because the `release` event reads the workflow
  files from the tag. A release started by hand,
  `gh workflow run release.yml -f tag=<tag>`, builds the targets of `main`:
  the `targets` job checks out `.github/release-targets.json` from the default
  branch, not from the built commit. Run 50326861111 was started before that
  and built the two macOS archives of `v0.3.0` anyway.
