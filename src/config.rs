//! Configuration and installed-state, format-compatible with the Go tool.
//!
//! The TOML files (`~/.eget.toml`, `~/.eget.installed.toml`) use the same keys as
//! the Go implementation so both tools can share state. Timestamps are stored as
//! TOML datetimes (`toml::value::Datetime`) to match Go's unquoted wire format.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{msg, Error, Result};

/// The TOML datetime type used for stored timestamps.
pub type TomlDatetime = toml::value::Datetime;

/// Convert a UTC time to a TOML datetime (for writing state files).
pub fn toml_dt_from_chrono(dt: &chrono::DateTime<chrono::Utc>) -> TomlDatetime {
    let s = dt.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    s.parse::<TomlDatetime>()
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".parse().unwrap())
}

/// Convert a stored TOML datetime to a UTC time (for upgrade comparisons).
pub fn chrono_from_toml_dt(dt: &TomlDatetime) -> Option<chrono::DateTime<chrono::Utc>> {
    chrono::DateTime::parse_from_rfc3339(&dt.to_string())
        .ok()
        .map(|t| t.with_timezone(&chrono::Utc))
}

/// `[global]` section. Fields are `Option` so "unset" is distinguishable (the
/// Go `Meta.IsDefined` fallback pattern).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ConfigGlobal {
    pub all: Option<bool>,
    pub download_only: Option<bool>,
    pub file: Option<String>,
    pub github_token: Option<String>,
    pub quiet: Option<bool>,
    pub show_hash: Option<bool>,
    #[serde(rename = "download_source")]
    pub source: Option<bool>,
    pub system: Option<String>,
    pub target: Option<String>,
    pub upgrade_only: Option<bool>,
    pub verify_key: Option<String>,
}

/// A per-repository section.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ConfigRepository {
    pub all: Option<bool>,
    pub asset_filters: Option<Vec<String>>,
    pub download_only: Option<bool>,
    pub file: Option<String>,
    pub name: Option<String>,
    pub quiet: Option<bool>,
    pub show_hash: Option<bool>,
    #[serde(rename = "download_source")]
    pub source: Option<bool>,
    pub system: Option<String>,
    pub tag: Option<String>,
    pub target: Option<String>,
    pub upgrade_only: Option<bool>,
    pub verify_key: Option<String>,
    #[serde(rename = "verify_sha256")]
    pub verify: Option<String>,
    pub disable_ssl: Option<bool>,
}

/// The full parsed configuration.
#[derive(Debug, Clone, Default)]
pub struct Config {
    pub global: ConfigGlobal,
    pub repositories: BTreeMap<String, ConfigRepository>,
}

/// One recorded installation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledEntry {
    pub repo: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_at: Option<TomlDatetime>,
    pub url: String,
    pub asset: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default)]
    pub extracted_files: Vec<String>,
    #[serde(default)]
    pub options: toml::Table,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_date: Option<TomlDatetime>,
}

/// The installed-state file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InstalledConfig {
    #[serde(default)]
    pub installed: BTreeMap<String, InstalledEntry>,
}

/// Resolved per-run options (the `Flags` struct minus `remove`).
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub tag: String,
    pub prerelease: bool,
    pub source: bool,
    pub output: String,
    pub system: String,
    pub extract_file: String,
    pub all: bool,
    pub quiet: bool,
    pub download_only: bool,
    pub upgrade_only: bool,
    pub asset: Vec<String>,
    pub hash: bool,
    pub verify: String,
    pub disable_ssl: bool,
    pub verify_key: String,
}

/// CLI overrides; `None` means "not provided on the command line".
#[derive(Debug, Clone, Default)]
pub struct CliOptions {
    pub tag: Option<String>,
    pub prerelease: Option<bool>,
    pub source: Option<bool>,
    pub output: Option<String>,
    pub system: Option<String>,
    pub extract_file: Option<String>,
    pub all: Option<bool>,
    pub quiet: Option<bool>,
    pub download_only: Option<bool>,
    pub upgrade_only: Option<bool>,
    pub asset: Option<Vec<String>>,
    pub hash: Option<bool>,
    pub verify: Option<String>,
    pub disable_ssl: Option<bool>,
    pub verify_key: Option<String>,
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE").map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

/// Expand a leading `~` (and `~/...`) to the current user's home directory.
///
/// Port of `home/home.go:Expand`. The `~user` form is left unchanged (resolving
/// another user's home needs a passwd lookup outside the standard library).
pub fn expand_tilde(path: &str) -> Result<String> {
    if !path.starts_with('~') {
        return Ok(path.to_string());
    }
    let first = path.split('/').next().unwrap_or("");
    if first == "~" {
        let home = home_dir().ok_or_else(|| msg("expand tilde: could not find home directory"))?;
        return Ok(format!("{}{}", home.display(), &path[first.len()..]));
    }
    Ok(path.to_string())
}

fn os_config_path(home: Option<&Path>) -> PathBuf {
    let config_dir = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
    };
    let fallback = home.map(|h| {
        h.join(if cfg!(windows) {
            "LocalAppData"
        } else {
            ".config"
        })
    });
    config_dir
        .or(fallback)
        .map(|b| b.join("eget").join("eget.toml"))
        .unwrap_or_else(|| PathBuf::from("eget/eget.toml"))
}

/// The ordered list of config file locations searched by [`load_config`].
pub fn config_search_paths() -> Vec<PathBuf> {
    let home = home_dir();
    let mut paths = Vec::new();
    if let Ok(p) = std::env::var("EGET_CONFIG") {
        paths.push(PathBuf::from(p));
    } else if let Some(h) = &home {
        paths.push(h.join(".eget.toml"));
    }
    paths.push(PathBuf::from("eget.toml"));
    paths.push(os_config_path(home.as_deref()));
    paths
}

fn parse_config(content: &str) -> Result<Config> {
    let table: toml::Table = toml::from_str(content).map_err(|e| msg(e.to_string()))?;
    let global: ConfigGlobal = match table.get("global") {
        Some(v) => v.clone().try_into().map_err(|e| msg(e.to_string()))?,
        None => ConfigGlobal::default(),
    };
    let mut repositories = BTreeMap::new();
    for (k, v) in &table {
        if k == "global" || !v.is_table() {
            continue;
        }
        let repo: ConfigRepository = v.clone().try_into().map_err(|e| msg(e.to_string()))?;
        repositories.insert(k.clone(), repo);
    }
    Ok(Config {
        global,
        repositories,
    })
}

fn load_config_file(path: &Path) -> Result<Option<Config>> {
    match std::fs::read_to_string(path) {
        Ok(content) => Ok(Some(
            parse_config(&content).map_err(|e| msg(format!("{}: {}", path.display(), e)))?,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::Io(e)),
    }
}

/// Load configuration following the search order in `config.go`.
pub fn load_config() -> Result<Config> {
    for path in config_search_paths() {
        if let Some(cfg) = load_config_file(&path)? {
            return Ok(cfg);
        }
    }
    Ok(Config::default())
}

/// Path of the installed-state file (`installed.go:getInstalledConfigPath`).
pub fn installed_config_path() -> PathBuf {
    let home = home_dir();
    let config_path = home
        .as_ref()
        .map(|h| h.join(".eget.installed.toml"))
        .unwrap_or_else(|| PathBuf::from(".eget.installed.toml"));
    if config_path.exists() {
        return config_path;
    }
    let config_dir = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
    };
    let fallback = home.map(|h| h.join(".config"));
    config_dir
        .or(fallback)
        .map(|b| b.join("eget").join("installed.toml"))
        .unwrap_or_else(|| PathBuf::from("eget/installed.toml"))
}

/// Load the installed-state file.
pub fn load_installed() -> Result<InstalledConfig> {
    let path = installed_config_path();
    match std::fs::read_to_string(&path) {
        Ok(content) => toml::from_str(&content)
            .map_err(|e| msg(format!("failed to load installed config: {}", e))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(InstalledConfig::default()),
        Err(e) => Err(msg(format!("failed to load installed config: {}", e))),
    }
}

/// Save the installed-state file.
pub fn save_installed(cfg: &InstalledConfig) -> Result<()> {
    let path = installed_config_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| msg(format!("failed to create config directory: {}", e)))?;
    }
    let s = toml::to_string(cfg).map_err(|e| msg(format!("failed to encode config: {}", e)))?;
    std::fs::write(&path, s).map_err(|e| msg(format!("failed to create config file: {}", e)))?;
    Ok(())
}

fn coalesce<T: Clone>(cli: &Option<T>, proj: Option<T>, glob: Option<T>, default: T) -> T {
    cli.clone().or(proj).or(glob).unwrap_or(default)
}

/// Resolve effective per-run options: CLI beats project config beats global
/// config beats default. `~` is expanded in the resolved output path.
pub fn effective_options(config: &Config, cli: &CliOptions, project: &str) -> Options {
    // Mirror SetGlobalOptionsFromConfig: surface a configured token to the HTTP
    // layer (which reads the environment) when none is already set.
    if let Some(tok) = &config.global.github_token {
        if !tok.is_empty() && std::env::var_os("EGET_GITHUB_TOKEN").is_none() {
            std::env::set_var("EGET_GITHUB_TOKEN", tok);
        }
    }

    let proj = config.repositories.get(project);

    let output = coalesce(
        &cli.output,
        proj.and_then(|p| p.target.clone()),
        config.global.target.clone(),
        String::new(),
    );
    let output = expand_tilde(&output).unwrap_or(output);

    Options {
        tag: coalesce(
            &cli.tag,
            proj.and_then(|p| p.tag.clone()),
            None,
            String::new(),
        ),
        prerelease: coalesce(&cli.prerelease, None, None, false),
        source: coalesce(
            &cli.source,
            proj.and_then(|p| p.source),
            config.global.source,
            false,
        ),
        output,
        system: coalesce(
            &cli.system,
            proj.and_then(|p| p.system.clone()),
            config.global.system.clone(),
            String::new(),
        ),
        extract_file: coalesce(
            &cli.extract_file,
            proj.and_then(|p| p.file.clone()),
            config.global.file.clone(),
            String::new(),
        ),
        all: coalesce(&cli.all, proj.and_then(|p| p.all), config.global.all, false),
        quiet: coalesce(
            &cli.quiet,
            proj.and_then(|p| p.quiet),
            config.global.quiet,
            false,
        ),
        download_only: coalesce(
            &cli.download_only,
            proj.and_then(|p| p.download_only),
            config.global.download_only,
            false,
        ),
        upgrade_only: coalesce(
            &cli.upgrade_only,
            proj.and_then(|p| p.upgrade_only),
            config.global.upgrade_only,
            false,
        ),
        asset: coalesce(
            &cli.asset,
            proj.and_then(|p| p.asset_filters.clone()),
            None,
            Vec::new(),
        ),
        hash: coalesce(
            &cli.hash,
            proj.and_then(|p| p.show_hash),
            config.global.show_hash,
            false,
        ),
        verify: coalesce(
            &cli.verify,
            proj.and_then(|p| p.verify.clone()),
            None,
            String::new(),
        ),
        disable_ssl: coalesce(
            &cli.disable_ssl,
            proj.and_then(|p| p.disable_ssl),
            None,
            false,
        ),
        verify_key: coalesce(
            &cli.verify_key,
            proj.and_then(|p| p.verify_key.clone()),
            config.global.verify_key.clone(),
            String::new(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_precedence() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("eget.toml");
        std::fs::write(
            &cfg,
            r#"
            [global]
            all = true
            system = "linux/amd64"
            show_hash = true

            ["user/repo"]
            quiet = true
            system = "darwin/arm64"
            "#,
        )
        .unwrap();

        std::env::set_var("EGET_CONFIG", &cfg);
        let config = load_config().expect("load fixture");
        std::env::remove_var("EGET_CONFIG");

        // Global -> repo fallback: `all`/`show_hash` unset for user/repo fall back
        // to the global values; `quiet` is set on the repo; `system` is overridden.
        let opts = effective_options(&config, &CliOptions::default(), "user/repo");
        assert!(opts.all, "global `all` should fall back to the repo");
        assert!(opts.hash, "global `show_hash` should fall back to the repo");
        assert!(opts.quiet, "repo `quiet` should be used");
        assert_eq!(opts.system, "darwin/arm64", "repo `system` beats global");

        // A repo absent from the config still sees global values.
        let opts = effective_options(&config, &CliOptions::default(), "other/thing");
        assert_eq!(
            opts.system, "linux/amd64",
            "global `system` used when no repo"
        );

        // CLI beats project and global config.
        let cli = CliOptions {
            all: Some(false),
            system: Some("windows/amd64".into()),
            quiet: Some(false),
            ..Default::default()
        };
        let opts = effective_options(&config, &cli, "user/repo");
        assert!(!opts.all, "CLI `all` beats config");
        assert_eq!(opts.system, "windows/amd64", "CLI `system` beats config");
        assert!(!opts.quiet, "CLI `quiet` beats repo");
    }

    #[test]
    fn expand_tilde_home() {
        let home = home_dir().unwrap();
        assert_eq!(
            expand_tilde("~/foo").unwrap(),
            format!("{}/foo", home.display())
        );
        assert_eq!(expand_tilde("plain/path").unwrap(), "plain/path");
    }
}
