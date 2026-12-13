//! Install pipeline: find → detect → download → verify → extract → write, ported
//! from the core of `eget.go`'s `main()`.

use std::path::PathBuf;

use chrono::{DateTime, Utc};

use crate::config::{
    chrono_from_toml_dt, load_installed, save_installed, toml_dt_from_chrono, InstalledEntry,
    Options,
};
use crate::detect::{
    new_system_detector, AllDetector, Detector, DetectorChain, SingleAssetDetector,
};
use crate::error::{msg, Error, Result};
use crate::extract::{self, BinaryChooser, Chooser, ExtractedFile, GlobChooser};
use crate::find::{DirectAssetFinder, Finder, GithubAssetFinder};
use crate::http::Client;
use crate::target::{
    is_github_url, is_local_file, is_url, normalize_repo_name, replace_tag_in_url,
};
use crate::verify::{checksum_asset, pick_verifier, signed_verifier, Verifier};

/// Interactive selection callback: given choices, return the chosen 0-based index.
pub type Selector<'a> = &'a mut dyn FnMut(&[String]) -> Result<usize>;

/// The error for a selection that needs an answer and no terminal is
/// attached to read it from.
pub fn no_terminal_error(choices: &[String]) -> Error {
    msg(format!(
        "cannot ask which file to use because standard input is not a terminal; choose one with --asset <FILTER>. Candidates: {}",
        choices.join(", ")
    ))
}

/// The result of a successful install.
pub struct InstallOutcome {
    pub url: String,
    pub extracted: Vec<PathBuf>,
    pub tag: Option<String>,
    pub upgraded_from: Option<String>,
}

fn basename(s: &str) -> &str {
    let n = s.trim_end_matches('/');
    n.rsplit('/').next().unwrap_or(n)
}

fn is_directory(p: &str) -> bool {
    std::fs::metadata(p).map(|m| m.is_dir()).unwrap_or(false)
}

fn join(dir: &str, rel: &str) -> String {
    format!(
        "{}/{}",
        dir.trim_end_matches('/'),
        rel.trim_start_matches('/')
    )
}

/// Port of `bintime`: mod time of the currently-installed binary (for upgrade-only).
fn bin_time(bin: &str, to: &str) -> Option<DateTime<Utc>> {
    let mut dir = ".".to_string();
    let mut file = String::new();
    if !to.is_empty() && is_directory(to) {
        dir = to.to_string();
    } else if let Ok(ebin) = std::env::var("EGET_BIN") {
        if !ebin.is_empty() {
            dir = ebin;
        }
    }
    let mut bin = bin.to_string();
    if !to.is_empty() && !to.contains(std::path::MAIN_SEPARATOR) {
        bin = to.to_string();
    } else if !to.is_empty() && !is_directory(to) {
        file = to.to_string();
    }
    if file.is_empty() {
        file = join(&dir, &bin);
    }
    let meta = std::fs::metadata(&file).ok()?;
    let st = meta.modified().ok()?;
    Some(DateTime::<Utc>::from(st))
}

/// Port of `installed.go:getReleaseInfo`: tag + release date for a GitHub URL.
fn get_release_info(client: &Client, url: &str) -> (String, Option<DateTime<Utc>>) {
    let api_url = if url.contains("github.com/") && url.contains("/releases/download/") {
        let after = match url.split("github.com/").nth(1) {
            Some(a) => a,
            None => return (String::new(), None),
        };
        let parts: Vec<&str> = after.split('/').collect();
        if parts.len() < 4 {
            return (String::new(), None);
        }
        let repo = format!("{}/{}", parts[0], parts[1]);
        let tag = parts[3];
        format!(
            "https://api.github.com/repos/{}/releases/tags/{}",
            repo, tag
        )
    } else {
        return (String::new(), None);
    };

    let resp = match client.get(&api_url) {
        Ok(r) => r,
        Err(_) => return (String::new(), None),
    };
    if resp.status() != reqwest::StatusCode::OK {
        return (String::new(), None);
    }
    let body = match resp.bytes() {
        Ok(b) => b,
        Err(_) => return (String::new(), None),
    };
    let release: crate::github::Release = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(_) => return (String::new(), None),
    };
    (release.tag_name, Some(release.created_at))
}

/// Port of `installed.go:extractOptionsMap`.
fn extract_options_map(opts: &Options) -> toml::Table {
    let mut t = toml::Table::new();
    let s = |v: &str| toml::Value::String(v.to_string());
    if !opts.tag.is_empty() {
        t.insert("tag".into(), s(&opts.tag));
    }
    if !opts.system.is_empty() {
        t.insert("system".into(), s(&opts.system));
    }
    if !opts.output.is_empty() {
        t.insert("output".into(), s(&opts.output));
    }
    if !opts.extract_file.is_empty() {
        t.insert("extract_file".into(), s(&opts.extract_file));
    }
    if opts.all {
        t.insert("all".into(), toml::Value::Boolean(true));
    }
    if opts.quiet {
        t.insert("quiet".into(), toml::Value::Boolean(true));
    }
    if opts.download_only {
        t.insert("download_only".into(), toml::Value::Boolean(true));
    }
    if opts.upgrade_only {
        t.insert("upgrade_only".into(), toml::Value::Boolean(true));
    }
    if !opts.asset.is_empty() {
        let arr = opts.asset.iter().map(|a| s(a)).collect();
        t.insert("asset".into(), toml::Value::Array(arr));
    }
    if opts.hash {
        t.insert("hash".into(), toml::Value::Boolean(true));
    }
    if !opts.verify.is_empty() {
        t.insert("verify".into(), s(&opts.verify));
    }
    if opts.disable_ssl {
        t.insert("disable_ssl".into(), toml::Value::Boolean(true));
    }
    if !opts.verify_key.is_empty() {
        t.insert("verify_key".into(), s(&opts.verify_key));
    }
    t
}

/// Record a successful installation (`installed.go:recordInstallation`).
pub fn record_installation(
    target: &str,
    url: &str,
    tool: &str,
    opts: &Options,
    extracted_files: &[String],
) -> Result<()> {
    let mut config = load_installed()?;
    let repo_key = normalize_repo_name(target);
    let client = Client::new(opts.disable_ssl)?;
    let (tag, release_date) = get_release_info(&client, url);

    let entry = InstalledEntry {
        repo: repo_key.clone(),
        target: target.to_string(),
        installed_at: Some(toml_dt_from_chrono(&Utc::now())),
        url: url.to_string(),
        asset: basename(url).to_string(),
        tool: if tool.is_empty() {
            None
        } else {
            Some(tool.to_string())
        },
        extracted_files: extracted_files.to_vec(),
        options: extract_options_map(opts),
        version: None,
        tag: if tag.is_empty() { None } else { Some(tag) },
        release_date: release_date.map(|t| toml_dt_from_chrono(&t)),
    };
    config.installed.insert(repo_key, entry);
    save_installed(&config)
}

/// Remove a package from tracking (`installed.go:removeInstalled`).
pub fn remove_installed(target: &str) -> Result<()> {
    let mut config = load_installed()?;
    config.installed.remove(&normalize_repo_name(target));
    save_installed(&config)
}

/// List all recorded installations.
pub fn list_installed() -> Result<Vec<InstalledEntry>> {
    let config = load_installed()?;
    Ok(config.installed.values().cloned().collect())
}

/// Render the installed list the way `installed.go:listInstalled` prints it.
pub fn render_installed(entries: &[InstalledEntry]) -> String {
    if entries.is_empty() {
        return "No packages installed.\n".to_string();
    }
    let mut out = String::from("Installed packages:\n\n");
    for e in entries {
        out.push_str(&format!("{}\n", e.repo));
        out.push_str(&format!("  Target: {}\n", e.target));
        let when = e
            .installed_at
            .as_ref()
            .and_then(chrono_from_toml_dt)
            .map(|t| t.format("%Y-%m-%d %H:%M:%S").to_string())
            .unwrap_or_default();
        out.push_str(&format!("  Installed: {}\n", when));
        if e.extracted_files.len() == 1 {
            out.push_str(&format!("  File: {}\n", e.extracted_files[0]));
        } else {
            out.push_str(&format!("  Files: {}\n", e.extracted_files.join(", ")));
        }
        if !e.options.is_empty() {
            let kv: Vec<String> = e
                .options
                .iter()
                .map(|(k, v)| format!("{}={}", k, goval(v)))
                .collect();
            out.push_str(&format!("  Options: {}\n", kv.join(", ")));
        }
        out.push('\n');
    }
    out
}

/// Format a stored option value the way Go's `%v` does (strings unquoted).
fn goval(v: &toml::Value) -> String {
    match v {
        toml::Value::String(s) => s.clone(),
        toml::Value::Integer(i) => i.to_string(),
        toml::Value::Float(f) => f.to_string(),
        toml::Value::Boolean(b) => b.to_string(),
        toml::Value::Array(a) => {
            format!("[{}]", a.iter().map(goval).collect::<Vec<_>>().join(" "))
        }
        other => other.to_string(),
    }
}

fn output_path(bin: &ExtractedFile, opts: &Options, all: bool) -> String {
    let mode = bin.mode();
    let base = basename(&bin.name);
    if opts.output == "-" {
        return "-".to_string();
    }
    if !opts.output.is_empty() && is_directory(&opts.output) {
        return join(&opts.output, base);
    }
    if !opts.output.is_empty() && all {
        let _ = std::fs::create_dir_all(&opts.output);
        return join(&opts.output, base);
    }
    let mut out = if !opts.output.is_empty() {
        opts.output.clone()
    } else {
        base.to_string()
    };
    if let Ok(ebin) = std::env::var("EGET_BIN") {
        if !ebin.is_empty()
            && !out.contains(std::path::MAIN_SEPARATOR)
            && (mode & 0o111) != 0
            && !bin.is_dir
        {
            out = join(&ebin, &out);
        }
    }
    out
}

/// Steps 1 and 2 of an install: the asset to download for `target`, with the
/// assets of the release and the tool name. `select` handles a choice between
/// several assets.
fn locate(
    target: &str,
    opts: &Options,
    select: Selector,
    client: &Client,
) -> Result<(String, Vec<String>, String, bool)> {
    // 1. Finder + tool name.
    let (assets, tool, direct) =
        if is_local_file(target) || (is_url(target) && !is_github_url(target)) {
            let finder = DirectAssetFinder {
                url: target.to_string(),
            };
            (finder.find()?, String::new(), true)
        } else {
            let repo = if is_github_url(target) {
                match target.split("github.com/").nth(1) {
                    Some(after) => after.trim_matches('/').to_string(),
                    None => return Err(msg(format!("invalid GitHub repo URL {}", target))),
                }
            } else {
                target.to_string()
            };
            if repo.matches('/').count() != 1 {
                return Err(msg("invalid argument (must be of the form `user/repo`)"));
            }
            let parts: Vec<&str> = repo.split('/').collect();
            if parts[0].is_empty() || parts[1].is_empty() {
                return Err(msg("invalid argument (must be of the form `user/repo`)"));
            }
            let tool = parts[1].to_string();
            let tag = if opts.tag.is_empty() {
                "latest".to_string()
            } else {
                format!("tags/{}", opts.tag)
            };
            let min_time = if opts.upgrade_only {
                let last = repo.split('/').next_back().unwrap_or(&repo);
                bin_time(last, &opts.output)
            } else {
                None
            };
            let finder = GithubAssetFinder {
                client: client.clone(),
                repo,
                tag,
                prerelease: opts.prerelease,
                min_time,
            };
            (finder.find()?, tool, false)
        };

    // 2. Detect the asset URL.
    let system = if direct {
        "all".to_string()
    } else if opts.system.is_empty() {
        crate::detect::host_system()
    } else {
        opts.system.clone()
    };
    let detector: Box<dyn Detector> = if system == "all" {
        Box::new(AllDetector)
    } else {
        let parts: Vec<&str> = system.split('/').collect();
        if parts.len() < 2 {
            return Err(msg("system descriptor must be os/arch"));
        }
        Box::new(new_system_detector(parts[0], parts[1])?)
    };
    let detector: Box<dyn Detector> = if !opts.asset.is_empty() {
        let detectors: Vec<Box<dyn Detector>> = opts
            .asset
            .iter()
            .map(|a| {
                let (anti, name) = match a.strip_prefix('^') {
                    Some(n) => (true, n),
                    None => (false, a.as_str()),
                };
                Box::new(SingleAssetDetector {
                    asset: name.to_string(),
                    anti,
                }) as Box<dyn Detector>
            })
            .collect();
        Box::new(DetectorChain {
            detectors,
            system: detector,
        })
    } else {
        detector
    };

    let (direct_url, candidates, expl) = detector.detect(&assets);

    let url = match expl {
        Some(e) => {
            if !candidates.is_empty() {
                // Multiple candidates: try the previously recorded asset, else prompt.
                eprintln!("{}: please select manually", e);
                let mut chosen: Option<String> = None;
                let repo_key = normalize_repo_name(target);
                if let Ok(cfg) = load_installed() {
                    if let Some(entry) = cfg.installed.get(&repo_key) {
                        for cand in &candidates {
                            if basename(cand) == entry.asset {
                                chosen = Some(cand.clone());
                                eprintln!(
                                    "\x1b[33mUsing previous selection '{}' as fallback\x1b[0m",
                                    entry.asset
                                );
                                break;
                            }
                        }
                    }
                }
                match chosen {
                    Some(u) => u,
                    None => {
                        let choices: Vec<String> =
                            candidates.iter().map(|c| basename(c).to_string()).collect();
                        let idx = select(&choices)?;
                        candidates
                            .get(idx)
                            .cloned()
                            .ok_or_else(|| msg("invalid selection"))?
                    }
                }
            } else {
                // No candidates: fall back to the previously recorded asset URL.
                let repo_key = normalize_repo_name(target);
                let entry = load_installed()
                    .ok()
                    .and_then(|c| c.installed.get(&repo_key).cloned());
                if let Some(entry) = entry {
                    if !entry.url.is_empty() {
                        let fallback = replace_tag_in_url(&entry.url, &opts.tag);
                        eprintln!(
                            "\x1b[33mWarning: no assets matched current filters, using fallback asset '{}' from previous installation\x1b[0m",
                            basename(&fallback)
                        );
                        fallback
                    } else {
                        return Err(e);
                    }
                } else {
                    return Err(e);
                }
            }
        }
        None => direct_url.unwrap_or_default(),
    };
    Ok((url, assets, tool, direct))
}

/// Install `target` using the resolved `opts`. `select` handles interactive
/// candidate choices (CLI prompt or TUI picker).
pub fn install(target: &str, opts: &Options, select: Selector) -> Result<InstallOutcome> {
    let client = Client::new(opts.disable_ssl)?;
    let (url, assets, tool, _direct) = locate(target, opts, select, &client)?;

    // 3. Download.
    let mut buf: Vec<u8> = Vec::new();
    client
        .download(&url, &mut buf, opts.quiet)
        .map_err(|e| msg(format!("{} (URL: {})", e, url)))?;

    // 4. Verify. A pinned public key must see a valid minisign signature
    // before any other check runs.
    let sum_asset = checksum_asset(&url, &assets);
    let mut signature_name = None;
    let verifier: Box<dyn Verifier> = if opts.verify_key.is_empty() {
        pick_verifier(&opts.verify, sum_asset.as_deref(), opts.hash, &client)?
    } else {
        let signed = signed_verifier(
            &opts.verify_key,
            &url,
            sum_asset.as_deref(),
            &assets,
            &opts.verify,
            opts.hash,
            &client,
        )
        .map_err(|e| Error::Signature(e.to_string()))?;
        signature_name = Some(signed.signature_name);
        signed.verifier
    };
    verifier.verify(&buf).map_err(|e| {
        if signature_name.is_some() {
            Error::Signature(e.to_string())
        } else {
            e
        }
    })?;
    if let Some(name) = signature_name {
        eprintln!("Signature verified with {}", name);
    }
    if opts.verify.is_empty() && sum_asset.is_some() {
        eprintln!(
            "Checksum verified with {}",
            basename(sum_asset.as_deref().unwrap_or(""))
        );
    } else if !opts.verify.is_empty() {
        eprintln!("Checksum verified");
    }

    // 5. Extract (or keep raw when --download-only).
    let mut all = opts.all;
    let filename = basename(&url).to_string();
    let mut extracted_files: Vec<String> = Vec::new();

    if opts.download_only {
        let ef = ExtractedFile {
            name: extract::rename(&filename, &filename),
            archive_name: filename,
            mode: 0o666,
            is_dir: false,
            data: buf.clone(),
            children: Vec::new(),
        };
        let out = output_path(&ef, opts, all);
        ef.write(&out)?;
        if out != "-" {
            extracted_files.push(out);
        }
    } else {
        let chooser: Box<dyn Chooser> = if !opts.extract_file.is_empty() {
            Box::new(GlobChooser::new(&opts.extract_file)?)
        } else {
            Box::new(BinaryChooser { tool: tool.clone() })
        };
        let (single, candidates, expl) = extract::extract(&buf, &filename, &tool, &*chooser, all);
        // The compressed asset is not needed once the files are chosen.
        drop(buf);
        // The files to write. One result is written as it is. Several
        // candidates are written together when `all` is set, or reduced to
        // the one the user picks.
        let files: Vec<ExtractedFile> = match single {
            Some(one) => vec![one],
            None => match expl {
                Some(e) if candidates.is_empty() => return Err(e),
                Some(e) => {
                    if all {
                        candidates
                    } else {
                        eprintln!("{}: please select manually", e);
                        let mut choices: Vec<String> =
                            candidates.iter().map(|c| c.archive_name.clone()).collect();
                        choices.push("all".to_string());
                        let idx = select(&choices)?;
                        if idx < candidates.len() {
                            // The candidates before the chosen one are dropped.
                            candidates.into_iter().nth(idx).into_iter().collect()
                        } else {
                            all = true;
                            candidates
                        }
                    }
                }
                None => candidates,
            },
        };

        for b in &files {
            let out = output_path(b, opts, all);
            b.write(&out)?;
            if out != "-" {
                extracted_files.push(out);
            }
        }
    }

    // 6. Record.
    if !opts.download_only && !extracted_files.is_empty() {
        if let Err(e) = record_installation(target, &url, &tool, opts, &extracted_files) {
            eprintln!("Warning: failed to record installation: {}", e);
        }
    }

    Ok(InstallOutcome {
        url,
        extracted: extracted_files.into_iter().map(PathBuf::from).collect(),
        tag: None,
        upgraded_from: None,
    })
}

/// Convenience for programmatic (non-interactive) installs: picks the first choice.
pub fn install_auto(target: &str, opts: &Options) -> Result<InstallOutcome> {
    let mut select = |_: &[String]| -> Result<usize> { Ok(0) };
    install(target, opts, &mut select)
}

/// The asset an install of `target` would download, without downloading it.
/// An error when several assets match and a choice is needed.
pub fn planned_asset(target: &str, opts: &Options) -> Result<String> {
    let client = Client::new(opts.disable_ssl)?;
    let mut choose = |_: &[String]| -> Result<usize> {
        Err(msg(
            "several assets match; run without --dry-run to choose one, or use --asset",
        ))
    };
    let (url, _, _, _) = locate(target, opts, &mut choose, &client)?;
    Ok(basename(&url).to_string())
}
