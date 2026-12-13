//! In-process upgrade logic, ported from `installed.go`'s update functions.

use std::sync::Mutex;

use chrono::Utc;

use crate::config::{
    chrono_from_toml_dt, load_installed, save_installed, toml_dt_from_chrono, InstalledEntry,
    Options,
};
use crate::error::{msg, Error, Result};
use crate::find::GithubAssetFinder;
use crate::http::Client;
use crate::install::{install, InstallOutcome};

/// A package that may have an upgrade available.
#[derive(Clone)]
pub struct UpgradeCandidate {
    pub repo: String,
    pub entry: InstalledEntry,
}

/// What was (or would be) done for one package.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Upgrade,
    Skip,
    Error,
}

/// The outcome of checking/upgrading one package.
#[derive(Debug, Clone)]
pub struct UpgradeResult {
    pub repo: String,
    pub current: String,
    pub latest: String,
    pub action: Action,
    pub error: Option<String>,
}

fn client_for(entry: &InstalledEntry) -> Result<Client> {
    let disable_ssl = entry
        .options
        .get("disable_ssl")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    Client::new(disable_ssl)
}

/// Rebuild `Options` from a stored options table (`installed.go:performUpgrade`).
pub fn options_from_table(t: &toml::Table) -> Options {
    let mut o = Options::default();
    if let Some(v) = t.get("system").and_then(|v| v.as_str()) {
        o.system = v.to_string();
    }
    if let Some(v) = t.get("extract_file").and_then(|v| v.as_str()) {
        o.extract_file = v.to_string();
    }
    if let Some(v) = t.get("all").and_then(|v| v.as_bool()) {
        o.all = v;
    }
    if let Some(v) = t.get("quiet").and_then(|v| v.as_bool()) {
        o.quiet = v;
    }
    if let Some(v) = t.get("download_only").and_then(|v| v.as_bool()) {
        o.download_only = v;
    }
    if let Some(v) = t.get("verify").and_then(|v| v.as_str()) {
        o.verify = v.to_string();
    }
    if let Some(v) = t.get("disable_ssl").and_then(|v| v.as_bool()) {
        o.disable_ssl = v;
    }
    if let Some(v) = t.get("verify_key").and_then(|v| v.as_str()) {
        o.verify_key = v.to_string();
    }
    if let Some(v) = t.get("hash").and_then(|v| v.as_bool()) {
        o.hash = v;
    }
    if let Some(v) = t.get("upgrade_only").and_then(|v| v.as_bool()) {
        o.upgrade_only = v;
    }
    if let Some(v) = t.get("output").and_then(|v| v.as_str()) {
        o.output = v.to_string();
    }
    if let Some(arr) = t.get("asset").and_then(|v| v.as_array()) {
        o.asset = arr
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect();
    }
    o
}

/// Does `entry` have a newer release? Returns `(needs_upgrade, latest_tag)`.
///
/// One API request: the latest release carries both its tag and its assets.
pub fn check_for_upgrade(entry: &InstalledEntry) -> Result<(bool, String)> {
    if !entry.repo.contains('/') {
        return Err(msg("non-GitHub repos not supported for upgrade checks"));
    }
    let finder = GithubAssetFinder {
        client: client_for(entry)?,
        repo: entry.repo.clone(),
        tag: "latest".into(),
        prerelease: false,
        min_time: entry.release_date.as_ref().and_then(chrono_from_toml_dt),
    };
    let latest_tag = match finder.find_release() {
        Err(Error::NoUpgrade) => {
            return Ok((false, entry.tag.clone().unwrap_or_default()));
        }
        Err(e) => return Err(e),
        Ok(release) => release.tag_name,
    };
    if let Some(tag) = &entry.tag {
        if *tag == latest_tag {
            return Ok((false, tag.clone()));
        }
    }
    Ok((true, latest_tag))
}

/// Update the installed record after a successful upgrade.
fn update_installed_record(repo: &str, new_tag: &str) -> Result<()> {
    let mut config = load_installed()?;
    if let Some(entry) = config.installed.get_mut(repo) {
        entry.tag = Some(new_tag.to_string());
        entry.installed_at = Some(toml_dt_from_chrono(&Utc::now()));
        save_installed(&config)
    } else {
        Err(msg(format!(
            "package {} not found in installed records",
            repo
        )))
    }
}

/// Upgrade one package to `new_tag` in-process (no subprocess re-exec).
pub fn perform_upgrade(entry: &InstalledEntry, new_tag: &str) -> Result<InstallOutcome> {
    let mut opts = options_from_table(&entry.options);
    opts.tag = new_tag.to_string();
    let mut select = |_: &[String]| -> Result<usize> { Ok(0) };
    let outcome = install(&entry.target, &opts, &mut select)?;
    update_installed_record(&entry.repo, new_tag)?;
    Ok(outcome)
}

/// All installed packages as upgrade candidates (sorted for stable order).
pub fn all_candidates() -> Vec<UpgradeCandidate> {
    let config = load_installed().unwrap_or_default();
    let mut candidates: Vec<UpgradeCandidate> = config
        .installed
        .iter()
        .map(|(repo, entry)| UpgradeCandidate {
            repo: repo.clone(),
            entry: entry.clone(),
        })
        .collect();
    candidates.sort_by(|a, b| a.repo.cmp(&b.repo));
    candidates
}

/// How many packages are checked for upgrades at the same time.
const CHECK_CONCURRENCY: usize = 4;

/// Run `f` on every item, at most `limit` at a time. Results keep the input
/// order.
fn map_bounded<T: Send, R: Send>(items: Vec<T>, limit: usize, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    let count = items.len();
    let queue = Mutex::new(items.into_iter().enumerate());
    let out = Mutex::new((0..count).map(|_| None).collect::<Vec<Option<R>>>());
    let workers = limit.max(1).min(count);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| loop {
                let next = queue.lock().unwrap().next();
                let Some((i, item)) = next else { break };
                let r = f(item);
                out.lock().unwrap()[i] = Some(r);
            });
        }
    });
    out.into_inner()
        .unwrap()
        .into_iter()
        .map(|r| r.expect("every item produced a result"))
        .collect()
}

/// Check every candidate for an upgrade, then upgrade the outdated ones
/// (`installed.go:upgradeAllPackages`).
///
/// The checks only call the API and at most `CHECK_CONCURRENCY` run at a
/// time. The upgrades run one after the other: each one downloads and
/// rewrites the installed-state file.
pub fn execute_upgrades(candidates: Vec<UpgradeCandidate>, dry_run: bool) -> Vec<UpgradeResult> {
    let checks = map_bounded(candidates, CHECK_CONCURRENCY, |cand| {
        let check = check_for_upgrade(&cand.entry);
        (cand, check)
    });
    let mut results = Vec::with_capacity(checks.len());
    for (cand, check) in checks {
        let mut result = UpgradeResult {
            repo: cand.repo.clone(),
            current: cand.entry.tag.clone().unwrap_or_default(),
            latest: String::new(),
            action: Action::Skip,
            error: None,
        };
        match check {
            Err(e) => {
                result.action = Action::Error;
                result.error = Some(e.to_string());
            }
            Ok((false, latest)) => {
                result.action = Action::Skip;
                result.latest = latest;
            }
            Ok((true, latest)) => {
                result.action = Action::Upgrade;
                result.latest = latest.clone();
                if !dry_run {
                    match perform_upgrade(&cand.entry, &latest) {
                        Err(e) => {
                            result.action = Action::Error;
                            result.error = Some(e.to_string());
                        }
                        Ok(_) => {
                            if let Err(e) = update_installed_record(&cand.repo, &latest) {
                                result.error = Some(format!(
                                    "upgrade succeeded but record update failed: {}",
                                    e
                                ));
                            }
                        }
                    }
                }
            }
        }
        results.push(result);
    }
    results
}

/// Upgrade all installed packages; `interactive` routes selection through the TUI.
pub fn upgrade_all(dry_run: bool, interactive: bool) -> Vec<UpgradeResult> {
    if interactive {
        return crate::tui::tui_upgrade_all(dry_run);
    }
    execute_upgrades(all_candidates(), dry_run)
}

/// Surface auth problems before the upgrade loop (`eget.go:311`).
pub fn check_github_token_status() {
    match crate::http::auth_token() {
        None => eprintln!(
            "GitHub token: none configured; unauthenticated requests are limited to 60/hour (set EGET_GITHUB_TOKEN or GITHUB_TOKEN)"
        ),
        Some(_) => {
            let source = if std::env::var_os("EGET_GITHUB_TOKEN").is_some() {
                "EGET_GITHUB_TOKEN"
            } else {
                "GITHUB_TOKEN"
            };
            eprintln!("GitHub token: configured ({})", source);
        }
    }

    let client = Client::new(false).expect("client");
    match client.get_rate_limit() {
        Err(e) => {
            if let Error::Github(g) = &e {
                if g.code == 401 || g.code == 403 {
                    eprintln!(
                        "GitHub token: rejected by the API ({}): check that the token is valid, not expired, and can access the target repositories",
                        g.status
                    );
                    return;
                }
            }
            eprintln!("GitHub API health check failed: {}", e);
        }
        Ok(rl) => {
            eprintln!(
                "GitHub API rate limit: {}",
                crate::http::format_rate_limit(&rl)
            );
            if rl.remaining == 0 {
                eprintln!(
                    "warning: GitHub API rate limit exhausted (resets {}); API calls will fail with 403 until then",
                    rl.reset_time().to_rfc2822()
                );
            }
        }
    }
}

/// Render results the way `installed.go:displayUpgradeResults` prints them.
pub fn render_upgrade_results(results: &[UpgradeResult], dry_run: bool) -> String {
    let mut out = if dry_run {
        String::from("Dry run - the following packages would be upgraded:\n")
    } else {
        String::from("Upgrade results:\n")
    };
    out.push('\n');
    let (mut up, mut skip, mut err) = (0, 0, 0);
    for r in results {
        match r.action {
            Action::Upgrade => {
                if dry_run {
                    out.push_str(&format!(
                        "✓ {}: {} → {} (would upgrade)\n",
                        r.repo, r.current, r.latest
                    ));
                } else {
                    out.push_str(&format!(
                        "✓ {}: {} → {} (upgraded)\n",
                        r.repo, r.current, r.latest
                    ));
                }
                up += 1;
            }
            Action::Skip => {
                out.push_str(&format!("• {}: {} (up to date)\n", r.repo, r.current));
                skip += 1;
            }
            Action::Error => {
                out.push_str(&format!(
                    "✗ {}: {}\n",
                    r.repo,
                    r.error.clone().unwrap_or_default()
                ));
                err += 1;
            }
        }
    }
    out.push('\n');
    out.push_str(&format!(
        "Summary: {} upgraded, {} skipped, {} errors\n",
        up, skip, err
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    #[test]
    fn map_bounded_keeps_order_and_the_limit() {
        let running = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let items: Vec<usize> = (0..24).collect();
        let out = map_bounded(items, 3, |n| {
            let now = running.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(5));
            running.fetch_sub(1, Ordering::SeqCst);
            n * 2
        });
        assert_eq!(out, (0..24).map(|n| n * 2).collect::<Vec<_>>());
        assert!(peak.load(Ordering::SeqCst) <= 3, "more than 3 at a time");
    }

    #[test]
    fn map_bounded_runs_items_in_parallel() {
        // Four 100 ms items run at once, not one after the other (400 ms).
        let start = Instant::now();
        map_bounded(vec![(); 4], 4, |_| {
            std::thread::sleep(Duration::from_millis(100));
        });
        assert!(start.elapsed() < Duration::from_millis(350));
    }

    #[test]
    fn map_bounded_handles_no_items_and_a_zero_limit() {
        let none: Vec<usize> = map_bounded(Vec::new(), 4, |n| n);
        assert!(none.is_empty());
        let out = map_bounded(vec![1, 2], 0, |n| n + 1);
        assert_eq!(out, vec![2, 3]);
    }
}
