# Clear error when a selection needs a terminal

**Date:** 20261213_2245
**Feature:** When several release assets match and no terminal is attached,
`eget-rs` stops with a message that lists the candidates and names `--asset`.

## Request

Issue #4: the numbered prompt of the CLI read its answer from standard input
without checking that a terminal was attached. With standard input closed or
redirected, for example in CI, it printed `Error reading selection` and
exited with code 1. The message did not say how to avoid the prompt.

## Clarifications

These decisions were made while implementing the request. Do not re-litigate
them without a reason.

- **Standard input decides.** The answer is read from standard input, so that
  is the stream checked. The TUI picker checks standard output instead,
  because it draws there. Both are unchanged in the other case.
- **A recorded choice is used before the check.** The install pipeline
  already picks the asset of the previous installation when it is one of the
  candidates. Only a real question needs a terminal.
- **The prompt itself is unchanged.** With a terminal it still prints
  `(1) name`, `Enter selection number:`, and reads a number.
- **`scripts/smoke.sh` no longer reads the config of the caller.** It sets
  `EGET_CONFIG` to a file that does not exist. Before, a real `~/.eget.toml`
  or an `EGET_CONFIG` in the environment was read during the test, so
  settings such as `upgrade_only` changed what the test exercised.

## Implementation

|File|Responsibility|
|---|---|
|`src/install.rs`|`no_terminal_error` builds the message from the candidate list.|
|`src/main.rs`|`user_select` returns that error when standard input is not a terminal.|
|`scripts/smoke.sh`|Isolates `EGET_CONFIG`. Adds a case that installs `astral-sh/uv` for `linux/amd64` with standard input closed.|

## Testing

- **Live, with an isolated `HOME`, `EGET_BIN`, and `EGET_CONFIG`:**
  - `eget-rs --system linux/amd64 astral-sh/uv` with standard input closed
    exits with code 1 and prints `cannot ask which file to use because
    standard input is not a terminal; choose one with --asset <FILTER>.
    Candidates: uv-x86_64-unknown-linux-gnu.tar.gz,
    uv-x86_64-unknown-linux-musl.tar.gz`. Before the change it printed
    `Error reading selection`.
  - The same command with standard input from a pipe gives the same error.
  - With `--asset musl` it installs without a terminal.
  - In a pseudo-terminal, typing `2` installs the second candidate.
  - In a pseudo-terminal with the choice already recorded, the recorded
    asset is used without a question.
- **`scripts/smoke.sh`:** the new case passes and the other cases are
  unchanged. The case fails without the change, because the old message does
  not contain `--asset <FILTER>`.
