//! Local state of one installation: its identity key and its trusted devices.
//!
//! Stored as small JSON files, written atomically (temp file + rename), owner-only on Unix.
//! With a [`SecretVault`] (the desktop app passes the OS keychain) the identity's private key is
//! kept there instead, and an existing key file is migrated into it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::fs;
use zeroize::Zeroizing;

use crate::crypto::{Fingerprint, Identity};
use crate::error::{Error, Result};
use crate::handshake::PeerIdentity;
use crate::messages::DeviceType;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdentityFile {
    version: u32,
    public_key: String,
    /// Absent when the key lives in a [`SecretVault`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    private_key: Option<String>,
}

/// A safer place than a file for the identity's private key, such as the OS keychain.
///
/// Implementations are blocking; [`Home`] calls them off the async runtime.
pub trait SecretVault: Send + Sync + std::fmt::Debug {
    fn load(&self, account: &str) -> std::io::Result<Option<Zeroizing<Vec<u8>>>>;
    fn store(&self, account: &str, secret: &[u8]) -> std::io::Result<()>;
}

/// Where the identity's private key ended up.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum KeyLocation {
    /// `identity.json`, readable only by the user.
    File,
    /// The [`SecretVault`] (OS keychain).
    Vault,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustedDevice {
    pub alias: String,
    pub device_type: DeviceType,
    /// RFC 3339 timestamp (UTC).
    pub added_at: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct TrustFile {
    version: u32,
    devices: BTreeMap<String, TrustedDevice>,
}

#[derive(Debug, Clone)]
pub struct Home {
    directory: PathBuf,
    vault: Option<Arc<dyn SecretVault>>,
    /// Serialises read-modify-write of `trusted.json` (transfers can run concurrently).
    trust_lock: Arc<tokio::sync::Mutex<()>>,
}

impl Home {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self { directory: directory.into(), vault: None, trust_lock: Arc::default() }
    }

    /// Keeps the identity key in `vault` when it works, falling back to the file when it does not
    /// (e.g. Linux without a Secret Service).
    #[must_use]
    pub fn with_vault(mut self, vault: Arc<dyn SecretVault>) -> Self {
        self.vault = Some(vault);
        self
    }

    /// `$FASTFILE_HOME`, or `~/.fastfile`.
    pub fn default_location() -> Self {
        let directory = std::env::var_os("FASTFILE_HOME")
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|home| home.join(".fastfile")))
            .unwrap_or_else(|| PathBuf::from(".fastfile"));
        Self::new(directory)
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub async fn load_or_create_identity(&self) -> Result<Identity> {
        self.load_identity().await.map(|(identity, _)| identity)
    }

    /// Loads or creates the identity, and says where its private key is kept.
    pub async fn load_identity(&self) -> Result<(Identity, KeyLocation)> {
        let path = self.directory.join("identity.json");
        let Some(file) = read_json::<IdentityFile>(&path).await? else {
            let identity = Identity::generate();
            let location = self.save_identity(&identity).await?;
            return Ok((identity, location));
        };

        if let Some(private_key) = file.private_key {
            let secret = Zeroizing::new(private_key);
            let bytes = Zeroizing::new(hex::decode(secret.as_str()).map_err(|_| corrupted(&path))?);
            let identity = identity_from(&bytes, &file.public_key).ok_or_else(|| corrupted(&path))?;
            // A key from before the vault was available moves into it.
            let location = if self.vault.is_some() { self.save_identity(&identity).await? } else { KeyLocation::File };
            return Ok((identity, location));
        }

        let missing = || {
            Error::Io(std::io::Error::other(format!(
                "the identity key for {} is kept in the OS keychain, which could not be read",
                path.display()
            )))
        };
        let vault = self.vault.clone().ok_or_else(missing)?;
        let account = vault_account(&file.public_key);
        let secret = tokio::task::spawn_blocking(move || vault.load(&account))
            .await
            .map_err(std::io::Error::other)?
            .ok()
            .flatten()
            .ok_or_else(missing)?;
        let identity = identity_from(&secret, &file.public_key).ok_or_else(|| corrupted(&path))?;
        Ok((identity, KeyLocation::Vault))
    }

    /// Writes `identity.json`, with the private key only if the vault is missing or failing.
    async fn save_identity(&self, identity: &Identity) -> Result<KeyLocation> {
        let public_key = hex::encode(identity.public_key());
        let in_vault = match self.vault.clone() {
            Some(vault) => {
                let account = vault_account(&public_key);
                let secret = Zeroizing::new(identity.secret().to_vec());
                tokio::task::spawn_blocking(move || vault.store(&account, &secret))
                    .await
                    .is_ok_and(|stored| stored.is_ok())
            }
            None => false,
        };
        let private_key = (!in_vault).then(|| hex::encode(identity.secret().as_slice()));
        let file = IdentityFile { version: 1, public_key, private_key };
        self.write_json(&self.directory.join("identity.json"), &file).await?;
        Ok(if in_vault { KeyLocation::Vault } else { KeyLocation::File })
    }

    pub async fn trusted_devices(&self) -> Result<Vec<(Fingerprint, TrustedDevice)>> {
        Ok(self
            .read_trust()
            .await?
            .devices
            .into_iter()
            .filter_map(|(fingerprint, device)| Fingerprint::parse(&fingerprint).map(|fp| (fp, device)))
            .collect())
    }

    pub async fn is_trusted(&self, fingerprint: &Fingerprint) -> Result<bool> {
        Ok(self.read_trust().await?.devices.contains_key(fingerprint.as_str()))
    }

    pub async fn trust(&self, peer: &PeerIdentity) -> Result<()> {
        let _guard = self.trust_lock.lock().await;
        let mut file = self.read_trust().await?;
        file.devices.insert(
            peer.fingerprint.to_string(),
            TrustedDevice {
                alias: peer.device.alias.clone(),
                device_type: peer.device.device_type,
                added_at: now_rfc3339(),
            },
        );
        self.write_json(&self.directory.join("trusted.json"), &file).await
    }

    /// Removes the one trusted device whose fingerprint starts with `prefix`.
    pub async fn untrust(&self, prefix: &str) -> Result<bool> {
        let prefix = prefix.to_ascii_lowercase().replace(' ', "");
        let _guard = self.trust_lock.lock().await;
        let mut file = self.read_trust().await?;
        let matches: Vec<String> = file.devices.keys().filter(|fp| fp.starts_with(&prefix)).cloned().collect();
        let [only] = matches.as_slice() else { return Ok(false) };
        file.devices.remove(only);
        self.write_json(&self.directory.join("trusted.json"), &file).await?;
        Ok(true)
    }

    async fn read_trust(&self) -> Result<TrustFile> {
        Ok(read_json(&self.directory.join("trusted.json"))
            .await?
            .unwrap_or(TrustFile { version: 1, ..TrustFile::default() }))
    }

    async fn write_json<T: Serialize>(&self, path: &Path, value: &T) -> Result<()> {
        fs::create_dir_all(&self.directory).await?;
        // A unique temp name, so concurrent writers never rename each other's half-written file.
        let suffix: [u8; 4] = crate::crypto::random_bytes();
        let temp = path.with_extension(format!("json.{}.tmp", hex::encode(suffix)));
        let mut text = serde_json::to_string_pretty(value).expect("state always serializes");
        text.push('\n');
        // Owner-only from the moment it exists: it may hold the private key.
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&temp).await?;
        tokio::io::AsyncWriteExt::write_all(&mut file, text.as_bytes()).await?;
        file.sync_all().await?;
        drop(file);
        fs::rename(&temp, path).await?;
        Ok(())
    }
}

async fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>> {
    match fs::read(path).await {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|_| corrupted(path)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn corrupted(path: &Path) -> Error {
    Error::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{} is corrupted", path.display())))
}

fn identity_from(secret: &[u8], expected_public_key: &str) -> Option<Identity> {
    let bytes: &[u8; 32] = secret.try_into().ok()?;
    let identity = Identity::from_secret(bytes);
    (hex::encode(identity.public_key()) == expected_public_key).then_some(identity)
}

/// One keychain entry per identity, so several homes (e.g. test setups) do not collide.
fn vault_account(public_key: &str) -> String {
    format!("identity-{public_key}")
}

/// Current UTC time as RFC 3339, without pulling in a date library.
fn now_rfc3339() -> String {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Civil-from-days, Howard Hinnant's algorithm.
    let z = days.cast_signed() + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3_600, rest % 3_600 / 60, rest % 60)
}

/// `~/Downloads/FastFile`, also where `XDG_DOWNLOAD_DIR` is not set (headless Linux).
pub fn default_download_directory() -> PathBuf {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("Downloads"))
        .join("FastFile")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_look_like_rfc3339() {
        let now = now_rfc3339();
        assert_eq!(now.len(), 20);
        assert!(now.starts_with("20") && now.ends_with('Z'), "{now}");
    }

    #[tokio::test]
    async fn identity_is_created_once_and_reloaded() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path());
        let first = home.load_or_create_identity().await.unwrap();
        let second = home.load_or_create_identity().await.unwrap();
        assert_eq!(first.public_key(), second.public_key());
    }

    #[derive(Debug, Default)]
    struct MemoryVault {
        entries: std::sync::Mutex<BTreeMap<String, Vec<u8>>>,
        broken: bool,
    }

    impl SecretVault for MemoryVault {
        fn load(&self, account: &str) -> std::io::Result<Option<Zeroizing<Vec<u8>>>> {
            Ok(self.entries.lock().unwrap().get(account).cloned().map(Zeroizing::new))
        }
        fn store(&self, account: &str, secret: &[u8]) -> std::io::Result<()> {
            if self.broken {
                return Err(std::io::Error::other("no keychain here"));
            }
            self.entries.lock().unwrap().insert(account.into(), secret.to_vec());
            Ok(())
        }
    }

    async fn key_file(dir: &Path) -> IdentityFile {
        read_json(&dir.join("identity.json")).await.unwrap().unwrap()
    }

    #[tokio::test]
    async fn a_vault_keeps_the_key_out_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(MemoryVault::default());
        let home = Home::new(dir.path()).with_vault(vault.clone());
        let (first, location) = home.load_identity().await.unwrap();
        assert_eq!(location, KeyLocation::Vault);
        assert!(key_file(dir.path()).await.private_key.is_none());

        let (second, location) = home.load_identity().await.unwrap();
        assert_eq!((first.public_key(), location), (second.public_key(), KeyLocation::Vault));
    }

    #[tokio::test]
    async fn a_key_file_is_migrated_into_the_vault() {
        let dir = tempfile::tempdir().unwrap();
        let original = Home::new(dir.path()).load_or_create_identity().await.unwrap();
        assert!(key_file(dir.path()).await.private_key.is_some());

        let home = Home::new(dir.path()).with_vault(Arc::new(MemoryVault::default()));
        let (migrated, location) = home.load_identity().await.unwrap();
        assert_eq!((migrated.public_key(), location), (original.public_key(), KeyLocation::Vault));
        assert!(key_file(dir.path()).await.private_key.is_none());
    }

    #[tokio::test]
    async fn a_failing_vault_falls_back_to_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(MemoryVault { broken: true, ..MemoryVault::default() });
        let home = Home::new(dir.path()).with_vault(vault);
        let (_, location) = home.load_identity().await.unwrap();
        assert_eq!(location, KeyLocation::File);
        assert!(key_file(dir.path()).await.private_key.is_some());
    }
}
