//! API keys live in the system credential store, never in config.json:
//! Windows Credential Manager, or the Secret Service on Linux (KWallet, GNOME Keyring).
use keyring::{Entry, Error};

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
    Entry::new(SERVICE, &format!("gif-{name}"))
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

/// Stores the key; an empty key deletes it.
pub async fn set_key(name: &'static str, key: String) -> Result<bool, String> {
    off_thread(move || {
        let e = entry(name)?;
        let key = key.trim();
        if key.is_empty() {
            match e.delete_credential() {
                Ok(()) | Err(Error::NoEntry) => Ok(false),
                Err(err) => Err(err),
            }
        } else {
            e.set_password(key).map(|()| true)
        }
    })
    .await
}

/// The stored key, for the GIF search later on.
#[allow(dead_code)]
pub async fn get_key(name: &'static str) -> Result<Option<String>, String> {
    off_thread(move || match entry(name)?.get_password() {
        Ok(k) => Ok(Some(k)),
        Err(Error::NoEntry) => Ok(None),
        Err(e) => Err(e),
    })
    .await
}
