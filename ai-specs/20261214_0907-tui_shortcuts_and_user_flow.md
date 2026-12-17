# TUI shortcuts and user flow

**Date:** 20261214_0907
**Feature:** The terminal picker confirms with `enter`, filters as you type,
and separates quitting from confirming.

## Request

Issue #18. The `--tui` screens (action menu, install search, bulk upgrade and
remove) confirmed with `ctrl+d` only, while `enter` toggled a checkbox. Search
was a separate mode entered with `/`. Quitting the action menu launched
`install` instead of exiting.

## Clarifications

These decisions were made while implementing the request. Do not re-litigate
them without a reason.

- **`enter` is the only confirm key.** It replaces `ctrl+d`. On the action
  menu `enter` runs the highlighted action, even when nothing is checked. On
  the bulk screens it confirms the checked rows.
- **Typing always filters.** There is no search mode and no `/` key. The
  `Search:` line is always shown and every printable character without
  `ctrl` or `alt` joins the query.
- **`esc` clears first, then quits.** With a query it clears the query. With
  an empty query it quits. `ctrl+c` always quits.
- **Quit and confirm-nothing are different results.** `run_picker` returns
  `Option<Vec<usize>>`: `None` for quit or error, `Some(indices)` on confirm.
  Before, both were an empty vector, so quitting the menu ran the action under
  the cursor.
- **`Backspace` deletes the last query character.** The plan's key table had
  no row for it, but its test list required it and the old search mode was
  missing it too.
- **Select all and select none moved to `ctrl+a` and `ctrl+n`.** The single
  letters `a` and `n` are typed into the query now.
- **`q`, `j`, `k` and `ctrl+d` are no longer commands.** They are typed as
  query characters, except `ctrl+d`, which does nothing. Quit is `esc` with
  an empty query or `ctrl+c`.
- **Space is not typed.** It toggles the row under the cursor, so a query
  cannot contain a space. This was already the case.
- **New navigation keys.** `PageUp` and `PageDown` move by 10 rows, `Home`
  and `End` jump to the first and last row, `ctrl+u` clears the query.
- **The cursor moves to the best match on every query change.** It used to
  keep its position and was only clamped when the list shrank.

## Key list

|Key|Action|
|---|---|
|typing|Filter the list|
|`Backspace`|Delete the last query character|
|`ctrl+u`|Clear the query|
|`↑` `↓`|Move one row|
|`PageUp` `PageDown`|Move 10 rows|
|`Home` `End`|First row, last row|
|`space`|Toggle the row under the cursor|
|`ctrl+a` `ctrl+n`|Select all visible rows, select none|
|`enter`|Confirm|
|`esc`|Clear the query, or quit when it is empty|
|`ctrl+c`|Quit|

The footer of every screen shows this list.

## Implementation

|File|Responsibility|
|---|---|
|`src/tui.rs`|`PickerModel::update` is one ordered `match` on the key code. The `searching` field is removed. `cursor_page`, `cursor_home` and `cursor_end` are added. `view` always prints the `Search:` line and the new footer. `run_picker` returns an `Option`. `tui_select` and `tui_menu` return early on quit.|

The install screen accepts typing as soon as it opens.

The install search waits for a pause of 300 ms (`SEARCH_DELAY`) before it
queries GitHub. `wait_for_typing_pause` shows the typed query and keeps
reading keys until no key arrives for that long, so one search runs per pause
instead of one per keystroke. A key that changes the query restarts the wait.
An exact `owner/repo` query and an empty query are resolved at once, because
they need no request.

`enter` during the wait looks the current query up first and then picks from
that list, because the list on screen is from the previous query.

The headers are `Choose an action:`, `Install:`, `Check for updates:` and
`Remove:`.

## Testing

- **`cargo test`:** twelve tests in `tui::tests` drive `PickerModel::update`
  with key events: typing filters without `/`, `/` and `q` `a` `n` `j` are
  typed, `Backspace` and `ctrl+u` edit the query, an `alt` combination is
  ignored, `esc` clears then quits, `enter` confirms and `ctrl+d` does not,
  `space` toggles through the filter, `ctrl+a` and `ctrl+n` select the
  visible rows, paging and `Home`/`End`, and `ctrl+c` quits.
- **Pseudo-terminal, no network:** `eget-rs --tui` shows `Choose an action:`;
  `enter` opens the `Install:` screen with an empty `Search:` line; `esc` on
  the menu exits with code 0 and never shows `Install:` (before the change it
  launched the install screen); `ctrl+c` exits with code 0; `ctrl+d` leaves
  the menu on screen; typing `up` leaves only `upgrade`; `esc` clears the
  query and a second `esc` exits; `ctrl+u` clears the query.
- **Pseudo-terminal, with network:** on the install screen, the query
  `zyedidia/eget` shows one candidate, `space` marks it, `esc` clears the
  query and a second `esc` exits with code 0.
- **Search delay, measured in a pseudo-terminal with the same script on the
  binary before and after the delay:** typing `zyedidia/eget` in one burst
  showed its candidate after 6323 ms before and 106 ms after. Before, every
  prefix of the query ran a search. For the query `zy`, which needs a search,
  the results showed after 442 ms before and 752 ms after: the pause of
  300 ms comes first.
- **`enter` during the wait:** typing `zy` and pressing `enter` 50 ms later
  installed the first result of the search for `zy`, the same package that
  the binary without the delay installed when `enter` came after the search.
  This ran with an isolated `HOME` and `EGET_BIN`.
- **No unit test covers the delay.** It reads terminal events and waits on a
  clock, which `cargo test` cannot drive; the pseudo-terminal runs are the
  evidence.
- **Not exercised in a terminal by this change:** the bulk upgrade and remove
  screens, because they need installed packages. They share `tui_select`,
  `run_picker` and `PickerModel::update` with the menu, which was exercised.

## Known limits

- **A search waits for a pause in typing.** Results of a search appear at
  least 300 ms after the last keystroke. The search itself still blocks the
  screen while it runs, as before.
- **A query cannot contain a space**, because `space` toggles the selection.
