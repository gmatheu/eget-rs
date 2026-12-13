//! Asset selection by OS/arch, ported from `detect.go`.
//!
//! `detect` returns Go's `(direct, candidates, error)` triple: a direct match, or
//! a candidate list plus an explanatory error (whose text must match `detect.go`).

use std::sync::LazyLock;

use regex::Regex;

use crate::error::{msg, Error, Result};

/// Picks an asset from a list. Returns `(direct_match, candidates, explanation)`.
/// A direct match is `Some(url)` with empty candidates; otherwise `candidates`
/// holds the narrowed set and `explanation` describes why it was ambiguous.
pub trait Detector {
    fn detect(&self, assets: &[String]) -> (Option<String>, Vec<String>, Option<Error>);
}

fn basename(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or(s)
}

/// An OS matcher (regex + optional anti/priority patterns).
#[derive(Clone, Copy)]
pub struct Os {
    pub name: &'static str,
    regex: &'static Regex,
    anti: Option<&'static Regex>,
    priority: Option<&'static Regex>,
}

impl Os {
    /// Returns `(matches, is_priority)`.
    fn matches(&self, s: &str) -> (bool, bool) {
        if let Some(a) = self.anti {
            if a.is_match(s) {
                return (false, false);
            }
        }
        let m = self.regex.is_match(s);
        let p = self.priority.map(|p| p.is_match(s)).unwrap_or(false);
        (m, p)
    }
}

/// An architecture matcher.
#[derive(Clone, Copy)]
pub struct Arch {
    pub name: &'static str,
    regex: &'static Regex,
}

impl Arch {
    fn matches(&self, s: &str) -> bool {
        self.regex.is_match(s)
    }
}

static RE_OS_DARWIN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(darwin|mac.?(os)?|osx)").unwrap());
static RE_OS_WINDOWS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)([^r]win|windows)").unwrap());
static RE_OS_LINUX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(linux|ubuntu)").unwrap());
static RE_OS_LINUX_ANTI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(android)").unwrap());
static RE_OS_LINUX_PRI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\.appimage$").unwrap());
static RE_OS_NETBSD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(netbsd)").unwrap());
static RE_OS_FREEBSD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(freebsd)").unwrap());
static RE_OS_OPENBSD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(openbsd)").unwrap());
static RE_OS_ANDROID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(android)").unwrap());
static RE_OS_ILLUMOS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(illumos)").unwrap());
static RE_OS_SOLARIS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(solaris)").unwrap());
static RE_OS_PLAN9: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(plan9)").unwrap());

static RE_ARCH_AMD64: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(x64|amd64|x86(-|_)?64|linux64|win64)").unwrap());
static RE_ARCH_386: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(x32|amd32|x86(-|_)?32|i?386)").unwrap());
static RE_ARCH_ARM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(arm32|armv6|arm\b)").unwrap());
static RE_ARCH_ARM64: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(arm64|armv8|aarch64)").unwrap());
static RE_ARCH_RISCV64: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(riscv64)").unwrap());

fn os_matcher(name: &str) -> Option<Os> {
    Some(match name {
        "darwin" => Os {
            name: "darwin",
            regex: &RE_OS_DARWIN,
            anti: None,
            priority: None,
        },
        "windows" => Os {
            name: "windows",
            regex: &RE_OS_WINDOWS,
            anti: None,
            priority: None,
        },
        "linux" => Os {
            name: "linux",
            regex: &RE_OS_LINUX,
            anti: Some(&RE_OS_LINUX_ANTI),
            priority: Some(&RE_OS_LINUX_PRI),
        },
        "netbsd" => Os {
            name: "netbsd",
            regex: &RE_OS_NETBSD,
            anti: None,
            priority: None,
        },
        "freebsd" => Os {
            name: "freebsd",
            regex: &RE_OS_FREEBSD,
            anti: None,
            priority: None,
        },
        "openbsd" => Os {
            name: "openbsd",
            regex: &RE_OS_OPENBSD,
            anti: None,
            priority: None,
        },
        "android" => Os {
            name: "android",
            regex: &RE_OS_ANDROID,
            anti: None,
            priority: None,
        },
        "illumos" => Os {
            name: "illumos",
            regex: &RE_OS_ILLUMOS,
            anti: None,
            priority: None,
        },
        "solaris" => Os {
            name: "solaris",
            regex: &RE_OS_SOLARIS,
            anti: None,
            priority: None,
        },
        "plan9" => Os {
            name: "plan9",
            regex: &RE_OS_PLAN9,
            anti: None,
            priority: None,
        },
        _ => return None,
    })
}

fn arch_matcher(name: &str) -> Option<Arch> {
    Some(match name {
        "amd64" => Arch {
            name: "amd64",
            regex: &RE_ARCH_AMD64,
        },
        "386" => Arch {
            name: "386",
            regex: &RE_ARCH_386,
        },
        "arm" => Arch {
            name: "arm",
            regex: &RE_ARCH_ARM,
        },
        "arm64" => Arch {
            name: "arm64",
            regex: &RE_ARCH_ARM64,
        },
        "riscv64" => Arch {
            name: "riscv64",
            regex: &RE_ARCH_RISCV64,
        },
        _ => return None,
    })
}

/// Matches a particular OS/Arch system pair.
#[derive(Clone, Copy)]
pub struct SystemDetector {
    pub os: Os,
    pub arch: Arch,
}

/// Build a [`SystemDetector`] from Go OS/Arch names (e.g. `"linux"`, `"amd64"`).
pub fn new_system_detector(sos: &str, sarch: &str) -> Result<SystemDetector> {
    let os = os_matcher(sos).ok_or_else(|| msg(format!("unsupported target OS: {}", sos)))?;
    let arch =
        arch_matcher(sarch).ok_or_else(|| msg(format!("unsupported target arch: {}", sarch)))?;
    Ok(SystemDetector { os, arch })
}

impl Detector for SystemDetector {
    fn detect(&self, assets: &[String]) -> (Option<String>, Vec<String>, Option<Error>) {
        let mut priority: Vec<String> = Vec::new();
        let mut matches: Vec<String> = Vec::new();
        let mut candidates: Vec<String> = Vec::new();
        let mut all: Vec<String> = Vec::new();
        for a in assets {
            if !is_installable(a) {
                continue;
            }
            let (os_m, extra) = self.os.matches(a);
            let arch_m = self.arch.matches(a);
            // A priority file still has to be built for this architecture.
            if extra && arch_m {
                priority.push(a.clone());
            }
            if os_m && arch_m {
                matches.push(a.clone());
            }
            if os_m {
                candidates.push(a.clone());
            }
            all.push(a.clone());
        }
        if priority.len() == 1 {
            return (Some(priority[0].clone()), vec![], None);
        } else if priority.len() > 1 {
            return (
                None,
                priority,
                Some(msg(format!("{} priority matches found", matches.len()))),
            );
        } else if matches.len() == 1 {
            return (Some(matches[0].clone()), vec![], None);
        } else if matches.len() > 1 {
            let n = matches.len();
            return (None, matches, Some(msg(format!("{} matches found", n))));
        } else if candidates.len() == 1 {
            return (Some(candidates[0].clone()), vec![], None);
        } else if candidates.len() > 1 {
            let n = candidates.len();
            return (
                None,
                candidates,
                Some(msg(format!("{} candidates found (unsure architecture)", n))),
            );
        } else if all.len() == 1 {
            return (Some(all[0].clone()), vec![], None);
        }
        (None, all, Some(msg("no candidates found")))
    }
}

/// The host platform as a Go-style `os/arch` descriptor (e.g. `"linux/amd64"`),
/// the default when no `--system` is given.
pub fn host_system() -> String {
    format!(
        "{}/{}",
        go_os(std::env::consts::OS),
        go_arch(std::env::consts::ARCH)
    )
}

fn go_os(os: &str) -> &str {
    match os {
        "macos" => "darwin",
        other => other,
    }
}

fn go_arch(arch: &str) -> &str {
    match arch {
        "x86_64" => "amd64",
        "x86" => "386",
        "aarch64" => "arm64",
        other => other,
    }
}

/// False for files that accompany a release but are never the file to
/// install: checksums, signatures, attestations, and packages for a system
/// package manager, which `eget-rs` cannot extract.
fn is_installable(name: &str) -> bool {
    const NOT_INSTALLABLE: [&str; 19] = [
        ".sha256",
        ".sha256sum",
        ".sha512",
        ".sha",
        ".minisig",
        ".sig",
        ".asc",
        ".pem",
        ".b3",
        ".proof",
        ".json",
        ".deb",
        ".rpm",
        ".apk",
        ".msi",
        ".pkg",
        ".shasum",
        ".txt",
        ".bsdiff",
    ];
    let lower = name.to_ascii_lowercase();
    !NOT_INSTALLABLE.iter().any(|s| lower.ends_with(s))
}

/// Matches every asset; a single asset is a direct match.
pub struct AllDetector;

impl Detector for AllDetector {
    fn detect(&self, assets: &[String]) -> (Option<String>, Vec<String>, Option<Error>) {
        if assets.len() == 1 {
            return (Some(assets[0].clone()), vec![], None);
        }
        (
            None,
            assets.to_vec(),
            Some(msg(format!("{} matches found", assets.len()))),
        )
    }
}

/// Matches a named asset (`anti` collects everything *not* containing it).
pub struct SingleAssetDetector {
    pub asset: String,
    pub anti: bool,
}

impl Detector for SingleAssetDetector {
    fn detect(&self, assets: &[String]) -> (Option<String>, Vec<String>, Option<Error>) {
        let mut candidates: Vec<String> = Vec::new();
        for a in assets {
            let base = basename(a);
            if !self.anti && base == self.asset {
                return (Some(a.clone()), vec![], None);
            }
            if !self.anti && base.contains(&self.asset) {
                candidates.push(a.clone());
            }
            if self.anti && !base.contains(&self.asset) {
                candidates.push(a.clone());
            }
        }
        if candidates.len() == 1 {
            return (Some(candidates[0].clone()), vec![], None);
        } else if candidates.len() > 1 {
            let n = candidates.len();
            return (
                None,
                candidates,
                Some(msg(format!(
                    "{} candidates found for asset `{}`",
                    n, self.asset
                ))),
            );
        }
        (
            None,
            vec![],
            Some(msg(format!("asset `{}` not found", self.asset))),
        )
    }
}

/// Narrows assets through `SingleAssetDetector`s, then the system detector.
pub struct DetectorChain {
    pub detectors: Vec<Box<dyn Detector>>,
    pub system: Box<dyn Detector>,
}

impl Detector for DetectorChain {
    fn detect(&self, assets: &[String]) -> (Option<String>, Vec<String>, Option<Error>) {
        let mut assets = assets.to_vec();
        for d in &self.detectors {
            let (choice, candidates, err) = d.detect(&assets);
            if candidates.is_empty() && err.is_some() {
                return (None, vec![], err);
            } else if candidates.is_empty() {
                return (choice, vec![], None);
            } else {
                assets = candidates;
            }
        }
        let (choice, candidates, err) = self.system.detect(&assets);
        if candidates.is_empty() && err.is_some() {
            return (None, vec![], err);
        } else if candidates.is_empty() {
            return (choice, vec![], None);
        }
        let n = candidates.len();
        (
            None,
            candidates,
            Some(msg(format!("{} candidates found for asset chain", n))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assets() -> Vec<String> {
        [
            "fzf-0.44.0-linux_amd64.tar.gz",
            "fzf-0.44.0-darwin_amd64.tar.gz",
            "fzf-0.44.0-windows_amd64.zip",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    #[test]
    fn system_detector_linux_amd64() {
        let d = new_system_detector("linux", "amd64").unwrap();
        let (direct, cands, err) = d.detect(&assets());
        assert_eq!(direct.as_deref(), Some("fzf-0.44.0-linux_amd64.tar.gz"));
        assert!(cands.is_empty());
        assert!(err.is_none());
    }

    #[test]
    fn sidecar_files_are_not_candidates() {
        // Asset names of the k9s and minio/mc releases.
        let names = [
            "k9s_Linux_amd64.tar.gz",
            "k9s_Linux_amd64.tar.gz.sbom.json",
            "k9s_linux_amd64.apk",
            "k9s_linux_amd64.deb",
            "k9s_linux_amd64.rpm",
            "mc.linux-amd64.RELEASE.2025-08-13T08-35-41Z.shasum",
        ];
        let assets: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        let d = new_system_detector("linux", "amd64").unwrap();
        let (direct, cands, err) = d.detect(&assets);
        assert_eq!(direct.as_deref(), Some("k9s_Linux_amd64.tar.gz"));
        assert!(cands.is_empty());
        assert!(err.is_none());
    }

    #[test]
    fn win64_and_linux64_name_the_64_bit_x86_architecture() {
        // Asset names of the protobuf, neovim, and micro releases.
        let names = [
            "protoc-37.0-win32.zip",
            "protoc-37.0-win64.zip",
            "nvim-win64.msi",
            "nvim-win64.zip",
        ];
        let assets: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        let d = new_system_detector("windows", "amd64").unwrap();
        let (direct, _, _) = d.detect(&assets[..2]);
        assert_eq!(direct.as_deref(), Some("protoc-37.0-win64.zip"));
        let (direct, _, _) = d.detect(&assets[2..]);
        assert_eq!(direct.as_deref(), Some("nvim-win64.zip"));

        let names = ["micro-2.0.15-linux64.tar.gz", "micro-2.0.15-osx.tar.gz"];
        let assets: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        let d = new_system_detector("linux", "amd64").unwrap();
        let (direct, _, _) = d.detect(&assets);
        assert_eq!(direct.as_deref(), Some("micro-2.0.15-linux64.tar.gz"));
    }

    #[test]
    fn priority_file_must_match_the_architecture() {
        // Asset names of the neovim release.
        let names = ["nvim-linux-arm64.appimage", "nvim-linux-x86_64.appimage"];
        let assets: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        let d = new_system_detector("linux", "amd64").unwrap();
        let (direct, cands, err) = d.detect(&assets);
        assert_eq!(direct.as_deref(), Some("nvim-linux-x86_64.appimage"));
        assert!(cands.is_empty());
        assert!(err.is_none());
    }

    #[test]
    fn system_detector_darwin_amd64() {
        let d = new_system_detector("darwin", "amd64").unwrap();
        let (direct, _, _) = d.detect(&assets());
        assert_eq!(direct.as_deref(), Some("fzf-0.44.0-darwin_amd64.tar.gz"));
    }

    #[test]
    fn all_detector_lists_all() {
        let (direct, cands, err) = AllDetector.detect(&assets());
        assert!(direct.is_none());
        assert_eq!(cands.len(), 3);
        assert_eq!(err.unwrap().to_string(), "3 matches found");
    }

    #[test]
    fn single_asset_anti_excludes_darwin() {
        let d = SingleAssetDetector {
            asset: "darwin".into(),
            anti: true,
        };
        let (direct, cands, _) = d.detect(&assets());
        assert!(direct.is_none());
        assert_eq!(cands.len(), 2);
        assert!(cands.iter().all(|c| !c.contains("darwin")));
    }

    #[test]
    fn unsupported_os_and_arch() {
        assert!(new_system_detector("bogus", "amd64").is_err());
        assert!(new_system_detector("linux", "bogus").is_err());
    }

    #[test]
    fn host_system_uses_go_names() {
        assert_eq!(go_os("macos"), "darwin");
        assert_eq!(go_arch("x86_64"), "amd64");
        assert_eq!(go_arch("aarch64"), "arm64");
        assert_eq!(go_arch("x86"), "386");
        assert_eq!(
            host_system(),
            format!(
                "{}/{}",
                go_os(std::env::consts::OS),
                go_arch(std::env::consts::ARCH)
            )
        );
        let host = host_system();
        let (os, arch) = host.split_once('/').unwrap();
        new_system_detector(os, arch).expect("host system must be a supported target");
    }
}
