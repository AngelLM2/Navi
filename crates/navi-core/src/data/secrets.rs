//! Keys and passwords: in the system's safe (Windows Credential Manager), never in the settings file.

use std::collections::BTreeMap;

use crate::ai::provider::Provider;

const SERVICE: &str = "Navi";
/// Windows keeps at most 2560 bytes in one entry, two for each letter; a sign-in may be longer.
const PIECE: usize = 1200;
const MOST_PIECES: usize = 64;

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
    match read(provider.id()) {
        Ok(Some(key)) => Ok(Some(key)),
        Ok(None) => Ok(from_environment(provider)),
        Err(error) => from_environment(provider).map(Some).ok_or(error),
    }
}

/// Saves the key; an empty one removes what was saved.
pub fn save_key(provider: Provider, key: &str) -> Result<(), SecretError> {
    write(provider.id(), key.trim())
}

/// The secrets of an MCP server: the values of its environment variables or headers.
pub fn server_values(server: &str) -> Result<BTreeMap<String, String>, SecretError> {
    let Some(text) = read_long(&format!("server:{server}"))? else { return Ok(BTreeMap::new()) };
    serde_json::from_str(&text).map_err(|error| SecretError(error.to_string()))
}

pub fn save_server_values(server: &str, values: &BTreeMap<String, String>) -> Result<(), SecretError> {
    let text = if values.is_empty() {
        String::new()
    } else {
        serde_json::to_string(values).map_err(|error| SecretError(error.to_string()))?
    };
    write_long(&format!("server:{server}"), &text)
}

/// The sign-in of an MCP server on the web.
pub(crate) fn sign_in(server: &str) -> Result<Option<String>, SecretError> {
    read_long(&format!("login:{server}"))
}

pub(crate) fn save_sign_in(server: &str, text: &str) -> Result<(), SecretError> {
    write_long(&format!("login:{server}"), text)
}

/// Nothing of the server stays.
pub fn forget_server(server: &str) -> Result<(), SecretError> {
    save_server_values(server, &BTreeMap::new())?;
    save_sign_in(server, "")
}

fn read(name: &str) -> Result<Option<String>, SecretError> {
    match keyring::Entry::new(SERVICE, name)?.get_password() {
        Ok(text) => Ok(Some(text)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// An empty text removes the entry.
fn write(name: &str, text: &str) -> Result<(), SecretError> {
    let entry = keyring::Entry::new(SERVICE, name)?;
    if !text.is_empty() {
        return Ok(entry.set_password(text)?);
    }
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Kept in pieces: `name#0`, `name#1`... The first says how many there are.
fn read_long(name: &str) -> Result<Option<String>, SecretError> {
    let Some(first) = read(&format!("{name}#0"))? else { return Ok(None) };
    let (count, start) = first.split_once(':').ok_or_else(|| broken(name))?;
    let count: usize = count.parse().map_err(|_| broken(name))?;
    let mut text = start.to_owned();
    for index in 1..count.min(MOST_PIECES) {
        text.push_str(&read(&format!("{name}#{index}"))?.ok_or_else(|| broken(name))?);
    }
    Ok(Some(text))
}

fn write_long(name: &str, text: &str) -> Result<(), SecretError> {
    let pieces = pieces(text);
    if pieces.len() > MOST_PIECES {
        return Err(SecretError("é grande demais para guardar".to_owned()));
    }
    // From the end, so a first piece always has all the others behind it.
    for index in (1..pieces.len()).rev() {
        write(&format!("{name}#{index}"), &pieces[index])?;
    }
    write(&format!("{name}#0"), &pieces.first().map_or(String::new(), |first| format!("{}:{first}", pieces.len())))?;
    for index in pieces.len().max(1)..MOST_PIECES {
        // What a longer one left behind.
        if read(&format!("{name}#{index}"))?.is_none() {
            break;
        }
        write(&format!("{name}#{index}"), "")?;
    }
    Ok(())
}

fn pieces(text: &str) -> Vec<String> {
    let letters: Vec<char> = text.chars().collect();
    letters.chunks(PIECE).map(|piece| piece.iter().collect()).collect()
}

fn broken(name: &str) -> SecretError {
    SecretError(format!("o que estava guardado em {name} está incompleto"))
}

/// The one a developer left for every program to use.
pub fn from_environment(provider: Provider) -> Option<String> {
    let key = std::env::var(provider.key_variable()?).ok()?;
    let key = key.trim();
    (!key.is_empty()).then(|| key.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_secret_is_cut_to_fit_and_comes_back_whole() {
        let text = "ção-".repeat(2000);
        let cut = pieces(&text);
        assert!(cut.iter().all(|piece| piece.encode_utf16().count() * 2 <= 2560 - 8));
        assert_eq!(cut.concat(), text);
        assert!(pieces("").is_empty());
    }
}
