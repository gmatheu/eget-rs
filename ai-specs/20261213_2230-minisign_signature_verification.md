# Minisign signature verification

**Date:** 20261213_2230
**Feature:** `--verify-key <key>` pins a project's minisign public key. When
a key is pinned, an install stops unless the release carries a minisign
signature made with the matching private key.

## Request

Issue #2: downloads were checked with SHA-256 only, against a hash given on
the command line or against a checksum file from the same release. That
catches a corrupted download, not a compromised release, and the tool puts
the extracted file on the user's `PATH`.

## Clarifications

These decisions were made while implementing the request. Do not re-litigate
them without a reason.

- **Only minisign signatures are supported.** The issue also proposed cosign
  signatures. Of the repositories checked for this change, only `ogham/dog`
  shipped a signature file, and it was a `.minisig`. There was no cosign
  sample to test against, so cosign is not implemented.
- **The key is supplied by the user and never taken from the release.**
  `--verify-key` accepts a `minisign.pub` file (with `~` expanded), an HTTP
  or HTTPS URL to one, or the base64 key by itself.
- **The signature covers the asset or its checksum file.** `<asset>.minisig`
  is checked first. Otherwise `<checksum file>.minisig` is checked, and the
  asset is then compared with the signed checksum file itself. The unsigned
  copy of that file is not fetched again.
- **A pinned key with no signature is an error.** Skipping the check would
  defeat the purpose of pinning the key. The message names the files that
  were expected.
- **The other checks still run.** `--verify-sha256` and `--sha256` keep their
  meaning after the signature check.
- **Legacy minisign signatures are accepted.** `PublicKey::verify` is called
  with `allow_legacy = true`, so signatures made by older versions of minisign
  pass. They are still signatures by the pinned key.
- **The key is recorded with the install.** `verify_key` is stored in the
  `options` table of the installed-state file, so `--upgrade-all` verifies
  upgrades without a flag. The Go tool reads that file as a map and ignores
  the key.
- **`verify_key` is a new config key.** It is allowed in `[global]` and in
  repository sections, with the usual precedence. The Go tool ignores unknown
  keys: this was checked by running it with a config file that contains
  `verify_key`.
- **`.minisig` files are not install candidates.** `SystemDetector` skipped
  `.sha256` and `.sha256sum` files only. For `ogham/dog` on `linux/amd64`
  both the archive and its `.minisig` matched, and the install asked the
  user to choose between them.
- **Signature failures are `Error::Signature`.** The install flow prints them
  as `<target>: <message>` and exits with code 1. `--upgrade-all` prints them
  as `✗ <repo>: <message>`. The existing error strings are unchanged.
- **Direct URLs and local files cannot be verified this way.** A release
  lists its files, so a sibling signature can be found. A direct URL does
  not, and a pinned key gives the "no signature found" error.

## Implementation

|File|Responsibility|
|---|---|
|`src/verify.rs`|`signature_asset`, `pick_signature`, `key_text`, `parse_public_key`, `signed_verifier`, `SignedVerifier`. `verify_checksum` holds the checksum comparison shared with `Sha256AssetVerifier`.|
|`src/install.rs`|Uses `signed_verifier` when a key is pinned, prints `Signature verified with <file>`, records `verify_key`.|
|`src/config.rs`|`verify_key` in the global and repository config, in `Options` and `CliOptions`, resolved by `effective_options`.|
|`src/update.rs`|`options_from_table` reads `verify_key` from the installed state.|
|`src/detect.rs`|`SystemDetector` skips `.minisig` files.|
|`src/error.rs`|`Error::Signature`.|
|`Cargo.toml`|`minisign-verify 0.3`. `minisign 0.11` is a development dependency used to sign test data.|

## Testing

- **Unit tests** in `src/verify.rs` sign fixture data with generated keys:
  - a signed checksum file is accepted and covers the asset, and rejects an
    asset that does not match it;
  - another key, a checksum file signed by another key, and a checksum file
    changed after signing are rejected;
  - a signature over the asset itself is accepted and rejects other bytes
    (this uses the second algorithm minisign can produce);
  - the public key is read from a file and as a bare base64 key;
  - signature discovery prefers the asset and requires a signature.
- **Live checks against real releases**, with an isolated `HOME`,
  `EGET_BIN`, and `EGET_CONFIG`:
  - `ogham/dog` with a key that did not sign the release stops with
    `signature verification failed for 'dog-v0.1.0-…-linux-gnu.zip'` and
    exit code 1. The key was given on the command line, in the config file,
    and in the installed state before `--upgrade-all`.
  - `jgm/pandoc` with a pinned key stops with `no signature found for
    'pandoc-3.14-linux-amd64.tar.gz'`, because that release has none.
  - `ogham/dog` without a key installs without asking which asset to use.
- **Go tool:** `go run . --system linux/amd64 -d jgm/pandoc` in the Go
  repository, with a config file containing `verify_key`, downloads the
  archive.
- **Live end-to-end test:** `scripts/smoke.sh` passes.

## Known limits

- No install with a matching key was run against a real release. The author
  of `ogham/dog` publishes the key on a website that did not resolve during
  this work. A successful check is covered by the unit tests only.
