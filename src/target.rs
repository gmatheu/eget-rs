//! Target/name/URL helpers, ported from `eget.go` and `installed.go`.

use std::sync::LazyLock;

use crate::error::{msg, Result};

/// True when `s` parses as a URL with a non-empty scheme and host.
///
/// Hand-rolled (no `url` dep): `scheme://host/...` with both parts non-empty.
pub fn is_url(s: &str) -> bool {
    match s.split_once("://") {
        Some((scheme, rest)) => {
            !scheme.is_empty() && {
                let host = rest.split('/').next().unwrap_or("");
                !host.is_empty()
            }
        }
        None => false,
    }
}

/// Exact port of eget.go's ghrgx. `\w` is ASCII here to match Go's regexp.
static GITHUB_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"^(http(s)?://)?github\.com/[0-9A-Za-z_,\-]+/[0-9A-Za-z_,\-]+(.git)?(/)?$")
        .expect("valid github url regex")
});

/// True when `s` is a GitHub repo URL (`github.com/<owner>/<repo>`).
pub fn is_github_url(s: &str) -> bool {
    GITHUB_RE.is_match(s)
}

/// True when `s` names an existing local file.
pub fn is_local_file(s: &str) -> bool {
    std::fs::metadata(s).is_ok()
}

/// Split a GitHub target into `(owner, repo)`.
///
/// Accepts `user/repo`, `github.com/user/repo`, and
/// `http(s)://github.com/user/repo(.git)?`. Errors with
/// `invalid argument (must be of the form `user/repo`)` on a bad shape.
pub fn split_github_repo(target: &str) -> Result<(String, String)> {
    let mut s = target.to_string();
    if is_github_url(target) {
        match target.split_once("github.com/") {
            Some((_, after)) => {
                // Trim leading/trailing '/' (Go: strings.Trim(after, "/")).
                s = after.trim_matches('/').to_string();
                // Strip a trailing ".git" so `repo.git` yields `repo`.
                if s.ends_with(".git") {
                    s.truncate(s.len() - 4);
                    s = s.trim_end_matches('/').to_string();
                }
            }
            None => return Err(msg(format!("invalid GitHub repo URL {}", target))),
        }
    }

    if s.matches('/').count() != 1 {
        return Err(msg("invalid argument (must be of the form `user/repo`)"));
    }
    let mut parts = s.split('/');
    let owner = parts.next().unwrap_or("");
    let repo = parts.next().unwrap_or("");
    if owner.is_empty() || repo.is_empty() {
        return Err(msg("invalid argument (must be of the form `user/repo`)"));
    }
    Ok((owner.to_string(), repo.to_string()))
}

/// Replace the tag in a GitHub release download URL with `new_tag`.
///
/// Exact port of `eget.go:41-55`. `new_tag` empty or `"latest"` rewrites to the
/// `releases/latest/download` form; non-release-download URLs are unchanged.
pub fn replace_tag_in_url(url: &str, new_tag: &str) -> String {
    let parts: Vec<&str> = url.split('/').collect();
    if parts.len() < 9
        || parts[2] != "github.com"
        || parts[5] != "releases"
        || parts[6] != "download"
    {
        return url.to_string();
    }
    let asset = parts[8..].join("/");
    if new_tag.is_empty() || new_tag == "latest" {
        return [
            parts[0], parts[1], parts[2], parts[3], parts[4], "releases", "latest", "download",
        ]
        .iter()
        .copied()
        .chain(std::iter::once(asset.as_str()))
        .collect::<Vec<&str>>()
        .join("/");
    }
    let mut parts = parts;
    parts[7] = new_tag;
    parts.join("/")
}

/// Normalize a target to the key used in the installed-state map.
///
/// Exact port of `installed.go:145-170`, including its GitHub-URL slicing quirk
/// (a `github.com/<owner>/<repo>` target normalizes to just `<owner>`). Kept
/// byte-compatible so the Go and Rust tools share `~/.eget.installed.toml`.
pub fn normalize_repo_name(target: &str) -> String {
    if target.contains("github.com/") {
        let parts: Vec<&str> = target.split("github.com/").collect();
        if parts.len() > 1 {
            let mut path = parts[1].to_string();
            if let Some(p) = path.strip_suffix('/') {
                path = p.to_string();
            }
            if let Some(p) = path.strip_suffix(".git") {
                path = p.to_string();
            }
            if let Some(idx) = path.find('/') {
                if idx > 0 {
                    // repoPart = path[:idx+1+Index(path[idx+1:], "/")]; Index -> -1 when absent.
                    let cut = match path[idx + 1..].find('/') {
                        Some(s) => idx + 1 + s,
                        None => idx,
                    };
                    let repo_part = &path[..cut];
                    let repo_part = if repo_part.is_empty() {
                        path.as_str()
                    } else {
                        repo_part
                    };
                    let trimmed = repo_part.strip_suffix('/').unwrap_or(repo_part);
                    return trimmed.to_string();
                }
            }
            return path;
        }
    }
    if target.matches('/').count() == 1 && !target.contains("://") {
        return target.to_string();
    }
    target.strip_suffix('/').unwrap_or(target).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace_tag_in_url_cases() {
        let old = "https://github.com/junegunn/fzf/releases/download/v0.44.0/fzf-0.44.0-linux_amd64.tar.gz";
        assert_eq!(
            replace_tag_in_url(old, "v0.45.0"),
            "https://github.com/junegunn/fzf/releases/download/v0.45.0/fzf-0.44.0-linux_amd64.tar.gz"
        );
        assert_eq!(
            replace_tag_in_url(old, "latest"),
            "https://github.com/junegunn/fzf/releases/latest/download/fzf-0.44.0-linux_amd64.tar.gz"
        );
        assert_eq!(
            replace_tag_in_url(old, ""),
            "https://github.com/junegunn/fzf/releases/latest/download/fzf-0.44.0-linux_amd64.tar.gz"
        );
        assert_eq!(
            replace_tag_in_url("https://example.com/releases/download/v1.0/tool", "v2.0"),
            "https://example.com/releases/download/v1.0/tool"
        );
    }

    #[test]
    fn normalize_repo_name_cases() {
        // Ground-truth values verified against the Go implementation.
        assert_eq!(normalize_repo_name("user/repo"), "user/repo");
        assert_eq!(normalize_repo_name("https://github.com/user/repo"), "user");
        assert_eq!(
            normalize_repo_name("https://github.com/user/repo.git/"),
            "user"
        );
        assert_eq!(
            normalize_repo_name("user/repo/extra/more"),
            "user/repo/extra/more"
        );
        assert_eq!(
            normalize_repo_name("https://example.com/foo/bar"),
            "https://example.com/foo/bar"
        );
    }

    #[test]
    fn split_github_repo_cases() {
        assert_eq!(
            split_github_repo("user/repo").unwrap(),
            ("user".into(), "repo".into())
        );
        assert_eq!(
            split_github_repo("github.com/user/repo").unwrap(),
            ("user".into(), "repo".into())
        );
        assert_eq!(
            split_github_repo("https://github.com/user/repo.git").unwrap(),
            ("user".into(), "repo".into())
        );
        assert!(split_github_repo("nosplit").is_err());
        assert!(split_github_repo("a/b/c").is_err());
    }

    #[test]
    fn url_and_github_detection() {
        assert!(is_url("https://example.com/a"));
        assert!(is_url("ftp://host/x"));
        assert!(!is_url("user/repo"));
        assert!(!is_url("://nohost"));
        assert!(is_github_url("https://github.com/user/repo"));
        assert!(is_github_url("github.com/user/repo"));
        assert!(is_github_url("https://github.com/user/repo.git"));
        assert!(!is_github_url("https://example.com/user/repo"));
    }
}
