//! eget-rs command-line entry point (flat flag style, mirrors `eget`).

use std::io::IsTerminal;

use clap::Parser;

use eget_rs::config::{effective_options, load_config, CliOptions};
use eget_rs::error::{msg, Error, Result};
use eget_rs::http::{format_rate_limit, Client};
use eget_rs::install::{
    install, list_installed, no_terminal_error, remove_installed, render_installed,
};
use eget_rs::tui::tui_menu;
use eget_rs::update::{check_github_token_status, render_upgrade_results, upgrade_all};

use eget_rs::download_all::{download_all, render_download_all};
#[derive(Parser)]
#[command(
    name = "eget-rs",
    override_usage = "[OPTIONS] TARGET",
    about = "Get prebuilt binaries from GitHub release assets"
)]
struct Cli {
    /// tagged release to use instead of latest
    #[arg(short = 't', long)]
    tag: Option<String>,

    /// include pre-releases when fetching the latest version
    #[arg(long = "pre-release")]
    pre_release: bool,

    /// download the source code for the target repo instead of a release
    #[arg(long)]
    source: bool,

    /// move to given location after extracting
    #[arg(long = "to")]
    to: Option<String>,

    /// target system to download for ("os/arch", "all" for all choices; defaults to the host system)
    #[arg(short = 's', long)]
    system: Option<String>,

    /// glob to select files for extraction
    #[arg(short = 'f', long = "file")]
    file: Option<String>,

    /// extract all candidate files
    #[arg(long)]
    all: bool,

    /// only print essential output
    #[arg(short = 'q', long)]
    quiet: bool,

    /// stop after downloading the asset (no extraction)
    #[arg(short = 'd', long = "download-only")]
    download_only: bool,

    /// only download if release is more recent than current version
    #[arg(long = "upgrade-only")]
    upgrade_only: bool,

    /// download a specific asset containing the given string; can be specified
    /// multiple times for additional filtering; use ^ for anti-match
    #[arg(short = 'a', long)]
    asset: Vec<String>,

    /// show the SHA-256 hash of the downloaded asset
    #[arg(long)]
    sha256: bool,

    /// verify the downloaded asset checksum against the one provided
    #[arg(long = "verify-sha256")]
    verify_sha256: Option<String>,

    /// verify a minisign signature of the asset or its checksum file against this public key
    /// (a minisign.pub file, a URL to one, or the base64 key)
    #[arg(long = "verify-key")]
    verify_key: Option<String>,

    /// show GitHub API rate limiting information
    #[arg(long)]
    rate: bool,

    /// list all installed packages
    #[arg(long = "list-installed")]
    list_installed: bool,

    /// upgrade all installed packages that have newer versions
    #[arg(long = "upgrade-all")]
    upgrade_all: bool,

    /// show what would be done without making changes
    #[arg(long = "dry-run")]
    dry_run: bool,

    /// interactively select packages to upgrade
    #[arg(long)]
    interactive: bool,

    /// remove the given file from $EGET_BIN or the current directory
    #[arg(short = 'r', long)]
    remove: bool,

    /// show version information
    #[arg(short = 'v', long)]
    version: bool,

    /// download all projects defined in the config file
    #[arg(short = 'D', long = "download-all")]
    download_all: bool,

    /// disable SSL verification for download requests
    #[arg(short = 'k', long = "disable-ssl")]
    disable_ssl: bool,

    /// open the interactive TUI action picker
    #[arg(long)]
    tui: bool,

    /// the target: a GitHub repo (owner/repo), a URL, or a local file
    #[arg(value_name = "TARGET")]
    target: Option<String>,
}

fn fatal(e: impl std::fmt::Display) -> ! {
    eprintln!("{}", e);
    std::process::exit(1);
}

/// Port of `eget.go:userSelect`: prompt on stderr, return the 0-based index.
fn user_select(choices: &[String]) -> Result<usize> {
    if !std::io::stdin().is_terminal() {
        return Err(no_terminal_error(choices));
    }
    for (i, c) in choices.iter().enumerate() {
        eprintln!("({}) {}", i + 1, c);
    }
    loop {
        eprint!("Enter selection number: ");
        let mut line = String::new();
        match std::io::stdin().read_line(&mut line) {
            Ok(0) => return Err(msg("Error reading selection")),
            Ok(_) => match line.trim().parse::<usize>() {
                Ok(n) if n >= 1 && n <= choices.len() => return Ok(n - 1),
                Ok(n) => eprintln!("Invalid selection: {} is out of bounds", n),
                Err(e) => eprintln!("Invalid selection: {}", e),
            },
            Err(e) => eprintln!("Invalid selection: {}", e),
        }
    }
}

fn build_cli_options(cli: &Cli) -> CliOptions {
    // Bool flags map to Some(true) when passed, None otherwise, so an unpassed
    // flag defers to config (matching `eget`'s presence-flag semantics).
    CliOptions {
        tag: cli.tag.clone(),
        prerelease: cli.pre_release.then_some(true),
        source: cli.source.then_some(true),
        output: cli.to.clone(),
        system: cli.system.clone(),
        extract_file: cli.file.clone(),
        all: cli.all.then_some(true),
        quiet: cli.quiet.then_some(true),
        download_only: cli.download_only.then_some(true),
        upgrade_only: cli.upgrade_only.then_some(true),
        asset: (!cli.asset.is_empty()).then(|| cli.asset.clone()),
        hash: cli.sha256.then_some(true),
        verify: cli.verify_sha256.clone(),
        verify_key: cli.verify_key.clone(),
        disable_ssl: cli.disable_ssl.then_some(true),
    }
}

fn main() {
    let cli = Cli::parse();

    if cli.version {
        println!("eget-rs version {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let config = match load_config() {
        Ok(c) => c,
        Err(e) => fatal(e),
    };
    let cli_opts = build_cli_options(&cli);

    if cli.rate {
        let client = match Client::new(cli.disable_ssl) {
            Ok(c) => c,
            Err(e) => fatal(e),
        };
        match client.get_rate_limit() {
            Ok(rl) => {
                println!("{}", format_rate_limit(&rl));
                return;
            }
            Err(e) => fatal(e),
        }
    }

    if cli.list_installed {
        match list_installed() {
            Ok(entries) => {
                print!("{}", render_installed(&entries));
                return;
            }
            Err(e) => fatal(e),
        }
    }

    if cli.upgrade_all {
        check_github_token_status();
        let results = upgrade_all(cli.dry_run, cli.interactive);
        print!("{}", render_upgrade_results(&results, cli.dry_run));
        return;
    }

    if cli.source {
        eprintln!("eget-rs: --source is not yet supported in the Rust port");
        std::process::exit(2);
    }

    if cli.download_all {
        let mut select = |choices: &[String]| -> Result<usize> { user_select(choices) };
        let results = download_all(&config, &cli_opts, cli.dry_run, &mut select);
        print!("{}", render_download_all(&results, cli.dry_run));
        if results.iter().any(|r| r.error.is_some()) {
            std::process::exit(1);
        }
        return;
    }

    if cli.tui {
        let client = match Client::new(cli.disable_ssl) {
            Ok(c) => c,
            Err(e) => fatal(e),
        };
        tui_menu(&client);
        return;
    }

    let target = match &cli.target {
        Some(t) => t.clone(),
        None => {
            println!("no target given");
            let mut out = std::io::stdout();
            use clap::CommandFactory;
            let _ = Cli::command().write_help(&mut out);
            return;
        }
    };

    if cli.remove {
        let ebin = std::env::var("EGET_BIN").unwrap_or_default();
        let path = std::path::Path::new(&ebin).join(&target);
        match std::fs::remove_file(&path) {
            Ok(()) => println!("Removed `{}`", path.display()),
            Err(e) => eprintln!("{}", e),
        }
        if let Err(e) = remove_installed(&target) {
            eprintln!("Warning: failed to remove from installed tracking: {}", e);
        }
        return;
    }

    if cli.disable_ssl {
        eprintln!("warning: SSL verification is disabled");
    }

    let opts = effective_options(&config, &cli_opts, &target);
    let mut select = |choices: &[String]| -> Result<usize> { user_select(choices) };

    match install(&target, &opts, &mut select) {
        Ok(_) => {}
        Err(e) => {
            if let Error::NoUpgrade = e {
                if !opts.quiet {
                    eprintln!("{}: {}", target, e);
                }
                return;
            }
            if let Error::Signature(m) = &e {
                eprintln!("{}: {}", target, m);
                std::process::exit(1);
            }
            fatal(e);
        }
    }
}
