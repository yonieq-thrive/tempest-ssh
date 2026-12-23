//! Daftar server, disimpan sebagai JSON tanpa password.
use serde::{Deserialize, Serialize};
use crate::platform;
use std::{fs, io::Write, path::{Path, PathBuf}};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Auth { #[default] Password, Key }

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub group: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: Auth,
    /// Key dari Keychain. Kalau kosong, yang dipakai key_path.
    pub key_id: String,
    /// Diisi dari Keychain saat konek, tidak ikut disimpan.
    #[serde(skip)]
    pub certificate: String,
    pub key_path: String,
    pub tags: Vec<String>,
    pub note: String,
    pub production: bool,
    pub favorite: bool,
    pub last_used: u64,
}

impl Server {
    /// Nilai yang diawali '-' bisa terbaca sebagai opsi oleh ssh, jadi ditolak.
    pub fn validate(&self) -> Result<(), String> {
        let bad = |s: &str| s.is_empty() || s.starts_with('-') || s.chars().any(|c| c.is_whitespace() || c.is_control());
        if self.name.trim().is_empty() { return Err("Nama server wajib diisi".into()) }
        if bad(&self.host) || self.host.contains(['@', '/', '%']) { return Err(format!("Host tidak valid: {}", self.host)) }
        if bad(&self.user) || self.user.contains('%') { return Err(format!("User tidak valid: {}", self.user)) }
        if self.port == 0 { return Err("Port tidak valid".into()) }
        if self.auth == Auth::Key && self.key_id.is_empty() && self.key_path.trim().is_empty() { return Err("Key belum dipilih".into()) }
        Ok(())
    }
}

pub struct Store { path: PathBuf, servers: Vec<Server> }

impl Store {
    pub fn open(path: PathBuf) -> Result<Self, String> {
        let servers = match fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("{} rusak: {e}", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        Ok(Self { path, servers })
    }
    pub fn list(&self) -> &[Server] { &self.servers }
    pub fn get(&self, id: &str) -> Option<Server> { self.servers.iter().find(|s| s.id == id).cloned() }

    pub fn put(&mut self, items: Vec<Server>) -> Result<(), String> {
        for s in &items { s.validate().map_err(|e| format!("{}: {e}", s.name))? }
        let mut next = self.servers.clone();
        for s in items {
            match next.iter_mut().find(|x| x.id == s.id) { Some(x) => *x = s, None => next.push(s) }
        }
        self.commit(next)
    }
    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let next = self.servers.iter().filter(|s| s.id != id).cloned().collect();
        self.commit(next)
    }
    /// `ids` memakai key ini; server lain yang tadinya memakai key ini kembali ke password.
    pub fn apply_key(&mut self, key: &str, ids: &[String]) -> Result<(), String> {
        let mut next = self.servers.clone();
        for s in &mut next {
            if ids.contains(&s.id) { s.auth = Auth::Key; s.key_id = key.into(); s.key_path.clear() }
            else if s.key_id == key { s.auth = Auth::Password; s.key_id.clear() }
        }
        self.commit(next)
    }
    fn commit(&mut self, next: Vec<Server>) -> Result<(), String> {
        write_private(&self.path, &serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?)
            .map_err(|e| format!("Gagal menyimpan daftar server: {e}"))?;
        self.servers = next;
        Ok(())
    }
}

/// Tulis ke file sementara lalu rename, supaya file lama tidak rusak kalau gagal di tengah.
pub(crate) fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    // Di Windows, folder profil bisa dibuka akun lain (misalnya software sandbox), jadi foldernya ikut dikunci.
    if let Some(d) = path.parent() { if cfg!(windows) { platform::private_dir(d)? } else { fs::create_dir_all(d)? } }
    replace_with(path, &path.with_extension("tmp"), data)
}
/// Isi folder tujuan tidak diubah izinnya, jadi aman dipakai untuk lokasi pilihan user.
pub(crate) fn replace_with(path: &Path, tmp: &Path, data: &[u8]) -> std::io::Result<()> {
    let done = (|| {
        let mut f = platform::create_private(tmp, false)?;
        f.write_all(data)?;
        f.sync_all()?;
        // Windows tidak bisa mengganti nama file yang masih terbuka.
        drop(f);
        fs::rename(tmp, path)
    })();
    if done.is_err() { let _ = fs::remove_file(tmp); }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saves_twice_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("tempest-store-{}", uuid::Uuid::new_v4()));
        let path = dir.join("servers.json");
        let s = Server { id: "a".into(), name: "A".into(), host: "10.0.0.5".into(), port: 22, user: "deploy".into(), ..Default::default() };
        let mut st = Store::open(path.clone()).unwrap();
        st.put(vec![s.clone()]).unwrap();
        // Simpan kedua menimpa file yang sudah ada.
        st.put(vec![Server { name: "B".into(), ..s }]).unwrap();
        assert_eq!(Store::open(path.clone()).unwrap().list()[0].name, "B");
        assert!(!path.with_extension("tmp").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
