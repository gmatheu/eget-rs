# Detection corpus and detector fixes

**Date:** 20261213_2250
**Feature:** An offline test runs the asset detector over the asset names of
75 real releases and fails when the detection rate drops below the recorded
one. The first run led to four fixes in the detector.

## Request

Issue #5: choosing the asset that matches the target system is the core job
of the tool, but its coverage was not measured. The detector was tested
against one fixed asset list and four repositories in `scripts/smoke.sh`.

## Clarifications

These decisions were made while implementing the request. Do not re-litigate
them without a reason.

- **The corpus is a snapshot.** It holds the asset names of the latest
  release of 75 repositories, collected from the GitHub API on 2026-12-13,
  in `tests/fixtures/detection_corpus.toml`. The test does not use the
  network, so it gives the same result on every run.
- **A pair counts when the release has a build for the system.** Each
  repository is checked for `linux/amd64`, `linux/arm64`, `darwin/amd64`,
  `darwin/arm64`, and `windows/amd64`. A pair is skipped when no asset names
  the system, or when the assets that do are for another architecture. A
  release without a Windows build is not a miss.
- **A hit is exactly one asset.** A pair resolves when the detector returns
  one asset without a choice to make.
- **The test fails below the recorded rate.** The rate is 72%. Raising it
  after an improvement is welcome. A drop means the detector got worse.
- **The test prints every miss.** Run
  `cargo test --test detection_corpus -- --nocapture` to see each pair that
  does not resolve, with the candidate names.
- **The detector differs from the Go tool in four places.** They are listed
  under Fixes. The Go tool asks the user to choose in each of these cases.

## Fixes

Each fix was a miss in the corpus and has a unit test in `src/detect.rs`.

|Fix|Example|
|---|---|
|Files that accompany a release are not candidates: checksums, signatures, attestations (`.sha256`, `.sha256sum`, `.sha512`, `.sha`, `.shasum`, `.txt`, `.minisig`, `.sig`, `.asc`, `.pem`, `.b3`, `.proof`, `.json`, `.bsdiff`).|`k9s` listed 5 candidates for `linux/amd64`: the archive, its `.sbom.json`, and three packages.|
|Packages for a system package manager are not candidates (`.deb`, `.rpm`, `.apk`, `.msi`, `.pkg`). `eget-rs` cannot extract them.|`cli/cli` listed the `.deb` and the `.rpm` next to the archive.|
|`win64` and `linux64` name the 64-bit x86 architecture.|`neovim` for `windows/amd64`: `nvim-win64.zip` next to `nvim-win64.msi`.|
|A priority file must also be built for the architecture.|`neovim` for `linux/amd64` listed `nvim-linux-arm64.appimage` next to the `x86_64` one.|

## Result

| |Pairs with a build|Resolve to one asset|Rate|
|---|---|---|---|
|Before the fixes|328|160|48%|
|After the fixes|326|235|72%|

The number of pairs with a build changes because `.msi` and `.pkg` files
were what made some releases count as having a build for a system.

## The 91 remaining misses

All of them offer several real builds. Choosing one is a product decision,
not a detector defect. Until it is made, the user chooses or sets `--asset`
or `asset_filters`.

|Kind|Pairs|Example|
|---|---|---|
|A glibc and a musl build|about 40|`ripgrep-16.0.0-x86_64-unknown-linux-gnu.tar.gz` and `…-musl.tar.gz`|
|The same build in two containers|18|`minikube-linux-amd64` and `minikube-linux-amd64.tar.gz`; `yazi-…-gnu.zip` and `…-musl.zip`|
|`windows-gnu` and `windows-msvc`|5|`fd-v10.5.2-x86_64-pc-windows-gnu.zip` and `…-msvc.zip`|
|Differently named variants|about 28|`atuin-…` and `atuin-server-…`; `hugo_…` and `hugo_extended_…`; `jq-linux-amd64` and `jq-linux64`|

Two rules would resolve most of them and need a decision:

- **Prefer one of two equivalent containers.** A compressed tar over a zip,
  and an archive over the bare binary. The contents are the same, so the
  choice cannot be wrong.
- **Prefer the glibc build over the musl one on a glibc system, and the
  reverse on a musl system such as Alpine.** For Windows, prefer `msvc`.
  This depends on the libc of the host, which the tool does not read yet.

## Testing

- `cargo test` runs `tests/detection_corpus.rs` offline. It prints the rate
  and the list of misses and checks that the rate is at least 72%.
- Unit tests in `src/detect.rs` cover the four fixes with asset names of the
  releases that showed them.
- Live: `eget-rs --system linux/amd64 -q derailed/k9s` with standard input
  closed installs `k9s` without asking which asset to use. Before the fix it
  listed 5 candidates.
- `scripts/smoke.sh` passes.
