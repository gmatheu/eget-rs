//! Download verification (SHA-256), ported from `verify.go`.

use crate::error::{hex, msg, Error, Result};
use crate::http::Client;

/// Verifies downloaded data (typically against a SHA-256 checksum).
pub trait Verifier {
    fn verify(&self, data: &[u8]) -> Result<()>;
}

/// Accepts anything (no verification).
pub struct NoVerifier;

impl Verifier for NoVerifier {
    fn verify(&self, _data: &[u8]) -> Result<()> {
        Ok(())
    }
}

/// Prints the SHA-256 of the data (the `--sha256` flag).
pub struct Sha256Printer;

impl Verifier for Sha256Printer {
    fn verify(&self, data: &[u8]) -> Result<()> {
        println!("{}", hex(&sha256(data)));
        Ok(())
    }
}

/// Verifies against a known SHA-256 hex digest (`--verify-sha256`).
pub struct Sha256Verifier {
    expected: Vec<u8>,
}

impl Sha256Verifier {
    pub fn new(expected_hex: &str) -> Result<Self> {
        let expected = extract_sha256(expected_hex).ok_or_else(|| {
            // Mirrors verify.go NewSha256Verifier (which reports the hex length).
            msg(format!(
                "sha256sum ({}) too small: {} bytes decoded",
                expected_hex,
                expected_hex.len()
            ))
        })?;
        Ok(Sha256Verifier { expected })
    }
}

impl Verifier for Sha256Verifier {
    fn verify(&self, data: &[u8]) -> Result<()> {
        let sum = sha256(data);
        if sum == self.expected {
            Ok(())
        } else {
            Err(Error::Sha256Mismatch {
                expected: self.expected.clone(),
                got: sum,
            })
        }
    }
}

/// Verifies against a checksum stored in a sibling `.sha256`/`.sha256sum` asset.
pub struct Sha256AssetVerifier {
    pub url: String,
    client: Client,
}

impl Sha256AssetVerifier {
    pub fn new(url: String, client: Client) -> Self {
        Sha256AssetVerifier { url, client }
    }
}

impl Verifier for Sha256AssetVerifier {
    fn verify(&self, data: &[u8]) -> Result<()> {
        let resp = self.client.get(&self.url)?;
        let body = resp.bytes()?;
        let text = String::from_utf8_lossy(&body).to_string();
        let decoded = extract_sha256(&text).unwrap_or_default();
        if decoded.len() < 32 {
            return Err(msg(format!(
                "sha256sum ({}) too small: {} bytes decoded",
                text,
                decoded.len()
            )));
        }
        let sum = sha256(data);
        let expected = decoded[..32].to_vec();
        if sum == expected {
            Ok(())
        } else {
            Err(Error::Sha256Mismatch { expected, got: sum })
        }
    }
}

/// Find a sibling checksum asset for `asset` (`.sha256sum` or `.sha256`).
pub fn checksum_asset(asset: &str, assets: &[String]) -> Option<String> {
    for a in assets {
        if *a == format!("{}.sha256sum", asset) || *a == format!("{}.sha256", asset) {
            return Some(a.clone());
        }
    }
    None
}

/// Pick the verifier: `--verify-sha256` > discovered sum asset > `--sha256` >
/// no-op. `client` is used to fetch a discovered sum asset.
pub fn pick_verifier(
    verify_flag: &str,
    sum_asset: Option<&str>,
    show_hash: bool,
    client: &Client,
) -> Result<Box<dyn Verifier>> {
    if !verify_flag.is_empty() {
        Ok(Box::new(Sha256Verifier::new(verify_flag)?))
    } else if let Some(u) = sum_asset {
        Ok(Box::new(Sha256AssetVerifier::new(
            u.to_string(),
            client.clone(),
        )))
    } else if show_hash {
        Ok(Box::new(Sha256Printer))
    } else {
        Ok(Box::new(NoVerifier))
    }
}

fn sha256(data: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().to_vec()
}

fn hexval(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Lenient hex decode: decodes pairs from the start, stopping at the first
/// non-hex byte (matches Go's `hex.DecodeString` partial-result behavior).
fn decode_hex(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < b.len() {
        match (hexval(b[i]), hexval(b[i + 1])) {
            (Some(h), Some(l)) => out.push((h << 4) | l),
            _ => break,
        }
        i += 2;
    }
    out
}

/// Find a SHA-256 digest (64 hex chars) in `s`, tolerating bare hashes,
/// coreutils `sha256sum` lines, and Windows CertUtil output.
fn extract_sha256(s: &str) -> Option<Vec<u8>> {
    for tok in s.split_whitespace() {
        let tok =
            tok.trim_matches(|c: char| c == ':' || c == '(' || c == ')' || c == '*' || c == ',');
        if tok.len() == 64 && tok.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(decode_hex(tok));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_verifier_accepts_and_rejects() {
        let good = hex(&sha256(b"abc"));
        let v = Sha256Verifier::new(&good).unwrap();
        assert!(v.verify(b"abc").is_ok());
        // robust to a wrapped digest line too
        let v2 = Sha256Verifier::new(&format!("{}  f\n", good)).unwrap();
        assert!(v2.verify(b"abc").is_ok());

        let wrong = hex(&sha256(b"abcd"));
        let v = Sha256Verifier::new(&wrong).unwrap();
        let err = v.verify(b"abc").unwrap_err();
        let s = err.to_string();
        assert!(s.contains("expected:"), "error text: {}", s);
        assert!(s.contains("got:"), "error text: {}", s);
    }

    #[test]
    fn extract_sha256_from_formats() {
        let want = sha256(b"abc");
        let hash = hex(&want);
        // bare hash
        assert_eq!(extract_sha256(&hash).unwrap(), want);
        // coreutils `sha256sum` line
        assert_eq!(
            extract_sha256(&format!("{}  file.txt\n", hash)).unwrap(),
            want
        );
        // Windows CertUtil output (real ripgrep .sha256 format)
        let cert = format!(
            "SHA256 hash of ripgrep.zip:\n{}\nCertUtil: -hashfile command completed successfully.\n",
            hash
        );
        assert_eq!(extract_sha256(&cert).unwrap(), want);
        // no digest -> none
        assert!(extract_sha256("garbage").is_none());
    }

    #[test]
    fn checksum_asset_finds_sibling() {
        let assets = vec![
            "https://x/a.tar.gz".to_string(),
            "https://x/a.tar.gz.sha256sum".to_string(),
        ];
        assert_eq!(
            checksum_asset("https://x/a.tar.gz", &assets).as_deref(),
            Some("https://x/a.tar.gz.sha256sum")
        );
        assert_eq!(checksum_asset("https://x/b.zip", &assets), None);
    }

    #[test]
    fn pick_verifier_precedence() {
        let client = Client::new(false).unwrap();
        let good = hex(&sha256(b"abc"));
        let wrong = hex(&sha256(b"abcd"));

        // --verify-sha256 beats a sum asset and --sha256: even with both set, the
        // static digest is used (a bogus sum URL is never fetched) and it verifies.
        let v = pick_verifier(&good, Some("/nonexistent/sum"), true, &client).unwrap();
        assert!(v.verify(b"abc").is_ok());

        // --verify-sha256 beats --sha256: a wrong digest errors instead of printing.
        let v = pick_verifier(&wrong, None, true, &client).unwrap();
        assert!(v.verify(b"abc").is_err());

        // No flags -> no-op succeeds.
        let v = pick_verifier("", None, false, &client).unwrap();
        assert!(v.verify(b"abc").is_ok());
    }
}
