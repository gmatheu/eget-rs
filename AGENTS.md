# AGENTS.md

Guidance for AI coding agents working in this repository.

## What this is

`eget-rs` is a Rust port of [`eget`](https://github.com/zyedidia/eget), the Go
tool that installs prebuilt binaries from GitHub release assets. This port lives
at <https://github.com/gmatheu/eget>. The whole port was vibed-coded. Assume
nothing was reviewed by a human and verify behavior instead of trusting
existing code.

A Rust reimplementation is free to differ from the Go original. Where it must
not, the lists below say so.

## Read first

- `ai-specs/INDEX.md` and the specs it links to. Each spec records decisions
  made while building a feature.
- The clarifications section of the latest spec before touching the code it
  covers. It lists decisions that were made on purpose.

## Layout

| File | Responsibility |
|---|---|
| `src/main.rs` | CLI flags and command routing. |
| `src/target.rs` | Parsing targets: URLs, `owner/repo`, local files. |
| `src/github.rs` | Types for the GitHub API responses. |
| `src/config.rs` | Config file, installed-state file, option precedence. |
| `src/http.rs` | HTTP client, token lookup, downloads. |
| `src/find.rs` | Locating a release and its assets. |
| `src/detect.rs` | Choosing the asset that matches the target system. |
| `src/extract.rs` | Archive extraction and file selection. |
| `src/verify.rs` | SHA-256 verification. |
| `src/install.rs` | The install pipeline and the installed-state records. |
| `src/download_all.rs` | `--download-all`: every repository section of the config file. |
| `src/update.rs` | Upgrade checks and `--upgrade-all`. |
| `src/tui.rs` | Terminal UI: list model, pickers, menu. |
| `scripts/smoke.sh` | Live end-to-end test against real GitHub releases. |

## Rules

- **State must stay compatible with the Go tool.** `~/.eget.toml` and
  `~/.eget.installed.toml` use the Go tool's TOML keys. Timestamps are
  unquoted TOML datetimes. Do not change key names or the file format without
  checking that the Go tool can still read the result.
- **Do not "fix" `normalize_repo_name`.** For a GitHub URL it returns only the
  owner, and for `owner/repo` it returns `owner/repo`. This matches Go and
  keys the installed-state file.
- **`Detector` and `extract` return a triple**, `(direct, candidates, error)`
  and its equivalents. The multiple-candidate case returns both a candidate
  list and an error. Do not convert them to `Result`.
- **Error strings are part of the interface.** The install flow prints them and
  `NoUpgrade` is detected by variant. Keep the wording as it is.
- **Checksum extraction stays tolerant.** It accepts a bare hash, a
  `sha256sum` line, and Windows `CertUtil` output.
- **Boolean CLI flags map to `Some(true)` or `None`.** An unpassed flag defers
  to the config file.
- **`--source` is rejected** with exit code 2. Do not implement it unless the
  task asks for it.
- **Upgrades run in-process** through the shared install pipeline. Do not
  re-exec the binary.
- Keep `edition = "2021"` unless `std::env::set_var` is no longer used; the
  code relies on it to publish a config `github_token`.

## Checks

Run these before handing over a change:

```sh
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo test
```

For a change on the install, upgrade, extraction, or verification path, also
run the live end-to-end test:

```sh
cargo build --release && ./scripts/smoke.sh
```

It needs network access and makes about 20 GitHub API calls. Set `GITHUB_TOKEN`
to avoid the 60 requests-per-hour limit for unauthenticated clients. The script
installs into a temporary `HOME` and leaves your real state alone.

For a change to the terminal UI, also run `eget-rs --tui` in a real terminal
and exercise the keys: typing filters, `space` toggles, `enter` runs the
action, `esc` clears the search and exits when the search is empty, `ctrl+c`
exits. `cargo test` covers only the list model, not the rendering.

Unit tests sit in the module they cover. Add a test for a new rule or a bug
fix, next to the existing ones.

## Docs

Update `README.md` when a flag, an environment variable, a config key, or a
supported format changes. Record new features and intentional deviations from
the Go tool in `ai-specs/` and link them from `ai-specs/INDEX.md`.
