//! Password server di Secret Service (GNOME Keyring / KWallet) atau Windows Credential Manager.
//! Library keyring memblokir, jadi selalu dijalankan di luar runtime async.
//!
//! Windows Credential Manager hanya menampung sekitar 2,5 KB per entri, padahal private key RSA 4096
//! lebih besar dari itu. Di Windows, isi private key (id `key:<id>`) disimpan sebagai file
//! terenkripsi DPAPI yang hanya bisa dibuka akun Windows yang sama.
const SERVICE: &str = "tempest-ssh";

/// Nama tempat penyimpanan untuk pesan ke user.
#[cfg(not(windows))]
pub const PLACE: &str = "keyring";
#[cfg(windows)]
pub const PLACE: &str = "penyimpanan rahasia Windows";

fn entry(id: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, id).map_err(|e| format!("Keyring: {e}"))
}
pub fn get(id: &str) -> Result<Option<String>, String> {
    #[cfg(windows)]
    if let Some(f) = sealed::file(id)? { return sealed::get(&f, id) }
    match entry(id)?.get_password() {
        Ok(p) => Ok(Some(p)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("Keyring: {e}")),
    }
}
pub fn set(id: &str, value: &str) -> Result<(), String> {
    #[cfg(windows)]
    if let Some(f) = sealed::file(id)? { return sealed::set(&f, id, value) }
    entry(id)?.set_password(value).map_err(|e| format!("Keyring: {e}"))
}
pub fn delete(id: &str) -> Result<(), String> {
    #[cfg(windows)]
    if let Some(f) = sealed::file(id)? { return sealed::delete(&f) }
    match entry(id)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Keyring: {e}")),
    }
}

#[cfg(windows)]
mod sealed {
    use crate::platform;
    use std::{fs, io::Write, path::{Path, PathBuf}};

    /// Lokasi file untuk isi private key, atau None kalau rahasia ini disimpan di Credential Manager.
    pub fn file(id: &str) -> Result<Option<PathBuf>, String> {
        let Some(name) = id.strip_prefix("key:").filter(|n| !n.ends_with(":passphrase")) else { return Ok(None) };
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { return Err(format!("Nama key tidak valid: {name}")) }
        let dir = dirs::data_local_dir().ok_or("Folder AppData tidak ditemukan")?.join("tempest-ssh").join("keys");
        Ok(Some(dir.join(format!("{name}.dpapi"))))
    }
    pub fn get(f: &Path, id: &str) -> Result<Option<String>, String> {
        let data = match fs::read(f) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", f.display())),
        };
        let plain = platform::unseal(&data, id).map_err(|e| format!("Gagal membuka key tersimpan: {e}"))?;
        String::from_utf8(plain).map(Some).map_err(|_| "Isi key tersimpan rusak".into())
    }
    pub fn set(f: &Path, id: &str, value: &str) -> Result<(), String> {
        let err = |e: std::io::Error| format!("Gagal menyimpan key: {e}");
        let data = platform::seal(value.as_bytes(), id).map_err(err)?;
        platform::private_dir(f.parent().unwrap()).map_err(err)?;
        let tmp = f.with_extension("tmp");
        let mut w = platform::create_private(&tmp, false).map_err(err)?;
        w.write_all(&data).and_then(|_| w.sync_all()).map_err(err)?;
        drop(w);
        fs::rename(&tmp, f).map_err(err)
    }
    pub fn delete(f: &Path) -> Result<(), String> {
        match fs::remove_file(f) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", f.display())),
            _ => Ok(()),
        }
    }
}
