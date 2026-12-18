# eget-rs

A Rust port of [`eget`](https://github.com/zyedidia/eget), the tool that installs
prebuilt binaries straight from GitHub release assets.

```sh
eget-rs jgm/pandoc            # latest release for the host system
eget-rs -t 0.44.0 junegunn/fzf
eget-rs --system darwin/arm64 sharkdp/fd
eget-rs -f eget.1 zyedidia/eget      # extract a single file by glob
eget-rs --verify-sha256 <hash> BurntSushi/ripgrep
eget-rs --list-installed
eget-rs --upgrade-all
eget-rs --tui
```

## Status

- **Fully vibed-coded.** This port was written by an AI coding agent, not by hand.
  Review it before you trust it with anything important.
- It is an independent implementation, not an official release of `eget`. The
  original is the Go project by Zachary Yedidia:
  <https://github.com/zyedidia/eget>. This port lives at
  <https://github.com/gmatheu/eget>.
- It is a Rust reimplementation of the Go tool's behavior; it shares no code
  with the original.
- `--source` is **not supported**. It exits with code 2 and an explanatory
  message.
- Version `0.4.0-dev`. Interfaces and behavior may still change.

## Features

- Install from a `owner/repo` name, a GitHub URL, a direct asset URL, or a
  local archive.
- Pick the right asset for the target OS and architecture, with a manual
  prompt when several real builds match. Checksums, signatures, and system
  packages in a release are not candidates.
- Extract from `.tar.gz`, `.tgz`, `.tar.bz2`, `.tbz`, `.tar.xz`, `.txz`,
  `.tar.zst`, `.tar`, `.zip`, and single-file `.gz`, `.bz2`, `.xz`, `.zst`
  archives.
- Verify a download with `--verify-sha256 <hash>`, or against a sibling
  `.sha256` / `.sha256sum` asset when the release provides one.
- Require a minisign signature made with a pinned public key, with
  `--verify-key <key>`.
- Record installs and use them for `--list-installed`, `--upgrade-all`, and
  `--remove`.
- A fuzzy-search terminal UI for install, bulk upgrade, and remove.
- Config and installed-state files use the same TOML format as the Go tool,
  so both binaries can read each other's state.

## Install

Install the latest release with one command on Linux:

```sh
sh -c "$(curl -fsSL https://raw.githubusercontent.com/gmatheu/eget-rs/main/scripts/install.sh)"
```

The script downloads the archive for your machine, checks it against the
`.sha256` file of the release, and moves the binary to `~/.local/bin`, or to
`/usr/local/bin` when only that directory is writable. Set `EGET_INSTALL_DIR`
to choose another directory and `EGET_RS_TAG` to install a given release.

Or download an archive from a [GitHub release](https://github.com/gmatheu/eget-rs/releases):

| Asset | System |
|---|---|
| `eget-rs-<version>-linux_amd64.tar.gz` | Linux x86-64 (static) |
| `eget-rs-<version>-linux_arm64.tar.gz` | Linux arm64 (static) |
| `eget-rs-<version>-windows_amd64.zip` | Windows x86-64 |

Each archive has a sibling `.sha256` asset, which `eget-rs` uses to verify the
download, so `eget-rs gmatheu/eget-rs` installs `eget-rs` from its own release.

The newest commit on `main` that passes CI is also published as a pre-release,
replaced on every push to `main`. Its tag is `v<version>-dev.<run>`, such as
`v0.4.0-dev.12`; find the current one on the
[releases page](https://github.com/gmatheu/eget-rs/releases). To install it:

```sh
EGET_RS_TAG=v0.4.0-dev.12 sh -c "$(curl -fsSL https://raw.githubusercontent.com/gmatheu/eget-rs/main/scripts/install.sh)"
```

The pre-release holds the two Linux archives only; the Windows archive is
built for final releases. No macOS archive is published: GitHub assigned no
runner to the macOS build and cancelled it in every run, see
[#22](https://github.com/gmatheu/eget-rs/issues/22).

Or build from source with a stable Rust toolchain:

```sh
cargo build --release
# binary: target/release/eget-rs
```

## Usage

```
eget-rs [OPTIONS] TARGET
```

`TARGET` is optional for `--tui`, `--rate`, `--list-installed`,
`--upgrade-all`, and `--download-all`. With no target and none of those flags,
it prints the help.

| Flag | Effect |
|---|---|
| `-t, --tag <TAG>` | Use this release tag instead of the latest one. |
| `--pre-release` | Include pre-releases when picking the latest release. |
| `-s, --system <OS/ARCH>` | Target system, such as `linux/amd64`. `all` matches every choice. Defaults to the host. |
| `-a, --asset <FILTER>` | Only consider assets containing this string. Repeatable. A leading `^` excludes matches. |
| `-f, --file <GLOB>` | Glob that selects which files to extract. |
| `--all` | Extract every candidate file instead of prompting. |
| `--to <PATH>` | Move the extracted file to this path. |
| `-d, --download-only` | Save the asset without extracting it. |
| `--upgrade-only` | Download only if the release is newer than the installed one. |
| `--sha256` | Print the SHA-256 hash of the downloaded asset. |
| `--verify-sha256 <HASH>` | Fail unless the downloaded asset has this SHA-256 hash. |
| `--verify-key <KEY>` | Require a minisign signature by this public key. `KEY` is a `minisign.pub` file, a URL to one, or the base64 key. |
| `-q, --quiet` | Print only essential output. |
| `--dry-run` | Report what would happen without changing anything. |
| `-r, --remove` | Remove `TARGET` from `$EGET_BIN` or the current directory. |
| `--list-installed` | List installed packages. |
| `--upgrade-all` | Upgrade every installed package that has a newer release. |
| `--download-all` | Install every repository section of the config file. |
| `--interactive` | Pick which packages to upgrade. |
| `--tui` | Open the terminal UI menu (install, upgrade, remove). |
| `--rate` | Show the GitHub API rate limit. |
| `-k, --disable-ssl` | Skip SSL verification for downloads. |
| `-v, --version` | Print the version. |

### Terminal UI keys

`--tui` opens a menu with three actions. One key runs an action at once: `i`
installs, `u` checks for updates, `r` removes. `enter` runs the highlighted
action instead. On every screen, typing filters the list, `space` toggles the
row under the cursor, `enter` confirms, `esc` clears the search or quits when
it is empty, and `ctrl+c` quits. The last lines of each screen list its keys.

## Environment

| Variable | Effect |
|---|---|
| `EGET_BIN` | Directory that receives extracted binaries. Defaults to the current directory. |
| `EGET_CONFIG` | Path to the config file. Otherwise the first of `~/.eget.toml`, `./eget.toml`, or `$XDG_CONFIG_HOME/eget/eget.toml` is used. |
| `EGET_GITHUB_TOKEN` | GitHub API token. A value starting with `@` is read from that file. |
| `GITHUB_TOKEN` | Fallback token when `EGET_GITHUB_TOKEN` is not set. |
| `XDG_CONFIG_HOME` | Standard XDG location, used as a fallback for the config and the installed-state file. |

Without a token, the GitHub API allows 60 requests per hour.

Installed packages are recorded in `~/.eget.installed.toml`, or in
$XDG_CONFIG_HOME/eget/installed.toml when that file does not exist.

## Signature verification

A checksum file that ships with a release proves a download was not corrupted.
It does not prove who published the release. `--verify-key` pins the public
key of a project:

```sh
eget-rs --verify-key ~/keys/dog.minisign.pub ogham/dog
```

The release must then contain a minisign signature, `<asset>.minisig` or
`<checksum file>.minisig`, made with the matching private key. A missing
signature, another key, or a changed file stops the install.

The key can also be set per repository in the config file, so `--upgrade-all`
checks upgrades as well:

```toml
["ogham/dog"]
verify_key = "RWQ..."
```

Without a pinned key, installs behave as before.

## Install everything in the config file

Each section of the config file names a package and its options:

```toml
[global]
target = "~/.local/bin"

["sharkdp/fd"]
asset_filters = ["musl"]

["jqlang/jq"]
asset_filters = ["amd64"]
```

`eget-rs --download-all` installs every section in one run, so the file can
set up a new machine:

```sh
eget-rs --download-all --dry-run   # name the asset each package would download
eget-rs --download-all
```

Packages install one after the other, in name order. A package that fails
does not stop the others, and the exit code is 1 when at least one failed.
Other flags on the command line, such as `--system` or `--to`, apply to every
package after its own section. When several assets match, `eget-rs` asks which
one to use, so a terminal is needed unless the section narrows the choice with
`asset_filters`.

## Development

```sh
cargo test
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo build --release && ./scripts/smoke.sh   # live end-to-end test, needs network access
```

The same checks run before each commit if you install the Git hook:

```sh
prek install
```

The hook definitions are in `.pre-commit-config.yaml`, which `prek` reads as
is. They use the local Cargo toolchain and run only when a Rust file is staged.

`scripts/smoke.sh` downloads from real GitHub releases into a temporary
directory and does not touch your real `~/.eget.installed.toml`.

`tests/detection_corpus.rs` runs the asset detector over the asset names of
75 real releases, without network access, and fails when fewer than 72% of
them resolve to one asset. To see the ones that do not:

```sh
cargo test --test detection_corpus -- --nocapture
```

The design record for the port is in
[`ai-specs/20261213_1742-complete_rust_port_of_eget.md`](ai-specs/20261213_1742-complete_rust_port_of_eget.md).
It lists the places where this port deliberately differs from the Go tool.
Later changes, including further differences from the Go tool, are recorded in
[`ai-specs/INDEX.md`](ai-specs/INDEX.md).

## License

This project is licensed under the [MIT License](LICENSE). The original
`eget` is MIT licensed as well; see <https://github.com/zyedidia/eget>.
