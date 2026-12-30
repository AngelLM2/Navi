//! The API keys: in the system's safe (Windows Credential Manager), never in the settings file.

use crate::provider::Provider;

const SERVICE: &str = "Navi";

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct SecretError(String);

impl From<keyring::Error> for SecretError {
    fn from(error: keyring::Error) -> Self {
        Self(error.to_string())
    }
}

/// The saved key, or the one in the provider's usual environment variable.
pub fn key_of(provider: Provider) -> Result<Option<String>, SecretError> {
    match entry(provider)?.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(from_environment(provider)),
        Err(error) => from_environment(provider).map(Some).ok_or_else(|| error.into()),
    }
}

/// Saves the key; an empty one removes what was saved.
pub fn save_key(provider: Provider, key: &str) -> Result<(), SecretError> {
    let key = key.trim();
    if !key.is_empty() {
        return Ok(entry(provider)?.set_password(key)?);
    }
    match entry(provider)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn entry(provider: Provider) -> Result<keyring::Entry, SecretError> {
    Ok(keyring::Entry::new(SERVICE, provider.id())?)
}

fn from_environment(provider: Provider) -> Option<String> {
    let key = std::env::var(provider.key_variable()?).ok()?;
    let key = key.trim();
    (!key.is_empty()).then(|| key.to_owned())
}
