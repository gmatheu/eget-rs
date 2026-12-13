# One API request per upgrade check

**Date:** 20261213_2235
**Feature:** `--upgrade-all` makes one GitHub API request per installed package
when checking for upgrades, and checks up to four packages at the same time.

## Request

Issue #1: `--upgrade-all` made at least two API requests per package and
checked packages one after the other, so a run without a token ran out of the
60 requests per hour at about 30 packages.

## Clarifications

These decisions were made while implementing the request. Do not re-litigate
them without a reason.

- **The latest release is requested once.** `check_for_upgrade` used the finder
  to get the assets of `/releases/latest` and then called `get_latest_tag` for
  the same endpoint to read the tag. `GithubAssetFinder::find_release` now
  returns the whole `Release`, and the check takes `tag_name` from it.
  `find()` still returns the asset URLs and is built on `find_release`.
- **`get_latest_tag` is removed.** It had one caller.
- **The check for a missing tag is unchanged.** A release older than the
  installed one still yields `NoUpgrade`, and an installed tag equal to the
  latest one still means no upgrade.
- **Only the checks run concurrently.** They call the API and touch no file.
  The upgrades run one after the other because each one downloads and rewrites
  the installed-state file.
- **The limit is a constant, not an option.** `CHECK_CONCURRENCY` is 4. Results
  keep the order of the installed list, so the printed report is unchanged.
- **A failing check affects its package only.** It becomes an `Error` result
  with the same text as before.

## Implementation

|File|Responsibility|
|---|---|
|`src/find.rs`|`GithubAssetFinder::find_release` returns the release; `find_match` returns the release it matched.|
|`src/update.rs`|`check_for_upgrade` uses `find_release`. `map_bounded` runs a function over items with a concurrency limit and keeps the input order. `execute_upgrades` checks all candidates through `map_bounded`, then upgrades the outdated ones.|

## Testing

- **Unit tests** in `src/update.rs` cover `map_bounded`: results keep the input
  order and at most `limit` run at a time, four items run at once, and an empty
  list or a limit of 0 is handled.
- **API request count, run against the live API with a token:** an installed
  state with four packages, read with `--rate` before and after
  `--upgrade-all --dry-run`. The previous binary used 8 requests, this one
  uses 4. The dry-run report named the same four packages and the same latest
  tags with both binaries.
- **Live end-to-end test:** `scripts/smoke.sh` passes.
