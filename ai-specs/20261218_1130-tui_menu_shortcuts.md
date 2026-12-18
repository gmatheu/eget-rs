# One-key shortcuts on the terminal UI menu

**Date:** 2026-12-18

**Feature:** The `--tui` action menu runs an action from a single key: `i`
installs, `u` checks for updates, `r` removes. Before, the only way was to
move the cursor with the arrow keys and press `enter`.

## Clarifications

These decisions were made while implementing the request. Do not re-litigate
them without a reason.

- **The shortcuts are on the action menu only.** On the install, upgrade and
  remove screens, `i`, `u` and `r` are typed into the search, as every other
  letter is: a search for `ripgrep` or `fd` needs them. This keeps the rule of
  [20261214_0907-tui_shortcuts_and_user_flow.md](./20261214_0907-tui_shortcuts_and_user_flow.md)
  that typing always filters, with one exception.
- **Either letter case runs the action.** `i` and `I` both install. A key
  that asks for `shift` is not one key.
- **The menu cannot be searched with `i`, `u` or `r`.** These letters run an
  action instead of joining the query. The other letters still filter the
  three rows.
- **A shortcut with `ctrl` or `alt` is not a shortcut.** `ctrl+u` still
  clears the search.
- **A shortcut clears the search first.** The menu runs the row under the
  cursor when nothing is checked, so a shortcut moves the cursor to its row.
  When a search had filtered that row out, the cursor would have stayed on
  another row and the menu would have run the wrong action. The search is
  cleared, which puts every row back on screen.
- **A shortcut checks nothing.** It confirms with an empty selection, and
  the menu runs the row under the cursor.
- **The menu lists its shortcuts on screen.** A line above the key list of
  the footer reads `i: install • u: upgrade • r: remove`. Screens without
  shortcuts do not have this line.

## Implementation

|File|Responsibility|
|---|---|
|`src/tui.rs`|`PickerModel` has a private `shortcuts: Vec<Option<char>>`, one entry per item, empty by default. `set_shortcuts` sets it. In `PickerModel::update`, an arm before the one that types a letter matches a letter that is a shortcut, without `ctrl` or `alt`, and calls `run_shortcut`. `run_shortcut` clears the query, moves the cursor to the item's row and returns `Flow::Confirm`. `shortcuts_line` builds the footer line. `tui_menu` sets `i`, `u`, `r`.|

## Testing

- **`cargo test`:** five tests in `tui::tests` cover the shortcuts.
  - Each of `u`, `R` and `I` confirms, puts the cursor on its action and
    checks nothing.
  - A shortcut works after a search that filtered its row out.
  - `ctrl+u` and `alt+r` are not shortcuts on the menu.
  - On a screen without shortcuts, `ripgrep` is typed into the query.
  - The menu view lists the shortcuts; another screen's view does not.
- **Pseudo-terminal, no network, isolated `HOME`:** `eget-rs --tui` shows the
  menu with the line `i: install • u: upgrade • r: remove`. `i` and `I` open
  the `Install:` screen. With one package in the installed-state file, `r`
  opens `Remove:` and `u` opens `Check for updates:`, both listing that
  package. `esc` leaves each screen.
