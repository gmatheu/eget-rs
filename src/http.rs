//! HTTP client (GitHub API + asset downloads), ported from `dl.go`.
//!
//! Uses `reqwest`'s blocking interface with the rustls TLS backend. A User-Agent
//! is set on every request (GitHub's API rejects requests without one).

use std::io::{Read, Write};

use crate::error::{msg, Error, Result};
use crate::github::{RateLimit, RateLimitResponse};
use crate::target::is_local_file;

/// A blocking HTTP client with optional relaxed TLS verification.
#[derive(Clone)]
pub struct Client {
    inner: reqwest::blocking::Client,
    disable_ssl: bool,
}

impl Client {
    /// Build a client. `disable_ssl` accepts invalid certificates (insecure).
    pub fn new(disable_ssl: bool) -> Result<Client> {
        let inner = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::limited(10))
            .user_agent(concat!("eget-rs/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(1800))
            .danger_accept_invalid_certs(disable_ssl)
            .build()?;
        Ok(Client { inner, disable_ssl })
    }

    /// Perform a GET, attaching GitHub auth headers only to `api.github.com`.
    pub fn get(&self, url: &str) -> Result<reqwest::blocking::Response> {
        let is_api = url.starts_with("https://api.github.com/");
        let token = auth_token();

        if is_api && token.is_some() && self.disable_ssl {
            return Err(msg(
                "cannot use GitHub token if SSL verification is disabled",
            ));
        }

        let mut req = self.inner.get(url);
        if is_api {
            req = req
                .header("Accept", "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2022-11-28");
            if let Some(tok) = token {
                req = req.header("Authorization", format!("Bearer {}", tok));
            }
        }
        Ok(req.send()?)
    }

    /// Download `url` into `out`, streaming through a progress bar unless `quiet`.
    pub fn download(&self, url: &str, out: &mut dyn Write, quiet: bool) -> Result<()> {
        if is_local_file(url) {
            let mut f = std::fs::File::open(url)?;
            std::io::copy(&mut f, out)?;
            return Ok(());
        }

        let mut resp = self.get(url)?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = String::from_utf8_lossy(&resp.bytes()?).to_string();
            return Err(msg(format!("download error: {}: {}", status, body)));
        }

        let total = resp.content_length().unwrap_or(0);
        let bar = if quiet {
            indicatif::ProgressBar::hidden()
        } else if total > 0 {
            let b = indicatif::ProgressBar::new(total);
            b.set_style(
                indicatif::ProgressStyle::with_template("{msg} [{bar:10}] {bytes}/{total_bytes}")
                    .unwrap()
                    .progress_chars("=> "),
            );
            b.set_message("Downloading");
            b
        } else {
            let b = indicatif::ProgressBar::new(0);
            b.set_style(
                indicatif::ProgressStyle::with_template("{msg} {bytes}")
                    .unwrap()
                    .progress_chars("=> "),
            );
            b.set_message("Downloading");
            b
        };

        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = resp.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            bar.inc(n as u64);
        }
        bar.finish();
        Ok(())
    }

    /// Fetch the `core` rate-limit bucket.
    pub fn get_rate_limit(&self) -> Result<RateLimit> {
        let url = "https://api.github.com/rate_limit";
        let resp = self.get(url)?;
        if !resp.status().is_success() {
            let status = format!("{}", resp.status());
            let code = resp.status().as_u16();
            let body = resp.bytes()?.to_vec();
            return Err(Error::Github(crate::error::GithubError {
                status,
                code,
                body,
                url: url.to_string(),
            }));
        }
        let parsed: RateLimitResponse = serde_json::from_slice(&resp.bytes()?)?;
        parsed
            .resources
            .get("core")
            .copied()
            .ok_or_else(|| msg("no core rate limit in response"))
    }
}

/// Resolve a GitHub token from the environment (`dl.go:getGithubToken`).
///
/// `$EGET_GITHUB_TOKEN` wins over `$GITHUB_TOKEN`; a leading `@` names a file
/// whose contents are the token.
pub fn auth_token() -> Option<String> {
    let raw = std::env::var("EGET_GITHUB_TOKEN")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("GITHUB_TOKEN").ok().filter(|s| !s.is_empty()))?;
    match raw.strip_prefix('@') {
        Some(path) => {
            let path = crate::config::expand_tilde(path).ok()?;
            match std::fs::read_to_string(&path) {
                Ok(b) => Some(b.trim_end_matches(['\r', '\n']).to_string()),
                Err(e) => {
                    eprintln!("warning: not using github token: {}", e);
                    None
                }
            }
        }
        None => Some(raw),
    }
}

/// Format a rate-limit line the way `dl.go`'s `RateLimit.String()` does.
pub fn format_rate_limit(rl: &RateLimit) -> String {
    let now = chrono::Utc::now();
    let rtime = rl.reset_time();
    if rtime < now {
        format!(
            "Limit: {}, Remaining: {}, Reset: {}",
            rl.limit,
            rl.remaining,
            rtime.to_rfc2822()
        )
    } else {
        let dur = (rtime - now).to_std().unwrap_or_default();
        format!(
            "Limit: {}, Remaining: {}, Reset: {} ({:?})",
            rl.limit,
            rl.remaining,
            rtime.to_rfc2822(),
            dur
        )
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Msg(e.to_string())
    }
}
