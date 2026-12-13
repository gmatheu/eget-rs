//! Terminal picker UI: fuzzy search + bulk multi-select over install/upgrade/remove.
//!
//! Stack: `ratatui` (render), `crossterm` (events), `nucleo-matcher` (fuzzy).

use std::collections::HashSet;
use std::io::IsTerminal;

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
    pub searching: bool,
    pub action_label: String,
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
            searching: false,
            action_label: action_label.to_string(),
            done: false,
        }
    }

    pub fn set_items(&mut self, items: Vec<Item>) {
        self.items = items;
        self.apply_filter();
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
        if self.cursor >= self.filtered.len() {
            self.cursor = self.filtered.len().saturating_sub(1);
        }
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

    /// Drive the model with one key event. Mirrors the Go `packageSelectModel`.
    pub fn update(&mut self, key: KeyEvent) -> Flow {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        // '/' enters search mode (only when not already searching).
        if key.code == KeyCode::Char('/') && !self.searching {
            self.searching = true;
            self.cursor = 0;
            return Flow::Continue;
        }
        // ctrl+c quits in either mode.
        if key.code == KeyCode::Char('c') && ctrl {
            self.done = true;
            return Flow::Quit;
        }

        if self.searching {
            match key.code {
                KeyCode::Esc => {
                    self.searching = false;
                    self.query.clear();
                    self.apply_filter();
                }
                KeyCode::Enter => {
                    self.searching = false;
                    self.cursor = 0;
                }
                KeyCode::Up => self.cursor_up(),
                KeyCode::Down => self.cursor_down(),
                KeyCode::Char(' ') => self.toggle(),
                KeyCode::Char(c) if !ctrl => {
                    self.query.push(c);
                    self.apply_filter();
                }
                _ => {}
            }
            return Flow::Continue;
        }

        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => {
                self.done = true;
                Flow::Quit
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.toggle();
                Flow::Continue
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.cursor_up();
                Flow::Continue
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.cursor_down();
                Flow::Continue
            }
            KeyCode::Char('a') => {
                self.select_all();
                Flow::Continue
            }
            KeyCode::Char('n') => {
                self.select_none();
                Flow::Continue
            }
            KeyCode::Char('d') if ctrl => {
                self.done = true;
                Flow::Confirm
            }
            _ => Flow::Continue,
        }
    }

    pub fn view(&self) -> String {
        let mut s = format!("Select packages to {}:\n\n", self.action_label);
        if self.searching {
            s.push_str(&format!("Search: {}\n", self.query));
        }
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
        if self.searching {
            s.push_str("↑/↓: navigate • space: toggle • enter: keep filter • esc: clear filter\n");
        } else {
            s.push_str("↑/↓ or j/k: navigate • /: search • space/enter: toggle • a: select all • n: select none\n");
            s.push_str("ctrl+d: confirm • q/esc: quit\n");
        }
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

/// Run the static-item picker; returns selected indices (empty = quit).
pub fn run_picker(model: &mut PickerModel) -> Vec<usize> {
    if !std::io::stdout().is_terminal() {
        eprintln!("Warning: not running in interactive terminal, proceeding with all packages");
        return (0..model.items.len()).collect();
    }
    let mut term = match enter_terminal() {
        Ok(t) => t,
        Err(e) => {
            eprintln!(
                "Warning: interactive selection failed ({}), proceeding with all packages",
                e
            );
            return (0..model.items.len()).collect();
        }
    };
    let outcome = loop {
        if let Err(e) = draw(&mut term, model) {
            break Err(e);
        }
        match event::read() {
            Ok(Event::Key(key)) if is_press(key) => match model.update(key) {
                Flow::Continue => {}
                Flow::Confirm => break Ok(model.selected_indices()),
                Flow::Quit => break Ok(Vec::new()),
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

/// Live-search picker: candidates refresh as the query changes. Returns the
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
        // Refresh candidates when the query changes.
        if model.query != last_query {
            last_query = model.query.clone();
            let q = model.query.trim().to_string();
            let items = if q.is_empty() {
                Vec::new()
            } else if q.matches('/').count() == 1 && !q.contains(' ') {
                vec![Item {
                    key: q.clone(),
                    label: q.clone(),
                }]
            } else {
                search_repos(client, &q)
            };
            model.set_items(items);
        }
        if let Err(e) = draw(&mut term, model) {
            break Err(e);
        }
        match event::read() {
            Ok(Event::Key(key)) if is_press(key) => match model.update(key) {
                Flow::Continue => {}
                Flow::Confirm => {
                    let idxs = model.selected_indices();
                    if idxs.is_empty() {
                        let key = model.cursor_index().map(|i| model.items[i].key.clone());
                        break Ok(key.into_iter().collect());
                    }
                    break Ok(idxs
                        .into_iter()
                        .filter_map(|i| model.items.get(i))
                        .map(|it| it.key.clone())
                        .collect());
                }
                Flow::Quit => break Ok(Vec::new()),
            },
            Ok(_) => {}
            Err(e) => break Err(msg(e.to_string())),
        }
    };
    let _ = leave_terminal(&mut term);
    match outcome {
        Ok(keys) => {
            // Map cursor-only picks back to keys as well.
            keys
        }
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
    let chosen = run_picker(&mut model);
    chosen
        .into_iter()
        .filter_map(|i| candidates.get(i).cloned())
        .collect()
}

/// Upgrade selected packages (picker over all installed, then execute).
pub fn tui_upgrade_all(dry_run: bool) -> Vec<UpgradeResult> {
    let candidates = all_candidates();
    let selected = tui_select(candidates, "check for updates");
    execute_upgrades(selected, dry_run)
}

/// Interactive install: search GitHub, multi-select, install each.
pub fn tui_install(client: &Client) -> Vec<InstallOutcome> {
    let mut model = PickerModel::new(Vec::new(), "install");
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
    let selected = tui_select(candidates, "remove");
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
    let actions = ["install", "upgrade", "remove"];
    let items: Vec<Item> = actions
        .iter()
        .map(|a| Item {
            key: a.to_string(),
            label: a.to_string(),
        })
        .collect();
    let mut model = PickerModel::new(items, "select an action");
    let mut chosen = run_picker(&mut model);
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

    fn new_model() -> PickerModel {
        let items = ["junegunn/fzf", "zyedidia/eget", "jqlang/jq"]
            .iter()
            .map(|s| Item {
                key: s.to_string(),
                label: s.to_string(),
            })
            .collect();
        PickerModel::new(items, "check for updates")
    }

    #[test]
    fn search_typing_accepts_jk() {
        let mut m = new_model();
        m.update(key(KeyCode::Char('/')));
        m.update(ch('j'));
        m.update(ch('k'));
        assert_eq!(m.query, "jk");
    }

    #[test]
    fn search_filters_as_you_type() {
        let mut m = new_model();
        m.update(key(KeyCode::Char('/')));
        for c in "eget".chars() {
            m.update(ch(c));
        }
        assert_eq!(m.filtered, vec![1]);
    }

    #[test]
    fn enter_keeps_filter_applied() {
        let mut m = new_model();
        m.update(key(KeyCode::Char('/')));
        m.update(ch('z'));
        m.update(ch('y'));
        m.update(key(KeyCode::Enter));
        assert!(!m.searching);
        let view = m.view();
        assert!(!view.contains("junegunn/fzf"), "view:\n{}", view);
        assert!(!view.contains("jqlang/jq"), "view:\n{}", view);
        assert!(view.contains("zyedidia/eget"), "view:\n{}", view);
    }

    #[test]
    fn selection_maps_through_filtered_after_search() {
        let mut m = new_model();
        m.update(key(KeyCode::Char('/')));
        m.update(ch('z'));
        m.update(ch('y'));
        m.update(key(KeyCode::Enter));
        // only zyedidia/eget (index 1) is visible; toggle it.
        m.update(key(KeyCode::Enter));
        assert_eq!(m.selected_indices(), vec![1]);
    }

    #[test]
    fn space_toggles_in_search_mode() {
        let mut m = new_model();
        m.update(key(KeyCode::Char('/')));
        m.update(ch('z'));
        m.update(ch('y'));
        m.update(ch(' '));
        assert_eq!(m.selected_indices(), vec![1]);
    }

    #[test]
    fn esc_clears_filter() {
        let mut m = new_model();
        m.update(key(KeyCode::Char('/')));
        m.update(ch('z'));
        m.update(ch('y'));
        m.update(key(KeyCode::Esc));
        assert!(!m.searching);
        assert_eq!(m.query, "");
        let view = m.view();
        for repo in ["junegunn/fzf", "zyedidia/eget", "jqlang/jq"] {
            assert!(view.contains(repo), "view:\n{}", view);
        }
    }

    #[test]
    fn select_all_and_none_and_quit() {
        let mut m = new_model();
        m.update(ch('a'));
        assert_eq!(m.selected_indices(), vec![0, 1, 2]);
        m.update(ch('n'));
        assert!(m.selected_indices().is_empty());
        assert_eq!(m.update(ctrl('d')), Flow::Confirm);
        let mut m = new_model();
        assert_eq!(m.update(ch('q')), Flow::Quit);
    }
}
