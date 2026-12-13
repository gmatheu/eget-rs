# Rust port of eget (`eget-rs`)

**Date:** 20261213_1742
**Feature:** A complete Rust reimplementation of the `eget` GitHub-release binary
downloader as a standalone crate at `/home/gmatheu/Documents/misc/eget-rs`
(sibling of the `eget` Go repo). It is a full working tool — install, extract,
verify, upgrade, remove, and a TUI — with config/installed-state files
**format-compatible** with the Go tool so both binaries can share state.

## Request

Execute an approved, detailed 9-step build plan (durable copy was at
`local://eget-rs-plan.md`; the plan was inlined with the request) to build
`eget-rs` from scratch: new repo, pinned dependencies, then one module per step
(target, github, config, http, verify, find, detect, extract, install+CLI,
update+TUI), each verified before the next. Acceptance gate was a live
end-to-end smoke script (`scripts/smoke.sh`) run against real GitHub releases.

The plan specified: a clap CLI mirroring `flags.go` (flat flag style, no
subcommands), a `ratatui`+`crossterm`+`nucleo`-based fuzzy bulk-select TUI,
**in-process** `--upgrade-all` (not a subprocess re-exec), and
config/installed-state TOML compatible with the Go tool.

### Clarifications

These came up during execution and should **not** be re-litigated or reverted
in future work:

- **`Detector`/`extract` return a 3-tuple, not a `Result`.** The plan's
  signature `Result<(Option<T>, Vec<T>), Error>` cannot express Go's
  `(direct, candidates, error)` triple, where the *multiple-candidate* case
  returns **both** a candidate list **and** an explanatory error
  (`N matches found`, `N candidates for target … found`) that the install flow
  prints (`…: please select manually`). A `Result` is either `Ok` or `Err`, not
  both. Deviated to `(Option<T>, Vec<T>, Option<Error>)` so the exact error
  strings and the prompt-vs-fallback flow survive. Same reasoning for
  `extract::extract`.
- **`normalize_repo_name` has a deliberate Go slicing quirk.** For a GitHub URL
  it returns only the owner (`"user"`), while plain `user/repo` returns
  `"user/repo"`. Port this **byte-identically** — do not "fix" it — or the two
  tools will key installed-state differently and stop sharing state.
- **Do not use `…/releases/download/v0.44.0/fzf-…` in tests/smoke.** fzf tags
  have **no `v` prefix** (`0.44.0`, not `v0.44.0`); that URL 404s. It exists
  only as a *string* in `eget_test.go`. The smoke uses
  `…/download/0.44.0/fzf-0.44.0-linux_amd64.tar.gz`.
- **Keep checksum extraction robust.** Go's `verify.go` hex-decodes from byte
  0, which fails on real ripgrep `.sha256` files (Windows `CertUtil` output,
  hash on its own line). `verify.rs` extracts the 64-hex digest tolerating bare
  hashes, coreutils `sha256sum` lines, and `CertUtil` output. Required for the
  ripgrep smoke case. The `sha256 checksum mismatch` error text is unchanged —
  keep it exact.
- **Bool CLI flags map to `Some(true)`/`None`.** A clap presence flag can only
  force a bool **on**; `None` (unpassed) defers to config. This matches Go's
  `*bool` flag semantics. The library `CliOptions` still accepts an explicit
  `Some(false)` to force a value off for programmatic callers.
- **Scope boundary:** `--source` and `--download-all` were rejected with
  `eget-rs: --download-all and --source are not yet supported in the Rust port`
  and exit code 2. `--download-all` was implemented later, see
  [20261213_2300-download_all.md](20261213_2300-download_all.md). `--source`
  is still rejected.

## Implementation

Code lives in `/home/gmatheu/Documents/misc/eget-rs`. Module map (one per plan
step):

- `Cargo.toml` — pinned deps (see Design Decisions); `edition = "2021"`.
- `src/lib.rs` — module barrel.
- `src/target.rs` — `is_url` (hand-rolled `://` + host), `is_github_url`
  (regex `^(http(s)?://)?github\.com/[\w,\-,_]+/[\w,\-,_]+(.git)?(/)?$`),
  `is_local_file`, `split_github_repo`, `replace_tag_in_url` (exact port),
  `normalize_repo_name` (exact port).
- `src/github.rs` — serde models: `Release`, `Asset`, `RateLimit`,
  `RateLimitResponse`, `GithubErrorBody`.
- `src/config.rs` — `ConfigGlobal`/`ConfigRepository` (all fields `Option<T>`
  so "was this key defined" drives the fallback), `InstalledEntry`/
  `InstalledConfig` (timestamps as `toml::value::Datetime` = unquoted TOML
  datetimes, matching Go's wire format), `expand_tilde`, `load_config`
  (`EGET_CONFIG` → `~/.eget.toml` → `./eget.toml` → XDG; first found wins), the
  installed-state path/load/save, `CliOptions`/`Options`, and
  `effective_options` (precedence **CLI > project > global > default**, tilde
  expanded on the resolved `output`).
- `src/http.rs` — blocking `reqwest` `Client` (rustls, `User-Agent` required by
  the GitHub API, env proxies, `--disable-ssl` via
  `danger_accept_invalid_certs`), `auth_token` (`EGET_GITHUB_TOKEN` then
  `GITHUB_TOKEN`, `@file` reads a token file), `download` (chunked stream +
  `indicatif` progress bar; local-file URLs copy from disk), `get_rate_limit` /
  `format_rate_limit`.
- `src/verify.rs` — `Verifier` trait; `NoVerifier`, `Sha256Printer`,
  `Sha256Verifier` (`--verify-sha256`), `Sha256AssetVerifier` (GETs the sibling
  `*.sha256`/`*.sha256sum`); `checksum_asset`; `pick_verifier` precedence
  (`--verify-sha256` > sum asset > `--sha256` > none); `extract_sha256`.
- `src/find.rs` — `Finder`; `GithubAssetFinder` (tag / `tags/<tag>` /
  pre-release via `/releases` first-page tag, `min_time` freshness filter,
  pagination, 404-on-`tags/…` falls back to `find_match`), `DirectAssetFinder`.
- `src/detect.rs` — `Detector`; OS/Arch regex matchers (incl. linux `anti`
  android + `.appimage$` priority); `SystemDetector`, `AllDetector`,
  `SingleAssetDetector` (with `^` anti-match), `DetectorChain`; reproduces
  `detect.go`'s exact error strings.
- `src/extract.rs` — format dispatch (`.tar.gz`/`.tgz`, `.tar.bz2`/`.tbz`,
  `.tar.xz`/`.txz`, `.tar.zst`, `.tar`, `.zip`, lone `.gz`/`.bz2`/`.xz`/`.zst`,
  passthrough), one streaming pass over the archive entries (only the chosen
  files are read into memory, see
  [20261213_2310-stream_archive_extraction.md](20261213_2310-stream_archive_extraction.md));
  `Chooser` (`BinaryChooser`,
  `GlobChooser`); `ExtractedFile` (+ a directory's subtree as `children` for
  the dir-recursion path); `is_exec`/`rename`/`mode_from`; `extract` triple.
- `src/install.rs` — the find → detect → download → verify → extract → write
  pipeline; previous-recorded-asset fallback before prompting; extraction
  candidate prompt (`bins` + `all`); output-path rules (`--to`, `-`, `$EGET_BIN`,
  `--all`); `record_installation` / `remove_installed` / `list_installed` /
  `render_installed` (Go `%v`-style option formatting).
- `src/update.rs` — `check_for_upgrade` (min-time from the installed binary's
  mtime + release date), `options_from_table`,
  `perform_upgrade` (**in-process** through the shared `install` pipeline, no
  subprocess re-exec), `update_installed_record`, `execute_upgrades`,
  `upgrade_all`, `check_github_token_status`, `render_upgrade_results`.
- `src/tui.rs` — `PickerModel` (nucleo-matcher fuzzy filter, bulk
  multi-select, search-as-you-type), `run_picker` / `run_search_picker`
  (ratatui Paragraph + crossterm events), `tui_select`, `tui_upgrade_all`,
  `tui_install` (GitHub `/search/repositories`, exact `owner/repo` fallback),
  `tui_remove`, `tui_menu` (install / upgrade / remove). Non-TTY falls back to
  "proceed with all".
- `src/main.rs` — clap CLI mirroring `flags.go` (`-t/--tag`, `--pre-release`,
  `--source`, `--to`, `-s/--system`, `-f/--file`, `--all`, `-q/--quiet`,
  `-d/--download-only`, `--upgrade-only`, `-a/--asset`, `--sha256`,
  `--verify-sha256`, `--rate`, `--list-installed`, `--upgrade-all`, `--dry-run`,
  `--interactive`, `-r/--remove`, `-v/--version` → `eget-rs version …`,
  `-D/--download-all`, `-k/--disable-ssl`, `--tui`); routing order =
  version → config → rate → list-installed → upgrade-all → reject
  source → download-all → tui → remove → install; `user_select` prompt
  (`(1) …`, `Enter selection number:`); `Error::NoUpgrade` prints
  `<target>: <err>` and exits 0.
- `scripts/smoke.sh` — live e2e smoke; **isolates `HOME`/`XDG_CONFIG_HOME` to a
  `mktemp -d`** so runs never touch the developer's real
  `~/.eget.installed.toml`.

## Design Decisions

- **Dependencies (pinned as resolved):** `reqwest 0.13` (blocking/json/gzip,
  rustls TLS via `hyper-rustls`), `toml 1.2`, `serde`/`serde_json`, `chrono 0.4`,
  `flate2`, `bzip2 0.6`, `liblzma 0.4`, `zstd 0.14`, `tar 0.4`, `zip 9.9`,
  `glob 0.3`, `regex`, `clap 4` (derive), `indicatif 0.18`, `ratatui 0.30`,
  `crossterm 0.29`, `nucleo-matcher 0.3` (the plan's sanctioned fallback for
  `nucleo`, used because synchronous scoring is simpler).
- **`edition = "2021"`** so `std::env::set_var` stays safe (used to publish a
  config `github_token` as `EGET_GITHUB_TOKEN` for the HTTP layer).
- **Error model:** one `Error` enum (`NoUpgrade`, `Github`, `Sha256Mismatch`,
  `Msg`, `Io`, `Http`) with exact Display text; `Result<T, E = Error>` alias.
  `NoUpgrade` is matched by variant for the "release not newer" no-op.
- **Config/state compatibility:** same TOML keys as the Go tool; timestamps as
  unquoted TOML datetimes (`toml::value::Datetime`) so Go can still parse them;
  `installed` entries keyed by `normalize_repo_name` (including its quirk).
- **Format compatibility is proven by construction:** the Rust binary loads
  and renders the real Go-written `~/.eget.installed.toml`.
- **`effective_options` uses clean precedence** (`CLI > project > global >
  default`) with `Option<T>`-is-`None` as the "key not defined" signal — the
  plan's intended model — rather than replicating Go's per-key fallback quirks.
- **HTTP client** sets `User-Agent` (GitHub API rejects requests without one),
  caps per-request time, and follows redirects (required for
  `/releases/latest/download/…`).

## Testing

- **Unit tests** (`cargo test`) live beside each module and pin behavior:
  `target` (URL/`normalize_repo_name`/`replace_tag_in_url` exact outputs),
  `config` (global→repo fallback + CLI-overrides-project, tilde expansion),
  `verify` (digest accept/reject, `pick_verifier` precedence, checksum formats:
  bare / coreutils / CertUtil), `detect` (each detector against a fixed asset
  list), `extract` (tar.gz/bz2/xz/zst/tar/zip + lone `.gz`, glob vs binary
  chooser, multi-candidate error), `tui` (the `installed_test.go` key
  semantics: `/` + typing filters, `enter` keeps filter, selection maps through
  the filter, `space` toggles in search mode, `esc` clears filter, select
  all/none, confirm/quit).
- **Static checks:** `cargo fmt -- --check`, `cargo clippy --all-targets -- -D warnings`.
- **Live e2e (network):** `cargo build --release && ./scripts/smoke.sh` (or
  `EGET_RS_BIN=… ./scripts/smoke.sh`). Optionally set `GITHUB_TOKEN` /
  `EGET_GITHUB_TOKEN` (unauthenticated API = 60 req/hour). It installs from
  real repos across three platforms, extracts a named file, verifies a
  checksum, prints a direct-download SHA-256, lists installed packages, and
  runs `--upgrade-all --dry-run` — into an isolated scratch `HOME`.
- **TUI (manual):** run `eget-rs --tui` in a real terminal and check
  `/` filters as you type, `space`/`enter` multi-select through the filter,
  `ctrl+d` runs the bulk action, `esc`/`q` exits. This is a terminal-surface
  behavior and is not asserted by `cargo test`; the deterministic key semantics
  are covered by the `tui` model tests, and the render can be observed by
  driving `--tui` in a PTY.
