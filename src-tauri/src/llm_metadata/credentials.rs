use super::Result;
use serde::Deserialize;
use std::path::Path;
use zeroize::Zeroizing;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProviderKey {
    OpenRouter,
    OpenAi,
    #[serde(skip_deserializing)]
    ChatGptVault,
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
fn entry(root: &Path, provider: ProviderKey) -> Result<keyring::Entry> {
    let profile = crate::profile::credential_namespace(root).map_err(crate::persistence::err)?;
    let account = match provider {
        ProviderKey::OpenRouter => "openrouter",
        ProviderKey::OpenAi => "openai",
        ProviderKey::ChatGptVault => "chatgpt-vault",
    };
    keyring::Entry::new(&format!("com.virya.resonance.metadata.{profile}"), account)
        .map_err(|_| "The system credential store is unavailable".into())
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(super) fn get(root: &Path, provider: ProviderKey) -> Result<Option<Zeroizing<String>>> {
    match entry(root, provider)?.get_password() {
        Ok(password) => Ok(Some(Zeroizing::new(password))),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err("Could not read the credential from the system credential store".into()),
    }
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(super) fn set(
    root: &Path,
    provider: ProviderKey,
    value: Option<Zeroizing<String>>,
) -> Result<()> {
    let entry = entry(root, provider)?;
    match value {
        Some(value) => {
            let value = value.trim();
            if !(10..=512).contains(&value.len())
                || value.bytes().any(|byte| !byte.is_ascii_graphic())
            {
                return Err("Invalid API key format".into());
            }
            entry.set_password(value)
        }
        None => match entry.delete_credential() {
            Err(keyring::Error::NoEntry) => Ok(()),
            outcome => outcome,
        },
    }
    .map_err(|_| "Could not save the credential to the system credential store".into())
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub(super) fn get(_: &Path, _: ProviderKey) -> Result<Option<Zeroizing<String>>> {
    Err("API key storage is unavailable on this platform".into())
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub(super) fn set(_: &Path, _: ProviderKey, _: Option<Zeroizing<String>>) -> Result<()> {
    Err("API key storage is unavailable on this platform".into())
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    #[test]
    fn credential_manager_round_trip_is_profile_scoped() {
        let temp = tempfile::tempdir().unwrap();
        let library = temp.path().join("one");
        let other = temp.path().join("two");
        let key = "fake-metadata-key-used-only-in-tests";
        assert!(
            set(
                &library,
                ProviderKey::OpenRouter,
                Some(Zeroizing::new("too short".into()))
            )
            .is_err()
        );
        set(
            &library,
            ProviderKey::OpenRouter,
            Some(Zeroizing::new(key.into())),
        )
        .unwrap();
        let read = get(&library, ProviderKey::OpenRouter);
        let isolated = get(&other, ProviderKey::OpenRouter);
        set(&library, ProviderKey::OpenRouter, None).unwrap();
        assert_eq!(read.unwrap().unwrap().as_str(), key);
        assert!(isolated.unwrap().is_none());
        assert!(get(&library, ProviderKey::OpenRouter).unwrap().is_none());
    }
}
