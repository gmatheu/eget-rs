//! Unified error type for the eget-rs port.
//!
//! Error display strings mirror the Go implementation exactly so CLI output and
//! state-file behavior stay compatible with `eget`.

use std::fmt;

use crate::github::GithubErrorBody;

/// Result alias used across the crate. The error type is a defaulted parameter
/// so common call sites stay short while precise errors remain available.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// An error response from the GitHub API.
#[derive(Debug, Clone)]
pub struct GithubError {
    /// `reqwest`/`http` status line, e.g. `"403 Forbidden"`.
    pub status: String,
    /// Numeric status code, e.g. `403`.
    pub code: u16,
    /// Raw response body.
    pub body: Vec<u8>,
    /// The request URL.
    pub url: String,
}

impl fmt::Display for GithubError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Mirrors find.go GithubError.Error(): 403 renders the parsed message and
        // documentation URL; everything else renders the status plus request URL.
        if self.code == 403 {
            let parsed: GithubErrorBody = serde_json::from_slice(&self.body).unwrap_or_default();
            let doc = parsed.documentation_url.unwrap_or_default();
            write!(f, "{}: {}: {}", self.status, parsed.message, doc)
        } else {
            write!(f, "{} (URL: {})", self.status, self.url)
        }
    }
}

/// Top-level error enum.
#[derive(Debug)]
pub enum Error {
    /// The requested release is not newer than the installed one (find.go ErrNoUpgrade).
    NoUpgrade,
    /// A GitHub API error.
    Github(GithubError),
    /// A SHA-256 checksum mismatch (verify.go Sha256Error).
    Sha256Mismatch { expected: Vec<u8>, got: Vec<u8> },
    /// A signature check against a pinned public key failed.
    Signature(String),
    /// A generic message error. Its `Display` is the message verbatim.
    Msg(String),
    /// An I/O error.
    Io(std::io::Error),
    /// An HTTP/transport error.
    Http(reqwest::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoUpgrade => {
                write!(
                    f,
                    "requested release is not more recent than current version"
                )
            }
            Error::Github(e) => write!(f, "{}", e),
            Error::Sha256Mismatch { expected, got } => {
                write!(
                    f,
                    "sha256 checksum mismatch:\nexpected: {}\ngot:      {}",
                    hex(expected),
                    hex(got)
                )
            }
            Error::Msg(m) => write!(f, "{}", m),
            Error::Signature(m) => write!(f, "{}", m),
            Error::Io(e) => write!(f, "{}", e),
            Error::Http(e) => write!(f, "{}", e),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            Error::Http(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        Error::Http(e)
    }
}

/// Convenience constructor for a message error.
pub fn msg(s: impl Into<String>) -> Error {
    Error::Msg(s.into())
}

/// Lowercase hex encoding (matches Go's `%x`).
pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{:02x}", b));
    }
    s
}
