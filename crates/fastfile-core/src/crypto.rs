//! Cryptographic building blocks. Every primitive comes from audited RustCrypto / dalek crates;
//! this module only wires them together.

use std::fmt;

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{AeadInOut, KeyInit};
use aes_gcm::aead::{Nonce, Tag};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::error::{Error, Result};

pub const KEY_LENGTH: usize = 32;
pub const TAG_LENGTH: usize = 16;
pub const SIGNATURE_LENGTH: usize = 64;

/// Fills a fixed-size array from the operating system's CSPRNG.
pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("the operating system RNG is unavailable");
    bytes
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

/// Incremental SHA-256, used to verify multi-gigabyte files without buffering them.
pub type Hasher = Sha256;

pub fn hkdf_sha256(ikm: &[u8], salt: &[u8], info: &[u8], output: &mut [u8]) {
    Hkdf::<Sha256>::new(Some(salt), ikm).expand(info, output).expect("HKDF output length is within limits");
}

/// A device's long-term Ed25519 identity. The secret never leaves the device;
/// peers pin its [`Fingerprint`].
pub struct Identity {
    signing_key: SigningKey,
}

impl Identity {
    pub fn generate() -> Self {
        Self::from_secret(&Zeroizing::new(random_bytes()))
    }

    pub fn from_secret(secret: &[u8; 32]) -> Self {
        Self { signing_key: SigningKey::from_bytes(secret) }
    }

    pub fn secret(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.signing_key.to_bytes())
    }

    pub fn public_key(&self) -> [u8; 32] {
        self.signing_key.verifying_key().to_bytes()
    }

    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint::of(&self.public_key())
    }

    pub fn sign(&self, message: &[u8]) -> [u8; SIGNATURE_LENGTH] {
        self.signing_key.sign(message).to_bytes()
    }
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never print the secret key, not even in debug logs.
        f.debug_struct("Identity").field("fingerprint", &self.fingerprint()).finish()
    }
}

/// Verifies an Ed25519 signature with strict (non-malleable) rules.
pub fn verify_signature(public_key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    VerifyingKey::from_bytes(public_key)
        .and_then(|key| key.verify_strict(message, &Signature::from_bytes(signature)))
        .is_ok()
}

/// SHA-256 of an identity public key, hex-encoded. The stable ID of a device.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(transparent)]
pub struct Fingerprint(String);

impl Fingerprint {
    pub fn of(public_key: &[u8; 32]) -> Self {
        Self(hex::encode(sha256(public_key)))
    }

    /// Parses a 64-character lowercase hex fingerprint.
    pub fn parse(text: &str) -> Option<Self> {
        let valid = text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        valid.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `3F9A 12C4 8B07 E1D2 55A0`: the first 80 bits, grouped for comparing on screen.
    pub fn short(&self) -> String {
        self.0[..20]
            .to_uppercase()
            .as_bytes()
            .chunks(4)
            .map(|group| std::str::from_utf8(group).expect("hex is ASCII"))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fingerprint({})", self.short())
    }
}

/// Six-digit short authentication string, e.g. `482 913`.
///
/// Derived from the shared secret and both identities, so a man-in-the-middle (who must run two
/// separate handshakes) ends up with different codes on each side.
pub fn derive_sas(key: [u8; 4]) -> String {
    let code = format!("{:06}", u32::from_be_bytes(key) % 1_000_000);
    format!("{} {}", &code[..3], &code[3..])
}

/// AES-256-GCM for one direction of a connection.
///
/// The 96-bit nonce is `0x00000000 || counter_u64`, never sent on the wire: a replayed,
/// dropped or reordered frame fails authentication. Each direction has its own key, so the
/// two counters never produce the same (key, nonce) pair.
pub(crate) struct DirectionalCipher {
    cipher: Aes256Gcm,
    counter: u64,
}

impl DirectionalCipher {
    pub(crate) fn new(key: &[u8; KEY_LENGTH]) -> Self {
        Self { cipher: Aes256Gcm::new(key.into()), counter: 0 }
    }

    fn next_nonce(&mut self) -> Result<Nonce<Aes256Gcm>> {
        let counter = self.counter;
        self.counter = counter.checked_add(1).ok_or_else(|| Error::violation("nonce counter exhausted"))?;
        let mut nonce = [0u8; 12];
        nonce[4..].copy_from_slice(&counter.to_be_bytes());
        Ok(nonce.into())
    }

    /// Encrypts `plaintext` in place and returns the authentication tag.
    pub(crate) fn seal_in_place(&mut self, plaintext: &mut [u8], associated_data: &[u8]) -> Result<[u8; TAG_LENGTH]> {
        let nonce = self.next_nonce()?;
        let tag = self
            .cipher
            .encrypt_inout_detached(&nonce, associated_data, plaintext.into())
            .map_err(|_| Error::violation("encryption failed"))?;
        Ok(tag.into())
    }

    /// Verifies and decrypts `buffer` (ciphertext || tag) in place, leaving the plaintext.
    pub(crate) fn open_in_place(&mut self, buffer: &mut Vec<u8>, associated_data: &[u8]) -> Result<()> {
        let nonce = self.next_nonce()?;
        let tag_start = buffer.len().checked_sub(TAG_LENGTH).ok_or(Error::DecryptionFailed)?;
        let tag = Tag::<Aes256Gcm>::try_from(&buffer[tag_start..]).map_err(|_| Error::DecryptionFailed)?;
        buffer.truncate(tag_start);
        self.cipher
            .decrypt_inout_detached(&nonce, associated_data, buffer.as_mut_slice().into(), &tag)
            .map_err(|_| Error::DecryptionFailed)
    }
}

impl fmt::Debug for DirectionalCipher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DirectionalCipher").field("counter", &self.counter).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprints_are_formatted_for_humans() {
        let fingerprint = Fingerprint::parse(&format!("3f9a12c48b07e1d255a0{}", "f".repeat(44))).unwrap();
        assert_eq!(fingerprint.short(), "3F9A 12C4 8B07 E1D2 55A0");
        assert!(Fingerprint::parse("XYZ").is_none());
        assert!(Fingerprint::parse(&"A".repeat(64)).is_none(), "uppercase is not canonical");
    }

    #[test]
    fn sas_is_six_grouped_digits() {
        assert_eq!(derive_sas([0, 0, 0, 42]), "000 042");
        assert_eq!(derive_sas([0xff; 4]), "967 295");
    }

    #[test]
    fn identity_round_trips_and_signs() {
        let identity = Identity::generate();
        let restored = Identity::from_secret(&identity.secret());
        assert_eq!(identity.public_key(), restored.public_key());
        let signature = identity.sign(b"hello");
        assert!(verify_signature(&identity.public_key(), b"hello", &signature));
        assert!(!verify_signature(&identity.public_key(), b"hellO", &signature));
    }

    #[test]
    fn cipher_detects_tampering_and_reordering() {
        let key = random_bytes();
        let (mut sealer, mut opener) = (DirectionalCipher::new(&key), DirectionalCipher::new(&key));
        let mut first = b"first".to_vec();
        let mut second = b"second".to_vec();
        let tag = sealer.seal_in_place(&mut first, b"aad").unwrap();
        first.extend_from_slice(&tag);
        let tag = sealer.seal_in_place(&mut second, b"aad").unwrap();
        second.extend_from_slice(&tag);

        // Out of order: the receiver expects counter 0 but gets the frame sealed with 1.
        assert!(matches!(opener.open_in_place(&mut second.clone(), b"aad"), Err(Error::DecryptionFailed)));

        let mut opener = DirectionalCipher::new(&key);
        let mut tampered = first.clone();
        tampered[0] ^= 1;
        assert!(opener.open_in_place(&mut tampered, b"aad").is_err());

        let mut opener = DirectionalCipher::new(&key);
        opener.open_in_place(&mut first, b"aad").unwrap();
        assert_eq!(first, b"first");
    }
}
