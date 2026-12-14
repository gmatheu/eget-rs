//! Asset discovery, ported from `find.go`.

use chrono::{DateTime, Utc};

use crate::error::{msg, Error, GithubError, Result};
use crate::github::Release;
use crate::http::Client;

/// A Finder lists the candidate asset URLs for a project.
pub trait Finder {
    fn find(&self) -> Result<Vec<String>>;
}

/// Percent-encode a single path segment (encodes `/` and other reserved bytes).
fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// Finds assets for a GitHub repo at a given tag (`"latest"` or `"tags/<tag>"`).
pub struct GithubAssetFinder {
    pub client: Client,
    pub repo: String,
    pub tag: String,
    pub prerelease: bool,
    pub min_time: Option<DateTime<Utc>>,
}

impl GithubAssetFinder {
    fn get_latest_tag(&self) -> Result<String> {
        let url = format!("https://api.github.com/repos/{}/releases", self.repo);
        let resp = self.client.get(&url)?;
        let body = resp.bytes()?;
        let releases: Vec<Release> =
            serde_json::from_slice(&body).map_err(|e| msg(format!("pre-release finder: {}", e)))?;
        releases
            .first()
            .map(|r| r.tag_name.clone())
            .ok_or_else(|| msg("no releases found"))
    }

    fn asset_urls(release: &Release) -> Vec<String> {
        release
            .assets
            .iter()
            .map(|a| a.browser_download_url.clone())
            .collect()
    }

    fn find_match(&self, tag: &str) -> Result<Release> {
        for page in 1.. {
            let url = format!(
                "https://api.github.com/repos/{}/releases?page={}",
                self.repo, page
            );
            let resp = self.client.get(&url)?;
            if resp.status() != reqwest::StatusCode::OK {
                let status = format!("{}", resp.status());
                let code = resp.status().as_u16();
                let body = resp.bytes()?.to_vec();
                return Err(Error::Github(GithubError {
                    status,
                    code,
                    body,
                    url,
                }));
            }
            let body = resp.bytes()?;
            let releases: Vec<Release> = serde_json::from_slice(&body)?;
            let last_page = releases.len() < 30;
            for r in releases {
                if !self.prerelease && r.prerelease {
                    continue;
                }
                let fresh = self.min_time.is_none_or(|mt| r.created_at >= mt);
                if r.tag_name.contains(tag) && fresh {
                    return Ok(r);
                }
            }
            if last_page {
                break;
            }
        }
        Err(msg(format!("no matching tag for '{}'", tag)))
    }
}

impl GithubAssetFinder {
    /// The release this finder points at; `Error::NoUpgrade` when it is older
    /// than `min_time`.
    pub fn find_release(&self) -> Result<Release> {
        let mut tag = self.tag.clone();
        if self.prerelease && tag == "latest" {
            tag = format!("tags/{}", self.get_latest_tag()?);
        }

        let url = if tag == "latest" {
            format!("https://api.github.com/repos/{}/releases/latest", self.repo)
        } else if let Some(t) = tag.strip_prefix("tags/") {
            format!(
                "https://api.github.com/repos/{}/releases/tags/{}",
                self.repo,
                percent_encode(t)
            )
        } else {
            format!(
                "https://api.github.com/repos/{}/releases/{}",
                self.repo,
                percent_encode(&tag)
            )
        };

        let resp = self.client.get(&url)?;
        if resp.status() != reqwest::StatusCode::OK {
            let status = format!("{}", resp.status());
            let code = resp.status().as_u16();
            let body = resp.bytes()?.to_vec();
            if tag.starts_with("tags/") && code == 404 {
                return self.find_match(tag.trim_start_matches("tags/"));
            }
            return Err(Error::Github(GithubError {
                status,
                code,
                body,
                url,
            }));
        }

        let body = resp.bytes()?;
        let release: Release = serde_json::from_slice(&body)?;
        if let Some(mt) = self.min_time {
            if release.created_at < mt {
                return Err(Error::NoUpgrade);
            }
        }
        Ok(release)
    }
}

impl Finder for GithubAssetFinder {
    fn find(&self) -> Result<Vec<String>> {
        Ok(Self::asset_urls(&self.find_release()?))
    }
}

/// Returns a single direct URL as the only asset (local files / plain URLs).
pub struct DirectAssetFinder {
    pub url: String,
}

impl Finder for DirectAssetFinder {
    fn find(&self) -> Result<Vec<String>> {
        Ok(vec![self.url.clone()])
    }
}
