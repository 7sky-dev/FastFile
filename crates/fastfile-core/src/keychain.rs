//! The OS keychain (Windows Credential Manager, macOS Keychain, Secret Service on Linux) as the
//! home of the identity's private key.

use crate::home::SecretVault;
use zeroize::Zeroizing;

const SERVICE: &str = "dev.fastfile.app";

#[derive(Debug)]
pub struct Keychain;

impl Keychain {
    /// The default home (`~/.fastfile`) with its key in the keychain. The desktop app and the CLI
    /// both use it, so they are the same device with the same trusted list.
    pub fn default_home() -> crate::home::Home {
        crate::home::Home::default_location().with_vault(std::sync::Arc::new(Self))
    }
}

impl SecretVault for Keychain {
    fn load(&self, account: &str) -> std::io::Result<Option<Zeroizing<Vec<u8>>>> {
        match keyring::Entry::new(SERVICE, account).and_then(|entry| entry.get_secret()) {
            Ok(secret) => Ok(Some(Zeroizing::new(secret))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(std::io::Error::other(error)),
        }
    }

    fn store(&self, account: &str, secret: &[u8]) -> std::io::Result<()> {
        keyring::Entry::new(SERVICE, account).and_then(|entry| entry.set_secret(secret)).map_err(std::io::Error::other)
    }
}
