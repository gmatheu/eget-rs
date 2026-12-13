//! Runs the asset detector over the asset names of real releases.
//!
//! The corpus is `tests/fixtures/detection_corpus.toml`. No network is used.
//! Run with `cargo test --test detection_corpus -- --nocapture` to see the
//! list of misses.

use eget_rs::detect::{new_system_detector, Detector};
use serde::Deserialize;

#[derive(Deserialize)]
struct Repository {
    name: String,
    tag: String,
    assets: Vec<String>,
}

#[derive(Deserialize)]
struct Corpus {
    repositories: Vec<Repository>,
}

/// The systems a release is checked for.
const SYSTEMS: [(&str, &str); 5] = [
    ("linux", "amd64"),
    ("linux", "arm64"),
    ("darwin", "amd64"),
    ("darwin", "arm64"),
    ("windows", "amd64"),
];

/// Does any asset name mention this operating system? A release without a
/// build for a system cannot resolve to one, and is not counted as a miss.
fn has_build_for_os(assets: &[String], os: &str) -> bool {
    let mentions = |words: &[&str]| {
        assets
            .iter()
            .any(|a| words.iter().any(|w| a.to_ascii_lowercase().contains(w)))
    };
    match os {
        "linux" => mentions(&["linux", "ubuntu"]),
        "darwin" => mentions(&["darwin", "macos", "osx"]),
        "windows" => mentions(&["windows", "win"]),
        _ => false,
    }
}

/// Does any asset name mention this architecture?
fn has_build_for_arch(assets: &[String], arch: &str) -> bool {
    let mentions = |words: &[&str]| {
        assets
            .iter()
            .any(|a| words.iter().any(|w| a.to_ascii_lowercase().contains(w)))
    };
    match arch {
        "amd64" => mentions(&["x86_64", "amd64", "x64"]),
        "arm64" => mentions(&["aarch64", "arm64"]),
        _ => false,
    }
}

fn basename(url: &str) -> &str {
    url.rsplit('/').next().unwrap_or(url)
}

/// One line per system and repository that does not resolve to one asset.
fn misses(corpus: &Corpus) -> (Vec<String>, usize, usize) {
    let mut lines = Vec::new();
    let mut hits = 0;
    let mut total = 0;
    for (os, arch) in SYSTEMS {
        let detector = new_system_detector(os, arch).expect("supported system");
        for repo in &corpus.repositories {
            // Skip releases that have no build for this system or architecture.
            if !has_build_for_os(&repo.assets, os) || !has_build_for_arch(&repo.assets, arch) {
                continue;
            }
            let urls: Vec<String> = repo
                .assets
                .iter()
                .map(|a| {
                    format!(
                        "https://github.com/{}/releases/download/{}/{}",
                        repo.name, repo.tag, a
                    )
                })
                .collect();
            let (direct, candidates, expl) = detector.detect(&urls);
            let explanation = expl.map(|e| e.to_string()).unwrap_or_default();
            // No asset matches the system, or the ones that do are for
            // another architecture: the release has no build for it.
            if explanation == "no candidates found"
                || explanation.ends_with("(unsure architecture)")
            {
                continue;
            }
            total += 1;
            if direct.is_some() {
                hits += 1;
                continue;
            }
            let names: Vec<&str> = candidates.iter().map(|c| basename(c)).collect();
            lines.push(format!(
                "  {} {}/{}: {} candidates: {}",
                repo.name,
                os,
                arch,
                names.len(),
                names.join(", ")
            ));
        }
    }
    (lines, hits, total)
}

/// The share of (repository, system) pairs that resolve to exactly one asset
/// stays at or above the recorded rate. A drop means the detector got worse.
#[test]
fn detection_rate_stays_above_the_recorded_rate() {
    let text = std::fs::read_to_string("tests/fixtures/detection_corpus.toml").unwrap();
    let corpus: Corpus = toml::from_str(&text).unwrap();
    assert!(
        corpus.repositories.len() >= 50,
        "the corpus has {} repositories, 50 are needed",
        corpus.repositories.len()
    );

    let (misses, hits, total) = misses(&corpus);
    let rate = hits * 100 / total;
    println!(
        "detection corpus: {} repositories, {} (repository, system) pairs with a build",
        corpus.repositories.len(),
        total
    );
    println!(
        "{} resolve to one asset, {} do not ({}%)",
        hits,
        total - hits,
        rate
    );
    if !misses.is_empty() {
        println!("misses:");
        for m in &misses {
            println!("{}", m);
        }
    }
    assert!(
        rate >= 72,
        "the detection rate is {}%, below the recorded 72%",
        rate
    );
}
