//! Terminal picker UI: fuzzy search + bulk multi-select over install/upgrade/remove.
//!
//! Stack: `ratatui` (render), `crossterm` (events), `nucleo-matcher` (fuzzy).

use std::collections::HashSet;
use std::io::IsTerminal;
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use nucleo_matcher::{Matcher, Utf32Str};
use ratatui::backend::CrosstermBackend;
use ratatui::widgets::Paragraph;
use ratatui::Terminal;

use crate::config::Options;
use crate::error::{msg, Result};
use crate::http::Client;
use crate::install::{install_auto, remove_installed, InstallOutcome};
use crate::update::{
    all_candidates, execute_upgrades, render_upgrade_results, UpgradeCandidate, UpgradeResult,
};

/// One selectable row.
#[derive(Clone)]
pub struct Item {
    /// Fuzzy-match key (e.g. `owner/repo`).
    pub key: String,
    /// Display text (e.g. `owner/repo (current: v1.2)`).
    pub label: String,
}

/// Result of processing one key event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Flow {
    Continue,
    Confirm,
    Quit,
}

/// The picker state, testable without a terminal.
pub struct PickerModel {
    pub items: Vec<Item>,
    pub query: String,
    pub filtered: Vec<usize>,
    pub cursor: usize,
    pub selected: HashSet<usize>,
    pub action_label: String,
    /// The key that runs each item at once, in either letter case, in the
    /// order of `items`. Empty when the screen has no such keys, so every
    /// letter is typed into the query instead.
    shortcuts: Vec<Option<char>>,
    done: bool,
}

impl PickerModel {
    pub fn new(items: Vec<Item>, action_label: &str) -> Self {
        let filtered = (0..items.len()).collect();
        PickerModel {
            items,
            query: String::new(),
            filtered,
            cursor: 0,
            selected: HashSet::new(),
            action_label: action_label.to_string(),
            shortcuts: Vec::new(),
            done: false,
        }
    }

    pub fn set_items(&mut self, items: Vec<Item>) {
        self.items = items;
        self.apply_filter();
    }

    /// Give each item a key that runs it at once, in either letter case.
    /// `None` leaves an item without one.
    pub fn set_shortcuts(&mut self, keys: Vec<Option<char>>) {
        self.shortcuts = keys;
    }

    /// The index of the item that `c` runs, when `c` is a shortcut.
    fn shortcut_target(&self, c: char) -> Option<usize> {
        self.shortcuts
            .iter()
            .position(|k| k.is_some_and(|k| k.eq_ignore_ascii_case(&c)))
    }

    fn apply_filter(&mut self) {
        let query = self.query.trim().to_string();
        if query.is_empty() {
            self.filtered = (0..self.items.len()).collect();
        } else {
            let mut matcher = Matcher::default();
            let mut scored: Vec<(usize, u16)> = Vec::new();
            for (i, it) in self.items.iter().enumerate() {
                let mut hbuf = Vec::new();
                let mut nbuf = Vec::new();
                let hay = Utf32Str::new(&it.key, &mut hbuf);
                let needle = Utf32Str::new(&query, &mut nbuf);
                if let Some(score) = matcher.fuzzy_match(hay, needle) {
                    scored.push((i, score));
                }
            }
            scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            self.filtered = scored.into_iter().map(|(i, _)| i).collect();
        }
        self.cursor = 0;
    }

    fn cursor_up(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
        }
    }
    fn cursor_down(&mut self) {
        if self.cursor + 1 < self.filtered.len() {
            self.cursor += 1;
        }
    }
    fn cursor_page(&mut self, down: bool) {
        let last = self.filtered.len().saturating_sub(1);
        self.cursor = if down {
            self.cursor.saturating_add(10).min(last)
        } else {
            self.cursor.saturating_sub(10)
        };
    }
    fn cursor_home(&mut self) {
        self.cursor = 0;
    }
    fn cursor_end(&mut self) {
        self.cursor = self.filtered.len().saturating_sub(1);
    }
    fn toggle(&mut self) {
        if let Some(&idx) = self.filtered.get(self.cursor) {
            if !self.selected.remove(&idx) {
                self.selected.insert(idx);
            }
        }
    }
    fn select_all(&mut self) {
        for &i in &self.filtered {
            self.selected.insert(i);
        }
    }
    fn select_none(&mut self) {
        self.selected.clear();
    }

    /// The item index under the cursor (through the filter).
    pub fn cursor_index(&self) -> Option<usize> {
        self.filtered.get(self.cursor).copied()
    }

    pub fn selected_indices(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self.selected.iter().copied().collect();
        v.sort_unstable();
        v
    }

    /// Drive the model with one key event. Typing filters, `enter` confirms, `esc` clears or quits.
    pub fn update(&mut self, key: KeyEvent) -> Flow {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);

        match key.code {
            KeyCode::Char('c') if ctrl => {
                self.done = true;
                Flow::Quit
            }
            KeyCode::Char('u') if ctrl => {
                self.query.clear();
                self.apply_filter();
                Flow::Continue
            }
            KeyCode::Char('a') if ctrl => {
                self.select_all();
                Flow::Continue
            }
            KeyCode::Char('n') if ctrl => {
                self.select_none();
                Flow::Continue
            }
            // A shortcut runs its item: the row under the cursor is what the
            // menu runs, so move the cursor there and confirm.
            KeyCode::Char(c) if !ctrl && !alt && self.shortcut_target(c).is_some() => {
                self.run_shortcut(c)
            }
            KeyCode::Enter => {
                self.done = true;
                Flow::Confirm
            }
            KeyCode::Esc => {
                if self.query.is_empty() {
                    self.done = true;
                    Flow::Quit
                } else {
                    self.query.clear();
                    self.apply_filter();
                    Flow::Continue
                }
            }
            KeyCode::Backspace => {
                self.query.pop();
                self.apply_filter();
                Flow::Continue
            }
            KeyCode::Up => {
                self.cursor_up();
                Flow::Continue
            }
            KeyCode::Down => {
                self.cursor_down();
                Flow::Continue
            }
            KeyCode::PageUp => {
                self.cursor_page(false);
                Flow::Continue
            }
            KeyCode::PageDown => {
                self.cursor_page(true);
                Flow::Continue
            }
            KeyCode::Home => {
                self.cursor_home();
                Flow::Continue
            }
            KeyCode::End => {
                self.cursor_end();
                Flow::Continue
            }
            KeyCode::Char(' ') => {
                self.toggle();
                Flow::Continue
            }
            KeyCode::Char(c) if !ctrl && !alt => {
                self.query.push(c);
                self.apply_filter();
                Flow::Continue
            }
            _ => Flow::Continue,
        }
    }

    /// Run the item of shortcut `c`: clear the query, so that its row is on
    /// screen even when the query filtered it out, move the cursor to it and
    /// confirm.
    fn run_shortcut(&mut self, c: char) -> Flow {
        let item = self.shortcut_target(c).unwrap();
        self.query.clear();
        self.apply_filter();
        self.cursor = self.filtered.iter().position(|&i| i == item).unwrap_or(0);
        self.selected.clear();
        self.done = true;
        Flow::Confirm
    }

    /// One line listing the shortcuts, or an empty string when there are none.
    fn shortcuts_line(&self) -> String {
        if self.shortcuts.iter().all(Option::is_none) {
            return String::new();
        }
        let names: Vec<String> = self
            .shortcuts
            .iter()
            .zip(&self.items)
            .filter_map(|(k, it)| k.map(|k| format!("{}: {}", k.to_ascii_lowercase(), it.label)))
            .collect();
        names.join(" • ")
    }

    pub fn view(&self) -> String {
        let mut s = format!("{}:\n\n", self.action_label);
        s.push_str(&format!("Search: {}\n", self.query));
        for (i, &idx) in self.filtered.iter().enumerate() {
            let cursor = if self.cursor == i { ">" } else { " " };
            let checkbox = if self.selected.contains(&idx) {
                "[✓]"
            } else {
                "[ ]"
            };
            s.push_str(&format!(
                "{} {} {}\n",
                cursor, checkbox, self.items[idx].label
            ));
        }
        s.push('\n');
        if !self.shortcuts_line().is_empty() {
            s.push_str(&format!("{}\n", self.shortcuts_line()));
        }
        s.push_str("↑/↓: navigate • pgup/pgdn: page • home/end: first/last • space: select • enter: confirm\n");
        s.push_str("ctrl+a: select all • ctrl+n: select none • ctrl+u: clear search • esc: clear search / quit • ctrl+c: quit\n");
        s
    }
}

type Term = Terminal<CrosstermBackend<std::io::Stdout>>;

fn enter_terminal() -> Result<Term> {
    enable_raw_mode().map_err(|e| msg(e.to_string()))?;
    let mut stdout = std::io::stdout();
    execute!(stdout, EnterAlternateScreen).map_err(|e| msg(e.to_string()))?;
    Terminal::new(CrosstermBackend::new(stdout)).map_err(|e| msg(e.to_string()))
}

fn leave_terminal(term: &mut Term) -> Result<()> {
    disable_raw_mode().map_err(|e| msg(e.to_string()))?;
    execute!(term.backend_mut(), LeaveAlternateScreen).map_err(|e| msg(e.to_string()))?;
    Ok(())
}

fn draw(term: &mut Term, model: &PickerModel) -> Result<()> {
    let text = model.view();
    term.draw(|f| {
        f.render_widget(Paragraph::new(text), f.area());
    })
    .map_err(|e| msg(e.to_string()))?;
    Ok(())
}

fn is_press(key: KeyEvent) -> bool {
    key.kind == KeyEventKind::Press || key.kind == KeyEventKind::Repeat
}

/// Run the static-item picker; returns `Some(selected indices)` on confirm
/// (`None` = quit or error).
pub fn run_picker(model: &mut PickerModel) -> Option<Vec<usize>> {
    if !std::io::stdout().is_terminal() {
        eprintln!("Warning: not running in interactive terminal, proceeding with all packages");
        return Some((0..model.items.len()).collect());
    }
    let mut term = match enter_terminal() {
        Ok(t) => t,
        Err(e) => {
            eprintln!(
                "Warning: interactive selection failed ({}), proceeding with all packages",
                e
            );
            return Some((0..model.items.len()).collect());
        }
    };
    let outcome = loop {
        if let Err(e) = draw(&mut term, model) {
            break Err(e);
        }
        match event::read() {
            Ok(Event::Key(key)) if is_press(key) => match model.update(key) {
                Flow::Continue => {}
                Flow::Confirm => break Ok(Some(model.selected_indices())),
                Flow::Quit => break Ok(None),
            },
            Ok(_) => {}
            Err(e) => break Err(msg(e.to_string())),
        }
    };
    let _ = leave_terminal(&mut term);
    outcome.unwrap_or_default()
}

/// GitHub repository search (`/search/repositories`), returning `owner/repo` names.
fn search_repos(client: &Client, query: &str) -> Vec<Item> {
    let url = format!(
        "https://api.github.com/search/repositories?q={}&per_page=30",
        query
    );
    let Ok(resp) = client.get(&url) else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(body) = resp.bytes() else {
        return Vec::new();
    };
    let parsed: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    parsed
        .get("items")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|it| {
                    it.get("full_name").and_then(|f| f.as_str()).map(|s| Item {
                        key: s.to_string(),
                        label: s.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// How long typing must pause before the install search queries GitHub.
const SEARCH_DELAY: Duration = Duration::from_millis(300);

/// An exact `owner/repo` query is its own only candidate and needs no search.
fn is_exact_query(q: &str) -> bool {
    q.matches('/').count() == 1 && !q.contains(' ')
}

/// The candidates of the current query: nothing, one exact match, or a search.
fn candidates_for(client: &Client, model: &PickerModel) -> Vec<Item> {
    let q = model.query.trim().to_string();
    if q.is_empty() {
        Vec::new()
    } else if is_exact_query(&q) {
        vec![Item {
            key: q.clone(),
            label: q.clone(),
        }]
    } else {
        search_repos(client, &q)
    }
}

fn refresh(client: &Client, model: &mut PickerModel, last_query: &mut String) {
    *last_query = model.query.clone();
    let items = candidates_for(client, model);
    model.set_items(items);
}

/// The keys of the picked rows: the checked rows, or the row under the cursor
/// when none is checked.
fn picked(model: &PickerModel) -> Vec<String> {
    let idxs = model.selected_indices();
    if idxs.is_empty() {
        return model
            .cursor_index()
            .map(|i| model.items[i].key.clone())
            .into_iter()
            .collect();
    }
    idxs.into_iter()
        .filter_map(|i| model.items.get(i))
        .map(|it| it.key.clone())
        .collect()
}

/// After the query changes, show it and keep reading keys until typing pauses
/// for `SEARCH_DELAY`, so one search runs per pause instead of one per keystroke.
/// Returns `None` when the pause has elapsed, or the flow of a key that confirms
/// or quits. A key that changes the query again returns `Continue`, which
/// restarts the wait.
fn wait_for_typing_pause(term: &mut Term, model: &mut PickerModel) -> Result<Option<Flow>> {
    draw(term, model)?;
    loop {
        if !event::poll(SEARCH_DELAY).map_err(|e| msg(e.to_string()))? {
            return Ok(None);
        }
        let Ok(Event::Key(key)) = event::read() else {
            continue;
        };
        if !is_press(key) {
            continue;
        }
        let before = model.query.clone();
        let flow = model.update(key);
        draw(term, model)?;
        match flow {
            Flow::Continue if model.query != before => return Ok(Some(Flow::Continue)),
            Flow::Continue => {}
            flow => return Ok(Some(flow)),
        }
    }
}

/// Live-search picker: candidates refresh after typing pauses. Returns the
/// selected `owner/repo` keys. An exact `owner/repo` query is a single candidate.
pub fn run_search_picker(client: &Client, model: &mut PickerModel) -> Vec<String> {
    if !std::io::stdout().is_terminal() {
        eprintln!("Warning: not running in interactive terminal");
        return Vec::new();
    }
    let mut term = match enter_terminal() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("Warning: interactive selection failed ({})", e);
            return Vec::new();
        }
    };
    let mut last_query = model.query.clone();
    let outcome: Result<Vec<String>> = loop {
        if model.query != last_query {
            // Only a search waits for a pause in typing; an exact match or an
            // empty query is resolved at once.
            let q = model.query.trim();
            if !q.is_empty() && !is_exact_query(q) {
                let waited = match wait_for_typing_pause(&mut term, model) {
                    Ok(waited) => waited,
                    Err(e) => break Err(e),
                };
                match waited {
                    None => {}
                    Some(Flow::Continue) => continue,
                    Some(Flow::Quit) => break Ok(Vec::new()),
                    Some(Flow::Confirm) => {
                        // The list on screen is from the previous query: look
                        // the current one up before picking from it.
                        refresh(client, model, &mut last_query);
                        break Ok(picked(model));
                    }
                }
            }
            refresh(client, model, &mut last_query);
        }
        if let Err(e) = draw(&mut term, model) {
            break Err(e);
        }
        match event::read() {
            Ok(Event::Key(key)) if is_press(key) => match model.update(key) {
                Flow::Continue => {}
                Flow::Confirm => break Ok(picked(model)),
                Flow::Quit => break Ok(Vec::new()),
            },
            Ok(_) => {}
            Err(e) => break Err(msg(e.to_string())),
        }
    };
    let _ = leave_terminal(&mut term);
    match outcome {
        Ok(keys) => keys,
        Err(e) => {
            eprintln!("Warning: interactive selection failed ({})", e);
            Vec::new()
        }
    }
}

/// Bulk-select upgrade candidates via the picker.
pub fn tui_select(candidates: Vec<UpgradeCandidate>, action: &str) -> Vec<UpgradeCandidate> {
    if candidates.is_empty() {
        return Vec::new();
    }
    let items: Vec<Item> = candidates
        .iter()
        .map(|c| Item {
            key: c.repo.clone(),
            label: format!(
                "{} (current: {})",
                c.repo,
                c.entry.tag.clone().unwrap_or_else(|| "unknown".into())
            ),
        })
        .collect();
    let mut model = PickerModel::new(items, action);
    let Some(chosen) = run_picker(&mut model) else {
        return Vec::new();
    };
    chosen
        .into_iter()
        .filter_map(|i| candidates.get(i).cloned())
        .collect()
}

/// Upgrade selected packages (picker over all installed, then execute).
pub fn tui_upgrade_all(dry_run: bool) -> Vec<UpgradeResult> {
    let candidates = all_candidates();
    let selected = tui_select(candidates, "Check for updates");
    execute_upgrades(selected, dry_run)
}

/// Interactive install: search GitHub, multi-select, install each.
pub fn tui_install(client: &Client) -> Vec<InstallOutcome> {
    let mut model = PickerModel::new(Vec::new(), "Install");
    let repos = run_search_picker(client, &mut model);
    let mut outcomes = Vec::new();
    for repo in repos {
        match install_auto(&repo, &Options::default()) {
            Ok(o) => outcomes.push(o),
            Err(e) => eprintln!("error installing {}: {}", repo, e),
        }
    }
    outcomes
}

/// Interactive remove: multi-select installed packages, remove each.
pub fn tui_remove() -> Vec<String> {
    let candidates = all_candidates();
    let selected = tui_select(candidates, "Remove");
    let mut removed = Vec::new();
    for cand in selected {
        for f in &cand.entry.extracted_files {
            let _ = std::fs::remove_file(f);
        }
        if let Err(e) = remove_installed(&cand.entry.target) {
            eprintln!(
                "Warning: failed to remove {} from tracking: {}",
                cand.repo, e
            );
        }
        removed.push(cand.repo);
    }
    removed
}

/// The `--tui` action menu (install / upgrade / remove).
pub fn tui_menu(client: &Client) {
    let actions = ["[I]nstall", "[U]pgrade", "[R]emove"];
    let items: Vec<Item> = actions
        .iter()
        .map(|a| Item {
            key: a.to_string(),
            label: a.to_string(),
        })
        .collect();
    let mut model = PickerModel::new(items, "Choose an action");
    model.set_shortcuts(vec![Some('i'), Some('u'), Some('r')]);
    let Some(mut chosen) = run_picker(&mut model) else {
        return;
    };
    if chosen.is_empty() {
        chosen = model.cursor_index().into_iter().collect();
    }
    match chosen.first() {
        Some(&0) => {
            tui_install(client);
        }
        Some(&1) => {
            let rs = tui_upgrade_all(false);
            print!("{}", render_upgrade_results(&rs, false));
        }
        Some(&2) => {
            tui_remove();
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }
    fn ch(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }
    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }
    fn alt(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT)
    }

    fn new_model() -> PickerModel {
        let items = ["junegunn/fzf", "zyedidia/eget", "jqlang/jq"]
            .iter()
            .map(|s| Item {
                key: s.to_string(),
                label: s.to_string(),
            })
            .collect();
        PickerModel::new(items, "Check for updates")
    }

    #[test]
    fn typing_filters_without_slash() {
        let mut m = new_model();
        for c in "eget".chars() {
            m.update(ch(c));
        }
        assert_eq!(m.query, "eget");
        assert_eq!(m.filtered, vec![1]);
        assert_eq!(m.cursor, 0);
    }

    #[test]
    fn slash_is_typed_not_a_mode_switch() {
        let mut m = new_model();
        m.update(ch('/'));
        assert_eq!(m.query, "/");
    }

    #[test]
    fn backspace_edits_query() {
        let mut m = new_model();
        for c in "eget".chars() {
            m.update(ch(c));
        }
        m.update(key(KeyCode::Backspace));
        assert_eq!(m.query, "ege");
    }

    #[test]
    fn ctrl_u_clears_query() {
        let mut m = new_model();
        for c in "eget".chars() {
            m.update(ch(c));
        }
        m.update(ctrl('u'));
        assert_eq!(m.query, "");
        assert_eq!(m.filtered, vec![0, 1, 2]);
    }

    #[test]
    fn alt_char_is_not_typed() {
        let mut m = new_model();
        m.update(alt('x'));
        assert_eq!(m.query, "");
    }

    #[test]
    fn esc_clears_then_quits() {
        let mut m = new_model();
        m.update(ch('z'));
        m.update(ch('y'));
        assert_eq!(m.update(key(KeyCode::Esc)), Flow::Continue);
        assert_eq!(m.query, "");
        assert_eq!(m.filtered, vec![0, 1, 2]);
        assert_eq!(m.update(key(KeyCode::Esc)), Flow::Quit);
    }

    #[test]
    fn enter_confirms_and_ctrl_d_does_not() {
        let mut m = new_model();
        assert_eq!(m.update(key(KeyCode::Enter)), Flow::Confirm);
        let mut m = new_model();
        assert_eq!(m.update(ctrl('d')), Flow::Continue);
        assert_eq!(m.query, "");
    }

    #[test]
    fn space_toggles_through_filter() {
        let mut m = new_model();
        m.update(ch('z'));
        m.update(ch('y'));
        m.update(ch(' '));
        assert_eq!(m.selected_indices(), vec![1]);
    }

    #[test]
    fn ctrl_a_and_ctrl_n_select_visible() {
        let mut m = new_model();
        m.update(ch('z'));
        m.update(ctrl('a'));
        assert_eq!(m.selected_indices(), vec![0, 1]);
        m.update(ctrl('n'));
        assert!(m.selected_indices().is_empty());
    }

    #[test]
    fn typing_does_not_toggle_or_quit() {
        let mut m = new_model();
        for c in "qanj".chars() {
            assert_eq!(m.update(ch(c)), Flow::Continue);
            assert!(m.selected_indices().is_empty());
        }
        assert_eq!(m.query, "qanj");
    }

    #[test]
    fn paging_and_home_end() {
        let mut m = new_model();
        m.update(key(KeyCode::PageDown));
        assert_eq!(m.cursor, 2);
        m.update(key(KeyCode::PageUp));
        assert_eq!(m.cursor, 0);
        m.update(key(KeyCode::End));
        assert_eq!(m.cursor, 2);
        m.update(key(KeyCode::Home));
        assert_eq!(m.cursor, 0);

        let mut big = PickerModel::new(
            (0..25)
                .map(|i| Item {
                    key: format!("item{i}"),
                    label: format!("item{i}"),
                })
                .collect(),
            "Check for updates",
        );
        big.update(key(KeyCode::PageDown));
        assert_eq!(big.cursor, 10);
    }

    #[test]
    fn ctrl_c_quits() {
        let mut m = new_model();
        assert_eq!(m.update(ctrl('c')), Flow::Quit);
    }

    fn menu_model() -> PickerModel {
        let items = ["install", "upgrade", "remove"]
            .iter()
            .map(|s| Item {
                key: s.to_string(),
                label: s.to_string(),
            })
            .collect();
        let mut m = PickerModel::new(items, "Choose an action");
        m.set_shortcuts(vec![Some('i'), Some('u'), Some('r')]);
        m
    }

    #[test]
    fn shortcut_runs_its_action_in_either_case() {
        for (pressed, action) in [('u', 1), ('R', 2), ('I', 0)] {
            let mut m = menu_model();
            assert_eq!(m.update(ch(pressed)), Flow::Confirm);
            assert_eq!(m.cursor_index(), Some(action), "key {pressed}");
            assert!(m.selected.is_empty(), "key {pressed} checks nothing");
        }
    }

    #[test]
    fn shortcut_works_through_a_query() {
        let mut m = menu_model();
        for c in "ins".chars() {
            m.update(ch(c));
        }
        assert_eq!(m.filtered, vec![0]);
        assert_eq!(m.update(ch('r')), Flow::Confirm);
        assert_eq!(m.cursor_index(), Some(2));
    }

    #[test]
    fn shortcut_keys_with_a_modifier_are_not_shortcuts() {
        let mut m = menu_model();
        m.update(ch('i'));
        assert_eq!(m.update(ctrl('u')), Flow::Continue);
        assert_eq!(m.update(alt('r')), Flow::Continue);
        assert!(m.query.is_empty(), "ctrl+u cleared the query");
    }

    #[test]
    fn shortcut_letters_are_typed_on_screens_without_shortcuts() {
        let mut m = new_model();
        for c in "ripgrep".chars() {
            assert_eq!(m.update(ch(c)), Flow::Continue);
        }
        assert_eq!(m.query, "ripgrep");
    }

    #[test]
    fn view_lists_the_shortcuts_of_the_menu_only() {
        assert!(menu_model()
            .view()
            .contains("i: install • u: upgrade • r: remove"));
        assert!(!new_model().view().contains("i: install"));
    }
}
