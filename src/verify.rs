//! Download verification (SHA-256 and minisign signatures), ported from
//! `verify.go`.

use std::path::Path;

use minisign_verify::{PublicKey, Signature};

use crate::config::expand_tilde;
use crate::error::{hex, msg, Error, Result};
use crate::http::Client;
use crate::target::is_url;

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
        verify_checksum(&String::from_utf8_lossy(&body), data)
    }
}

/// Check `data` against the first SHA-256 digest in a checksum file.
fn verify_checksum(text: &str, data: &[u8]) -> Result<()> {
    let decoded = extract_sha256(text).unwrap_or_default();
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

fn basename(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or(s)
}

/// Find a sibling minisign signature for `asset` (`<asset>.minisig`).
pub fn signature_asset(asset: &str, assets: &[String]) -> Option<String> {
    let sig = format!("{}.minisig", asset);
    assets.iter().find(|a| **a == sig).cloned()
}

/// The signature to check for `asset`: over the asset itself when it has one,
/// otherwise over its checksum file. The bool is `true` for the first case.
/// A pinned key with no signature to check is an error.
fn pick_signature(
    asset: &str,
    sum_asset: Option<&str>,
    assets: &[String],
) -> Result<(String, bool)> {
    match (
        signature_asset(asset, assets),
        sum_asset.and_then(|s| signature_asset(s, assets)),
    ) {
        (Some(s), _) => Ok((s, true)),
        (None, Some(s)) => Ok((s, false)),
        (None, None) => {
            let mut expected = format!("'{}.minisig'", basename(asset));
            if let Some(s) = sum_asset {
                expected = format!("{} or '{}.minisig'", expected, basename(s));
            }
            Err(msg(format!(
                "no signature found for '{}' (expected {}); refusing to install without a signature from the pinned key",
                basename(asset),
                expected
            )))
        }
    }
}

/// Read the public key named by `key`: a URL is fetched, an existing file is
/// read (after `~` expansion), anything else is the key itself.
fn key_text(key: &str, client: &Client) -> Result<String> {
    if is_url(key) {
        let resp = client.get(key)?;
        if !resp.status().is_success() {
            return Err(msg(format!(
                "could not read public key {}: {}",
                key,
                resp.status()
            )));
        }
        return Ok(String::from_utf8_lossy(&resp.bytes()?).to_string());
    }
    let path = expand_tilde(key)?;
    if Path::new(&path).is_file() {
        return std::fs::read_to_string(&path)
            .map_err(|e| msg(format!("could not read public key {}: {}", key, e)));
    }
    Ok(key.to_string())
}

/// Parse a minisign public key given as a `minisign.pub` file or as the bare
/// base64 key.
fn parse_public_key(text: &str) -> Result<PublicKey> {
    let text = text.trim();
    let key = if text.contains('\n') {
        PublicKey::decode(text)
    } else {
        PublicKey::from_base64(text)
    };
    key.map_err(|e| msg(format!("invalid minisign public key: {}", e)))
}

/// A verifier that must run before any file is written, with the name of the
/// signature it checks.
pub struct Signed {
    pub verifier: Box<dyn Verifier>,
    pub signature_name: String,
}

/// Build the verifier for a pinned public key. The minisign signature is
/// checked first; when it covers the checksum file, the asset is checked
/// against that signed file. `verifier_flag` and `show_hash` then select any
/// further check, as in [`pick_verifier`].
pub fn signed_verifier(
    key: &str,
    asset: &str,
    sum_asset: Option<&str>,
    assets: &[String],
    verify_flag: &str,
    show_hash: bool,
    client: &Client,
) -> Result<Signed> {
    let public_key = parse_public_key(&key_text(key, client)?)?;
    let (signature_url, signed_asset) = pick_signature(asset, sum_asset, assets)?;
    let signature = String::from_utf8_lossy(&client.get(&signature_url)?.bytes()?).to_string();
    let signature = Signature::decode(&signature).map_err(|e| {
        msg(format!(
            "{}: invalid signature file: {}",
            basename(&signature_url),
            e
        ))
    })?;
    // A signed checksum file is checked here, so the inner verifier must not
    // fetch and trust an unsigned copy of it.
    let inner_sum = if signed_asset { sum_asset } else { None };
    let inner = pick_verifier(verify_flag, inner_sum, show_hash, client)?;
    let checksum_text = if signed_asset {
        None
    } else {
        let url = signature_url
            .strip_suffix(".minisig")
            .unwrap_or(&signature_url);
        Some(String::from_utf8_lossy(&client.get(url)?.bytes()?).to_string())
    };
    Ok(Signed {
        verifier: Box::new(SignedVerifier {
            key: public_key,
            signature,
            signature_name: basename(&signature_url).to_string(),
            checksum_text,
            inner,
        }),
        signature_name: basename(&signature_url).to_string(),
    })
}

/// Checks a minisign signature with a pinned public key, then runs `inner`.
struct SignedVerifier {
    key: PublicKey,
    signature: Signature,
    signature_name: String,
    /// The signed checksum file, when the signature covers it instead of the
    /// asset.
    checksum_text: Option<String>,
    inner: Box<dyn Verifier>,
}

impl Verifier for SignedVerifier {
    fn verify(&self, data: &[u8]) -> Result<()> {
        // The file the signature covers: the asset, or its checksum file.
        let signed_name = self.signature_name.trim_end_matches(".minisig");
        let signed: &[u8] = match &self.checksum_text {
            Some(text) => text.as_bytes(),
            None => data,
        };
        self.key
            .verify(signed, &self.signature, true)
            .map_err(|e| {
                msg(format!(
                    "signature verification failed for '{}': {}",
                    signed_name, e
                ))
            })?;
        if let Some(text) = &self.checksum_text {
            verify_checksum(text, data).map_err(|e| msg(format!("{}: {}", signed_name, e)))?;
        }
        self.inner.verify(data)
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

    /// A key pair and the text of its public key, for `alg`.
    fn keypair(alg: minisign::KeyAlgorithm) -> (minisign::PublicKey, minisign::SecretKey, String) {
        let kp = minisign::KeyPair::generate_unencrypted_keypair(alg).unwrap();
        let text = kp.pk.to_box().unwrap().into_string();
        (kp.pk, kp.sk, text)
    }

    /// Sign `data` with `sk`.
    fn sign(sk: &minisign::SecretKey, data: &[u8]) -> String {
        minisign::sign(
            None,
            sk,
            data,
            Some("fixture"),
            Some("untrusted comment: fixture"),
        )
        .unwrap()
        .to_string()
    }

    fn checksum_text(data: &[u8]) -> String {
        format!("{}  asset.zip\n", hex(&sha256(data)))
    }

    fn signed(
        key_text: &str,
        signature: &str,
        signature_name: &str,
        checksum_text: Option<String>,
    ) -> SignedVerifier {
        SignedVerifier {
            key: parse_public_key(key_text).unwrap(),
            signature: Signature::decode(signature).unwrap(),
            signature_name: signature_name.to_string(),
            checksum_text,
            inner: Box::new(NoVerifier),
        }
    }

    #[test]
    fn signature_asset_finds_only_a_sibling() {
        let assets = vec![
            "https://x/tool.zip".to_string(),
            "https://x/tool.zip.minisig".to_string(),
            "https://x/other.zip.minisig".to_string(),
        ];
        assert_eq!(
            signature_asset("https://x/tool.zip", &assets).as_deref(),
            Some("https://x/tool.zip.minisig")
        );
        assert_eq!(signature_asset("https://x/missing.zip", &assets), None);
    }

    #[test]
    fn pick_signature_prefers_the_asset_and_requires_one() {
        let assets = vec![
            "https://x/tool.zip".to_string(),
            "https://x/tool.zip.sha256".to_string(),
            "https://x/tool.zip.sha256.minisig".to_string(),
        ];
        let asset = "https://x/tool.zip";
        let sum = Some("https://x/tool.zip.sha256");
        // Only the checksum file is signed.
        assert_eq!(
            pick_signature(asset, sum, &assets).unwrap(),
            ("https://x/tool.zip.sha256.minisig".to_string(), false)
        );
        // A signature over the asset itself wins.
        let with_asset = [
            assets.clone(),
            vec!["https://x/tool.zip.minisig".to_string()],
        ]
        .concat();
        assert_eq!(
            pick_signature(asset, sum, &with_asset).unwrap(),
            ("https://x/tool.zip.minisig".to_string(), true)
        );
        // No signature: an error that names both expected files.
        let err = pick_signature(asset, sum, &assets[..2])
            .unwrap_err()
            .to_string();
        assert!(err.contains("no signature found for 'tool.zip'"), "{}", err);
        assert!(
            err.contains("'tool.zip.minisig' or 'tool.zip.sha256.minisig'"),
            "{}",
            err
        );
        let err = pick_signature(asset, None, &assets[..1])
            .unwrap_err()
            .to_string();
        assert!(err.contains("expected 'tool.zip.minisig'"), "{}", err);
    }

    #[test]
    fn signed_checksum_file_is_accepted_and_covers_the_asset() {
        let data = b"the asset bytes";
        let (pk, sk, key_text) = keypair(minisign::KeyAlgorithm::Ed25519);
        let text = checksum_text(data);
        let signature = sign(&sk, text.as_bytes());
        let v = signed(
            &key_text,
            &signature,
            "asset.zip.sha256.minisig",
            Some(text.clone()),
        );
        assert!(v.verify(data).is_ok());
        assert_eq!(pk.keynum().len(), 8);

        // The same authentic checksum file rejects an asset that does not match.
        let v = signed(
            &key_text,
            &signature,
            "asset.zip.sha256.minisig",
            Some(text),
        );
        let err = v.verify(b"other bytes").unwrap_err().to_string();
        assert!(err.starts_with("asset.zip.sha256: "), "{}", err);
    }

    #[test]
    fn signed_checksum_file_rejects_another_key_and_edits() {
        let data = b"the asset bytes";
        let (_, sk, key_text) = keypair(minisign::KeyAlgorithm::Ed25519);
        let text = checksum_text(data);
        let signature = sign(&sk, text.as_bytes());
        let (_, other_sk, other_key) = keypair(minisign::KeyAlgorithm::Ed25519);

        // A signature from a different key.
        let v = signed(
            &other_key,
            &signature,
            "asset.zip.sha256.minisig",
            Some(text.clone()),
        );
        let err = v.verify(data).unwrap_err().to_string();
        assert!(
            err.contains("signature verification failed for 'asset.zip.sha256'"),
            "{}",
            err
        );
        // The pinned key did not sign this checksum file.
        let forged = sign(&other_sk, text.as_bytes());
        let v = signed(
            &key_text,
            &forged,
            "asset.zip.sha256.minisig",
            Some(text.clone()),
        );
        assert!(v.verify(data).is_err());
        // The signed checksum file was changed after signing.
        let v = signed(
            &key_text,
            &signature,
            "asset.zip.sha256.minisig",
            Some(checksum_text(b"replaced asset")),
        );
        let err = v.verify(b"replaced asset").unwrap_err().to_string();
        assert!(err.contains("signature verification failed"), "{}", err);
    }

    #[test]
    fn signed_asset_is_accepted() {
        let data = b"the asset bytes";
        // The other algorithm minisign can produce.
        let (_, sk, key_text) = keypair(minisign::KeyAlgorithm::default());
        let signature = sign(&sk, data);
        let v = signed(&key_text, &signature, "asset.zip.minisig", None);
        assert!(v.verify(data).is_ok());
        let v = signed(&key_text, &signature, "asset.zip.minisig", None);
        let err = v.verify(b"other bytes").unwrap_err().to_string();
        assert!(
            err.contains("signature verification failed for 'asset.zip'"),
            "{}",
            err
        );
    }

    #[test]
    fn public_key_accepts_a_file_and_a_bare_key() {
        let (_, _, key_text) = keypair(minisign::KeyAlgorithm::Ed25519);
        let bare = key_text.lines().nth(1).unwrap().to_string();
        assert!(parse_public_key(&key_text).is_ok());
        assert!(parse_public_key(&bare).is_ok());
        assert!(parse_public_key("  \n").is_err());
        assert!(parse_public_key("not a key").is_err());
    }
}
