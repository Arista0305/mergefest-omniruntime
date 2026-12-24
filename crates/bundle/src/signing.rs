//! Ed25519 keys and signatures for OmniRuntime bundles.

use std::fmt;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::str::FromStr;

use ed25519_dalek::{Signature, Signer, VerifyingKey};
use rand_core::OsRng;
use serde::{Deserialize, Serialize};

use crate::{BundleError, Digest};

/// The name of the optional signature entry inside a signed bundle.
pub const SIGNATURE_PATH: &str = "omnirt-signature.json";

const SIGNATURE_DOMAIN: &[u8] = b"omnirt-bundle-signature-v1\0";
const SIGNATURE_ALGORITHM: &str = "ed25519";
const PUBLIC_KEY_PREFIX: &str = "ed25519:";
const SECRET_KEY_PREFIX: &str = "ed25519-secret:";

/// An Ed25519 private key used to sign bundles.
#[derive(Clone)]
pub struct SigningKey(ed25519_dalek::SigningKey);

impl fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SigningKey(<redacted>)")
    }
}

impl SigningKey {
    /// Generates a new Ed25519 signing key using the operating system's random number
    /// generator.
    pub fn generate() -> Self {
        Self(ed25519_dalek::SigningKey::generate(&mut OsRng))
    }

    /// Creates a signing key from 32 raw secret bytes.
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(ed25519_dalek::SigningKey::from_bytes(&bytes))
    }

    /// The public key that checks signatures made with this signing key.
    pub fn public_key(&self) -> PublicKey {
        PublicKey(self.0.verifying_key().to_bytes())
    }

    /// Encodes the secret key in `ed25519-secret:<64-hex>` format.
    pub fn to_key_string(&self) -> String {
        format!("{SECRET_KEY_PREFIX}{}", encode_hex(&self.0.to_bytes()))
    }

    /// Writes the secret key to `path`, refusing to overwrite an existing file.
    ///
    /// On Unix systems, the file is created with mode `0600` (owner read/write only).
    pub fn write_to_path(&self, path: impl AsRef<Path>) -> Result<(), BundleError> {
        let path = path.as_ref();
        let io = |source| BundleError::Io {
            path: path.to_path_buf(),
            source,
        };
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path).map_err(io)?;
        writeln!(file, "{}", self.to_key_string()).map_err(io)?;
        Ok(())
    }

    /// Reads a secret key from `path`.
    pub fn read_path(path: impl AsRef<Path>) -> Result<Self, BundleError> {
        let path = path.as_ref();
        let text = fs::read_to_string(path).map_err(|source| BundleError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        text.parse()
    }
}

impl FromStr for SigningKey {
    type Err = BundleError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let trimmed = text.trim();
        if trimmed.starts_with(PUBLIC_KEY_PREFIX) {
            return Err(BundleError::InvalidKey(
                "that is a public key, not a private signing key: pass your `.key` file instead"
                    .to_owned(),
            ));
        }
        let hex = trimmed.strip_prefix(SECRET_KEY_PREFIX).ok_or_else(|| {
            BundleError::InvalidKey(format!(
                "expected a private key starting with `{SECRET_KEY_PREFIX}`"
            ))
        })?;
        let bytes = decode_hex_array::<32>(hex).map_err(BundleError::InvalidKey)?;
        Ok(Self::from_bytes(bytes))
    }
}

/// An Ed25519 public key used to verify signed bundles.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PublicKey([u8; 32]);

impl PublicKey {
    /// Checks that `bytes` represent a valid Ed25519 public key.
    pub fn from_bytes(bytes: [u8; 32]) -> Result<Self, BundleError> {
        VerifyingKey::from_bytes(&bytes)
            .map_err(|e| BundleError::InvalidKey(format!("not a valid Ed25519 public key: {e}")))?;
        Ok(Self(bytes))
    }

    /// The raw 32-byte Ed25519 public key.
    pub fn to_bytes(&self) -> [u8; 32] {
        self.0
    }

    /// The 64-character lowercase hexadecimal encoding of the raw key bytes.
    pub fn to_hex(&self) -> String {
        encode_hex(&self.0)
    }

    /// Writes the public key to `path`, refusing to overwrite an existing file.
    pub fn write_to_path(&self, path: impl AsRef<Path>) -> Result<(), BundleError> {
        let path = path.as_ref();
        let io = |source| BundleError::Io {
            path: path.to_path_buf(),
            source,
        };
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(io)?;
        writeln!(file, "{self}").map_err(io)?;
        Ok(())
    }

    /// Reads a single public key from `path`.
    pub fn read_path(path: impl AsRef<Path>) -> Result<Self, BundleError> {
        let path = path.as_ref();
        let text = fs::read_to_string(path).map_err(|source| BundleError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        text.parse()
    }
}

impl fmt::Display for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{PUBLIC_KEY_PREFIX}{}", encode_hex(&self.0))
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl FromStr for PublicKey {
    type Err = BundleError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let trimmed = text.trim();
        if trimmed.starts_with(SECRET_KEY_PREFIX) {
            return Err(BundleError::InvalidKey(
                "that is a private key, not a public key: pass the `.pub` file or an `ed25519:...` public key instead"
                    .to_owned(),
            ));
        }
        let hex = trimmed.strip_prefix(PUBLIC_KEY_PREFIX).ok_or_else(|| {
            BundleError::InvalidKey(format!(
                "expected a public key starting with `{PUBLIC_KEY_PREFIX}`"
            ))
        })?;
        let bytes = decode_hex_array::<32>(hex).map_err(BundleError::InvalidKey)?;
        Self::from_bytes(bytes)
    }
}

/// Parses a `--trusted-key` value: either an inline `ed25519:...` public key or a path to a
/// `.pub` or trusted-keys file (one public key per line; blank lines and `#` comments are
/// ignored).
pub fn parse_trusted_keys(spec: &str) -> Result<Vec<PublicKey>, BundleError> {
    let trimmed = spec.trim();
    if trimmed.starts_with(PUBLIC_KEY_PREFIX) || trimmed.starts_with(SECRET_KEY_PREFIX) {
        return Ok(vec![trimmed.parse()?]);
    }
    let path = Path::new(spec);
    let text = fs::read_to_string(path).map_err(|source| BundleError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut keys = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let key: PublicKey = line.parse().map_err(|err| {
            BundleError::InvalidKey(format!("{}:{}: {err}", path.display(), idx + 1))
        })?;
        keys.push(key);
    }
    if keys.is_empty() {
        return Err(BundleError::InvalidKey(format!(
            "{} contains no public keys",
            path.display()
        )));
    }
    Ok(keys)
}

/// The JSON stored in `omnirt-signature.json`.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSignature {
    algorithm: String,
    public_key: String,
    signature: String,
}

/// A verified Ed25519 signature attached to a bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleSignature {
    public_key: PublicKey,
    signature: [u8; 64],
}

impl BundleSignature {
    /// The public key that produced this signature.
    pub fn public_key(&self) -> PublicKey {
        self.public_key
    }

    pub(crate) fn sign(digest: Digest, key: &SigningKey) -> Self {
        let message = signing_message(digest);
        let sig = key.0.sign(&message);
        Self {
            public_key: key.public_key(),
            signature: sig.to_bytes(),
        }
    }

    pub(crate) fn verify(&self, digest: Digest) -> Result<(), BundleError> {
        let verifying_key = VerifyingKey::from_bytes(&self.public_key.0).map_err(|e| {
            BundleError::InvalidSignature(format!("invalid signer public key: {e}"))
        })?;
        let signature = Signature::from_bytes(&self.signature);
        let message = signing_message(digest);
        verifying_key
            .verify_strict(&message, &signature)
            .map_err(|_| {
                BundleError::InvalidSignature(
                    "signature does not match the bundle contents".to_owned(),
                )
            })
    }

    pub(crate) fn to_json_bytes(&self) -> Vec<u8> {
        let raw = RawSignature {
            algorithm: SIGNATURE_ALGORITHM.to_owned(),
            public_key: encode_hex(&self.public_key.0),
            signature: encode_hex(&self.signature),
        };
        serde_json::to_vec(&raw).unwrap_or_default()
    }

    pub(crate) fn from_json_bytes(bytes: &[u8]) -> Result<Self, BundleError> {
        let raw: RawSignature = serde_json::from_slice(bytes).map_err(|e| {
            BundleError::InvalidSignature(format!("{SIGNATURE_PATH} can't be read: {e}"))
        })?;
        if raw.algorithm != SIGNATURE_ALGORITHM {
            return Err(BundleError::InvalidSignature(format!(
                "unsupported signature algorithm `{}` (expected `{SIGNATURE_ALGORITHM}`)",
                raw.algorithm
            )));
        }
        let pub_bytes = decode_hex_array::<32>(&raw.public_key)
            .map_err(|e| BundleError::InvalidSignature(format!("public_key: {e}")))?;
        let public_key = PublicKey::from_bytes(pub_bytes)
            .map_err(|e| BundleError::InvalidSignature(e.to_string()))?;
        let sig_bytes = decode_hex_array::<64>(&raw.signature)
            .map_err(|e| BundleError::InvalidSignature(format!("signature: {e}")))?;
        Ok(Self {
            public_key,
            signature: sig_bytes,
        })
    }
}

fn signing_message(digest: Digest) -> Vec<u8> {
    let mut msg = Vec::with_capacity(SIGNATURE_DOMAIN.len() + 32);
    msg.extend_from_slice(SIGNATURE_DOMAIN);
    msg.extend_from_slice(digest.as_bytes());
    msg
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex_array<const N: usize>(hex: &str) -> Result<[u8; N], String> {
    if hex.len() != N * 2 {
        return Err(format!(
            "expected {} lowercase hex characters, got {}",
            N * 2,
            hex.len()
        ));
    }
    let bytes = hex.as_bytes();
    let mut out = [0u8; N];
    for i in 0..N {
        let hi = decode_nibble(bytes[i * 2])?;
        let lo = decode_nibble(bytes[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Ok(out)
}

fn decode_nibble(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        _ => Err("must contain only lowercase hex digits (0-9, a-f)".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_round_trip_and_prefix_safety() {
        let sk = SigningKey::generate();
        let pk = sk.public_key();

        let sk_str = sk.to_key_string();
        let pk_str = pk.to_string();

        assert_eq!(sk_str.parse::<SigningKey>().unwrap().public_key(), pk);
        assert_eq!(pk_str.parse::<PublicKey>().unwrap(), pk);

        // Passing a secret key where a public key is expected is refused clearly.
        let err = sk_str.parse::<PublicKey>().unwrap_err();
        assert!(err.to_string().contains("private key"), "{err}");

        // Passing a public key where a secret key is expected is refused clearly.
        let err = pk_str.parse::<SigningKey>().unwrap_err();
        assert!(err.to_string().contains("public key"), "{err}");

        // Debug redacts secret key material.
        assert!(!format!("{sk:?}").contains(&sk_str));
    }

    #[test]
    fn key_files_never_overwrite_and_trusted_key_lists_ignore_comments() {
        let dir = tempfile::tempdir().unwrap();
        let sk1 = SigningKey::generate();
        let sk2 = SigningKey::generate();
        let key_path = dir.path().join("test.key");
        let pub_path = dir.path().join("test.key.pub");

        sk1.write_to_path(&key_path).unwrap();
        sk1.public_key().write_to_path(&pub_path).unwrap();
        assert!(sk1.write_to_path(&key_path).is_err(), "never overwrites");
        assert!(
            sk1.public_key().write_to_path(&pub_path).is_err(),
            "never overwrites"
        );
        assert_eq!(
            SigningKey::read_path(&key_path).unwrap().public_key(),
            sk1.public_key()
        );
        assert_eq!(PublicKey::read_path(&pub_path).unwrap(), sk1.public_key());

        let list_path = dir.path().join("trusted.txt");
        fs::write(
            &list_path,
            format!(
                "# Team keys\n\n{}\n  # second key\n{}\n",
                sk1.public_key(),
                sk2.public_key()
            ),
        )
        .unwrap();
        let parsed = parse_trusted_keys(list_path.to_str().unwrap()).unwrap();
        assert_eq!(parsed, vec![sk1.public_key(), sk2.public_key()]);
    }
}
