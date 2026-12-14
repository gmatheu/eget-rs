//! `--download-all`: install every repository section of the config file.

use crate::config::{effective_options, CliOptions, Config};
use crate::error::Result;
use crate::install::{install, planned_asset, InstallOutcome, Selector};

/// The outcome of one package of the config file.
#[derive(Debug, Clone)]
pub struct PackageResult {
    pub repo: String,
    /// The files an install wrote, or the asset a dry run would download.
    pub installed: Vec<String>,
    pub error: Option<String>,
}

/// Install every repository section of `config`, in name order. A package
/// that fails does not stop the others. `dry_run` only names the asset each
/// package would download. `select` answers a choice between several assets.
pub fn download_all(
    config: &Config,
    cli: &CliOptions,
    dry_run: bool,
    select: Selector,
) -> Vec<PackageResult> {
    let mut results = Vec::with_capacity(config.repositories.len());
    for name in config.repositories.keys() {
        // The command line applies to every package, after its own section.
        let opts = effective_options(config, cli, name);
        let mut result = PackageResult {
            repo: name.clone(),
            installed: Vec::new(),
            error: None,
        };
        let outcome: Result<InstallOutcome> = if dry_run {
            planned_asset(name, &opts).map(|asset| InstallOutcome {
                url: asset,
                extracted: Vec::new(),
                tag: None,
                upgraded_from: None,
            })
        } else {
            install(name, &opts, select)
        };
        match outcome {
            Ok(o) => {
                if o.extracted.is_empty() {
                    result.installed.push(basename(&o.url));
                } else {
                    result.installed = o
                        .extracted
                        .iter()
                        .map(|p| basename(&p.to_string_lossy()))
                        .collect();
                }
            }
            Err(e) => result.error = Some(e.to_string()),
        }
        results.push(result);
    }
    results
}

fn basename(s: &str) -> String {
    s.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(s)
        .to_string()
}

/// Render the results the way `render_upgrade_results` does.
pub fn render_download_all(results: &[PackageResult], dry_run: bool) -> String {
    if results.is_empty() {
        return "No packages are defined in the config file.\n".to_string();
    }
    let mut out = if dry_run {
        String::from("Dry run - the following packages would be installed:\n\n")
    } else {
        String::from("Install results:\n\n")
    };
    let (mut ok, mut err) = (0, 0);
    for r in results {
        match &r.error {
            Some(e) => {
                out.push_str(&format!("✗ {}: {}\n", r.repo, e));
                err += 1;
            }
            None => {
                if dry_run {
                    out.push_str(&format!(
                        "• {}: would install {}\n",
                        r.repo,
                        r.installed.join(", ")
                    ));
                } else {
                    out.push_str(&format!(
                        "✓ {}: installed {}\n",
                        r.repo,
                        r.installed.join(", ")
                    ));
                }
                ok += 1;
            }
        }
    }
    out.push('\n');
    if dry_run {
        out.push_str(&format!(
            "Summary: {} would be installed, {} errors\n",
            ok, err
        ));
    } else {
        out.push_str(&format!("Summary: {} installed, {} errors\n", ok, err));
    }
    out
}
