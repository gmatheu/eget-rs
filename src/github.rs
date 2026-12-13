//! Serde types mirroring the GitHub API responses used by the port.
//!
//! Field names are exact snake_case; unknown fields are tolerated (GitHub adds
//! fields regularly), so no `deny_unknown_fields`.

use serde::Deserialize;

/// A GitHub release (subset of the API object we consume).
#[derive(Debug, Clone, Deserialize)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub draft: bool,
    pub created_at: chrono::DateTime<chrono::Utc>,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

/// A release asset (subset).
#[derive(Debug, Clone, Deserialize)]
pub struct Asset {
    pub name: String,
    #[serde(default)]
    pub size: u64,
    pub browser_download_url: String,
}

/// Rate-limit bucket. `reset` is a Unix epoch in seconds, not a datetime string.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct RateLimit {
    pub limit: u64,
    pub remaining: u64,
    pub reset: i64,
}

impl RateLimit {
    /// `reset` as a `chrono` time.
    pub fn reset_time(&self) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(self.reset, 0)
            .unwrap_or_else(|| chrono::DateTime::from_timestamp(0, 0).unwrap())
    }
}

/// Wrapper for the `/rate_limit` response.
#[derive(Debug, Clone, Deserialize)]
pub struct RateLimitResponse {
    pub resources: std::collections::HashMap<String, RateLimit>,
}

/// GitHub error body (`documentation_url` optional).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct GithubErrorBody {
    pub message: String,
    pub documentation_url: Option<String>,
}
