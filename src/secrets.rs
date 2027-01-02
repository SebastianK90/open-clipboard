//! API keys live in the system credential store, never in config.json:
//! Windows Credential Manager, or the Secret Service on Linux (KWallet, GNOME Keyring).
use keyring_core::api::CredentialStoreApi;
use keyring_core::{Entry, Error};
#[cfg(windows)]
use windows_native_keyring_store::Store;
#[cfg(not(windows))]
use zbus_secret_service_keyring_store::Store;

const SERVICE: &str = "open-clipboard";

/// GIF providers whose API key can be stored: (key name, display name).
pub const GIF_PROVIDERS: [(&str, &str); 2] = [("giphy", "GIPHY"), ("klipy", "KLIPY")];

/// Runs a credential-store call on its own thread: the Secret Service may block on an
/// unlock prompt, and must not run inside the UI's tokio runtime.
async fn off_thread<T: Send + 'static>(f: impl FnOnce() -> Result<T, Error> + Send + 'static) -> Result<T, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f().map_err(|e| e.to_string()));
    });
    rx.await.unwrap_or_else(|_| Err("credential store thread died".into()))
}

fn entry(name: &str) -> Result<Entry, Error> {
    // A new store each time, so a Secret Service that starts later is found without a restart.
    Store::new()?.build(SERVICE, &format!("gif-{name}"), None)
}

/// Whether a key is stored (the key itself is never shown again).
pub async fn has_key(name: &'static str) -> Result<bool, String> {
    off_thread(move || match entry(name)?.get_password() {
        Ok(_) => Ok(true),
        Err(Error::NoEntry) => Ok(false),
        Err(e) => Err(e),
    })
    .await
}

/// Stores the key. Returns whether a key is stored afterwards.
pub async fn set_key(name: &'static str, key: String) -> Result<bool, String> {
    off_thread(move || entry(name)?.set_password(key.trim()).map(|()| true)).await
}

/// Removes the key from the credential store.
pub async fn delete_key(name: &'static str) -> Result<bool, String> {
    off_thread(move || match entry(name)?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(false),
        Err(e) => Err(e),
    })
    .await
}

/// The stored key, for the GIF search.
pub async fn get_key(name: &'static str) -> Result<Option<String>, String> {
    off_thread(move || match entry(name)?.get_password() {
        Ok(k) => Ok(Some(k)),
        Err(Error::NoEntry) => Ok(None),
        Err(e) => Err(e),
    })
    .await
}

/// GIF API keys of all providers that have one, `primary` first (for the failover).
pub async fn gif_keys(primary: &'static str) -> Result<Vec<(&'static str, String)>, String> {
    let mut order: Vec<&'static str> = GIF_PROVIDERS.iter().map(|p| p.0).collect();
    order.sort_by_key(|p| *p != primary);
    let mut keys = Vec::new();
    for p in order {
        match get_key(p).await {
            Ok(Some(k)) => keys.push((p, k)),
            Ok(None) => {}
            // Only the chosen provider's store error matters; a failing fallback is just left out.
            Err(e) if p == primary => return Err(e),
            Err(_) => {}
        }
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    /// Needs a running credential store, so it only runs on request: `cargo test -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn key_roundtrip() {
        assert_eq!(super::set_key("selftest", " abc123 ".into()).await, Ok(true));
        assert_eq!(super::get_key("selftest").await, Ok(Some("abc123".into())));
        assert_eq!(super::has_key("selftest").await, Ok(true));
        assert_eq!(super::delete_key("selftest").await, Ok(false));
        assert_eq!(super::has_key("selftest").await, Ok(false));
    }
}
