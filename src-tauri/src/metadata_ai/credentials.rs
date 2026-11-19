use super::Result;
use crate::library::{Library, source_key};
use serde::Deserialize;
use zeroize::Zeroizing;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProviderKey {
    Tavily,
    OpenRouter,
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
fn entry(library: &Library, provider: ProviderKey) -> Result<keyring::Entry> {
    let profile = source_key(&library.root().to_string_lossy());
    let account = match provider {
        ProviderKey::Tavily => "tavily",
        ProviderKey::OpenRouter => "openrouter",
    };
    keyring::Entry::new(&format!("com.virya.resonance.metadata.{profile}"), account)
        .map_err(|_| "Penyimpanan kredensial sistem tidak tersedia".into())
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(super) fn get(library: &Library, provider: ProviderKey) -> Result<Option<Zeroizing<String>>> {
    match entry(library, provider)?.get_password() {
        Ok(password) => Ok(Some(Zeroizing::new(password))),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err("API key tidak dapat dibaca dari penyimpanan kredensial sistem".into()),
    }
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(super) fn set(
    library: &Library,
    provider: ProviderKey,
    value: Option<Zeroizing<String>>,
) -> Result<()> {
    let entry = entry(library, provider)?;
    match value {
        Some(value) => {
            let value = value.trim();
            if !(10..=512).contains(&value.len())
                || value.bytes().any(|byte| !byte.is_ascii_graphic())
            {
                return Err("Format API key tidak valid".into());
            }
            entry.set_password(value)
        }
        None => match entry.delete_credential() {
            Err(keyring::Error::NoEntry) => Ok(()),
            outcome => outcome,
        },
    }
    .map_err(|_| "API key tidak dapat disimpan di penyimpanan kredensial sistem".into())
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub(super) fn get(_: &Library, _: ProviderKey) -> Result<Option<Zeroizing<String>>> {
    Err("Penyimpanan API key belum tersedia di platform ini".into())
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub(super) fn set(_: &Library, _: ProviderKey, _: Option<Zeroizing<String>>) -> Result<()> {
    Err("Penyimpanan API key belum tersedia di platform ini".into())
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    #[test]
    fn credential_manager_round_trip_is_profile_scoped() {
        let temp = tempfile::tempdir().unwrap();
        let library = Library::new(&temp.path().join("one")).unwrap();
        let other = Library::new(&temp.path().join("two")).unwrap();
        let key = "fake-metadata-key-used-only-in-tests";
        assert!(
            set(
                &library,
                ProviderKey::Tavily,
                Some(Zeroizing::new("too short".into()))
            )
            .is_err()
        );
        set(
            &library,
            ProviderKey::Tavily,
            Some(Zeroizing::new(key.into())),
        )
        .unwrap();
        let read = get(&library, ProviderKey::Tavily);
        let isolated = get(&other, ProviderKey::Tavily);
        let separate = get(&library, ProviderKey::OpenRouter);
        set(&library, ProviderKey::Tavily, None).unwrap();
        assert_eq!(read.unwrap().unwrap().as_str(), key);
        assert!(isolated.unwrap().is_none());
        assert!(separate.unwrap().is_none());
        assert!(get(&library, ProviderKey::Tavily).unwrap().is_none());
    }
}
