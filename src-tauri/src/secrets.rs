//! Password server di Secret Service (GNOME Keyring / KWallet).
//! Library keyring memblokir, jadi selalu dijalankan di luar runtime async.
const SERVICE: &str = "tempest-ssh";

fn entry(id: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, id).map_err(|e| format!("Keyring: {e}"))
}
pub fn get(id: &str) -> Result<Option<String>, String> {
    match entry(id)?.get_password() {
        Ok(p) => Ok(Some(p)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("Keyring: {e}")),
    }
}
pub fn set(id: &str, value: &str) -> Result<(), String> {
    entry(id)?.set_password(value).map_err(|e| format!("Keyring: {e}"))
}
pub fn delete(id: &str) -> Result<(), String> {
    match entry(id)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Keyring: {e}")),
    }
}
