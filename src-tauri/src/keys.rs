//! Keychain: data umum key ada di keys.json, isi private key dan passphrase di keyring.
use crate::{askpass, secrets, store::write_private};
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, os::unix::fs::OpenOptionsExt, path::{Path, PathBuf}, process::{Command, Stdio}};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Key {
    pub id: String, pub name: String,
    /// Contoh: "RSA 2048".
    pub kind: String,
    pub fingerprint: String, pub public: String,
    pub encrypted: bool, pub generated: bool, pub created: u64,
    /// Certificate SSH (bukan rahasia). `cert_until` kosong berarti berlaku selamanya.
    pub certificate: String, pub cert_until: String,
}

pub fn secret_id(id: &str) -> String { format!("key:{id}") }
pub fn passphrase_id(id: &str) -> String { format!("key:{id}:passphrase") }

pub struct Keychain { path: PathBuf, keys: Vec<Key> }
impl Keychain {
    pub fn open(path: PathBuf) -> Result<Self, String> {
        let keys = match fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("{} rusak: {e}", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        Ok(Self { path, keys })
    }
    pub fn list(&self) -> &[Key] { &self.keys }
    pub fn check_new(&self, k: &Key) -> Result<(), String> {
        match self.keys.iter().find(|x| x.fingerprint == k.fingerprint) {
            Some(x) => Err(format!("Key ini sudah ada di Keychain dengan nama \"{}\"", x.name)), None => Ok(()),
        }
    }
    pub fn add(&mut self, k: Key) -> Result<(), String> { let mut n = self.keys.clone(); n.push(k); self.commit(n) }
    /// Dipakai impor: menimpa key dengan id yang sama, sisanya ditambahkan.
    pub fn put(&mut self, items: Vec<Key>) -> Result<(), String> {
        let mut n = self.keys.clone();
        for k in items { match n.iter_mut().find(|x| x.id == k.id) { Some(x) => *x = k, None => n.push(k) } }
        self.commit(n)
    }
    pub fn restore(&mut self, old: Vec<Key>) -> Result<(), String> { self.commit(old) }
    pub fn update(&mut self, id: &str, name: &str, cert: (String, String)) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() { return Err("Nama key wajib diisi".into()) }
        let mut n = self.keys.clone();
        let k = n.iter_mut().find(|k| k.id == id).ok_or("Key tidak ditemukan")?;
        k.name = name.into();
        (k.certificate, k.cert_until) = cert;
        self.commit(n)
    }
    pub fn remove(&mut self, id: &str) -> Result<(), String> { let n = self.keys.iter().filter(|k| k.id != id).cloned().collect(); self.commit(n) }
    fn commit(&mut self, n: Vec<Key>) -> Result<(), String> {
        write_private(&self.path, &serde_json::to_vec_pretty(&n).map_err(|e| e.to_string())?).map_err(|e| format!("Gagal menyimpan Keychain: {e}"))?;
        self.keys = n;
        Ok(())
    }
}

/// Merapikan key hasil tempel: CRLF, spasi di pinggir, atau baris yang menyatu jadi satu.
pub fn normalize(text: &str) -> Result<String, String> {
    let t = text.replace('\r', "");
    if t.contains("PuTTY-User-Key-File") { return Err("Ini format PuTTY (.ppk). Ubah dulu ke format OpenSSH lewat PuTTYgen, menu Conversions.".into()) }
    let bad = || -> String {
        if t.trim_start().starts_with("ssh-") || t.contains("BEGIN PUBLIC KEY") { "Ini public key. Yang dibutuhkan private key, diawali -----BEGIN … PRIVATE KEY-----".into() }
        else if t.contains("BEGIN CERTIFICATE") { "Ini sertifikat TLS, bukan key SSH. Cari bagian -----BEGIN … PRIVATE KEY-----".into() }
        else { "Isi key tidak lengkap. Salin dari -----BEGIN sampai baris -----END.".into() }
    };
    let start = t.find("-----BEGIN ").ok_or_else(bad)?;
    let label_end = t[start + 11..].find("-----").ok_or_else(bad)? + start + 11;
    let label = &t[start + 11..label_end];
    if !label.ends_with("PRIVATE KEY") { return Err(bad()) }
    let footer = format!("-----END {label}-----");
    let body = &t[label_end + 5..];
    let body = &body[..body.find(&footer).ok_or_else(bad)?];
    let lines: Vec<&str> = body.lines().map(str::trim).collect();
    // Key PEM lama yang dienkripsi punya header "Proc-Type:", susunan barisnya harus tetap.
    let inner = if body.contains("Proc-Type:") { lines.join("\n").trim().to_string() } else {
        let b: Vec<char> = body.chars().filter(|c| !c.is_whitespace()).collect();
        b.chunks(64).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("\n")
    };
    if inner.is_empty() { return Err(bad()) }
    Ok(format!("-----BEGIN {label}-----\n{inner}\n{footer}\n"))
}

pub fn write_temp(path: &Path, text: &str) -> Result<(), String> {
    let _ = fs::remove_file(path);
    fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| format!("Gagal menyiapkan key: {e}"))
}

pub fn remove_temp(key: &Path) { let _ = fs::remove_file(key); let _ = fs::remove_file(cert_path(key)); }

struct Temp(PathBuf);
impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_file(&self.0); } }

fn keygen(args: &[&str], file: &Path, exe: &Path, passphrase: &str) -> Result<String, String> {
    let o = Command::new("ssh-keygen").args(args).arg("-f").arg(file).env("LC_ALL", "C")
        .env("SSH_ASKPASS", exe).env("SSH_ASKPASS_REQUIRE", "force").env(askpass::ENV_ANSWER, passphrase)
        .stdin(Stdio::null()).output().map_err(|e| format!("ssh-keygen: {e}"))?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).trim().into()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().into()) }
}

/// Memeriksa key dan membaca public key serta sidik jarinya.
pub fn inspect(text: &str, passphrase: &str, dir: &Path, exe: &Path) -> Result<Key, String> {
    let f = Temp(dir.join(format!("chk-{}", uuid::Uuid::new_v4())));
    write_temp(&f.0, text)?;
    let read = |p: &str| keygen(&["-y"], &f.0, exe, p);
    let (public, encrypted) = match read("") {
        Ok(p) => (p, false),
        Err(e) if e.contains("passphrase") => {
            if passphrase.is_empty() { return Err("PASSPHRASE".into()) }
            (read(passphrase).map_err(|_| "Passphrase salah".to_string())?, true)
        }
        Err(_) => return Err("Isi key rusak atau formatnya tidak didukung. Coba salin ulang dari file aslinya.".into()),
    };
    let public = public.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    let p = Temp(f.0.with_extension("pub"));
    write_temp(&p.0, &format!("{public}\n"))?;
    // "2048 SHA256:abc no comment (RSA)"
    let info = keygen(&["-l"], &p.0, exe, "")?;
    let w: Vec<&str> = info.split_whitespace().collect();
    let (bits, fp, ty) = (w.first().unwrap_or(&""), w.get(1).unwrap_or(&""), w.last().unwrap_or(&"").trim_matches(['(', ')']));
    Ok(Key { kind: if ty == "ED25519" { ty.into() } else { format!("{ty} {bits}") }, fingerprint: fp.to_string(), public, encrypted, ..Default::default() })
}

/// Merapikan certificate hasil tempel jadi "jenis base64". Teks kosong berarti tanpa certificate.
pub fn normalize_cert(text: &str) -> Result<String, String> {
    if text.trim().is_empty() { return Ok(String::new()) }
    if text.contains("BEGIN CERTIFICATE") { return Err("Ini certificate TLS/SSL, bukan certificate SSH. Certificate SSH biasanya bernama …-cert.pub.".into()) }
    let w: Vec<&str> = text.split_whitespace().collect();
    let i = w.iter().position(|x| x.ends_with("-cert-v01@openssh.com")).ok_or("Ini bukan certificate SSH. Isinya harus diawali seperti ssh-ed25519-cert-v01@openssh.com. Kosongkan kalau tidak punya.")?;
    Ok(format!("{} {}", w[i], w.get(i + 1).ok_or("Isi certificate tidak lengkap")?))
}

/// Memastikan certificate cocok dengan key, lalu mengembalikan (certificate, berlaku sampai).
pub fn check_cert(text: &str, fingerprint: &str, dir: &Path, exe: &Path) -> Result<(String, String), String> {
    let cert = normalize_cert(text)?;
    if cert.is_empty() { return Ok(Default::default()) }
    let f = Temp(dir.join(format!("crt-{}", uuid::Uuid::new_v4())));
    write_temp(&f.0, &format!("{cert}\n"))?;
    let info = keygen(&["-L"], &f.0, exe, "").map_err(|_| "Isi certificate rusak. Coba salin ulang dari file aslinya.")?;
    let field = |name: &str| info.lines().find_map(|l| l.trim().strip_prefix(name)).unwrap_or("").trim();
    if field("Type:").contains("host certificate") { return Err("Ini certificate untuk server, bukan untuk login user".into()) }
    if field("Public key:").split_whitespace().last() != Some(fingerprint) { return Err("Certificate ini bukan pasangan dari private key tersebut".into()) }
    let until = field("Valid:").split_once(" to ").map_or("", |x| x.1);
    Ok((cert, until.into()))
}

#[derive(Debug, Default, Serialize)]
pub struct Dropped { pub name: String, pub key: String, pub certificate: String }

/// Membaca file yang dijatuhkan atau dipilih. Hanya private key dan certificate SSH yang diteruskan ke tampilan.
pub fn read_file(path: &Path) -> Result<Dropped, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let read = |p: &Path| -> Result<String, String> {
        let m = fs::metadata(p).map_err(|e| format!("{name}: {e}"))?;
        if !m.is_file() { return Err(format!("{name} bukan file")) }
        if m.len() > 64 * 1024 { return Err(format!("{name} terlalu besar untuk sebuah key")) }
        String::from_utf8(fs::read(p).map_err(|e| format!("{name}: {e}"))?).map_err(|_| format!("{name} bukan file key berformat teks"))
    };
    let text = read(path)?;
    if text.contains("-cert-v01@openssh.com") { return Ok(Dropped { certificate: normalize_cert(&text)?, name, ..Default::default() }) }
    let key = normalize(&text).map_err(|e| format!("{name}: {e}"))?;
    // OpenSSH menaruh certificate di sebelah key-nya dengan akhiran ini.
    let certificate = read(&cert_path(path)).ok().and_then(|t| normalize_cert(&t).ok()).unwrap_or_default();
    Ok(Dropped { name, key, certificate })
}

pub fn cert_path(key: &Path) -> PathBuf { let mut p = key.as_os_str().to_owned(); p.push("-cert.pub"); p.into() }

pub fn generate(dir: &Path, exe: &Path) -> Result<String, String> {
    let f = Temp(dir.join(format!("gen-{}", uuid::Uuid::new_v4())));
    let _p = Temp(f.0.with_extension("pub"));
    keygen(&["-q", "-t", "ed25519", "-N", "", "-C", "tempest-ssh"], &f.0, exe, "")?;
    fs::read_to_string(&f.0).map_err(|e| e.to_string())
}

pub fn forget(id: &str) -> Result<(), String> { secrets::delete(&secret_id(id))?; secrets::delete(&passphrase_id(id)) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repairs_pasted_text() {
        let good = format!("-----BEGIN RSA PRIVATE KEY-----\n{}\n{}\n-----END RSA PRIVATE KEY-----\n", "a".repeat(64), "b".repeat(10));
        assert_eq!(normalize(&good).unwrap(), good);
        assert_eq!(normalize(&good.replace('\n', "\r\n")).unwrap(), good);
        assert_eq!(normalize(&format!("  {}  ", good.trim().replace('\n', " "))).unwrap(), good, "baris menyatu");
        let old = "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-128-CBC,AB\n\nabc\n-----END RSA PRIVATE KEY-----\n";
        assert_eq!(normalize(old).unwrap(), old);
    }
    #[test]
    fn reads_certificates() {
        assert_eq!(normalize_cert("  \n").unwrap(), "");
        assert_eq!(normalize_cert("ssh-rsa-cert-v01@openssh.com AAAA user@laptop\n").unwrap(), "ssh-rsa-cert-v01@openssh.com AAAA");
        assert!(normalize_cert("-----BEGIN CERTIFICATE-----\na").unwrap_err().contains("TLS"));
        assert!(normalize_cert("ssh-rsa AAAA").is_err());
    }
    #[test]
    fn explains_wrong_input() {
        for (t, m) in [("ssh-rsa AAAA x", "public key"), ("PuTTY-User-Key-File-2: x", "PuTTY"), ("-----BEGIN CERTIFICATE-----\na\n-----END CERTIFICATE-----", "TLS"),
            ("-----BEGIN RSA PRIVATE KEY-----\nabc", "tidak lengkap"), ("", "tidak lengkap")] { assert!(normalize(t).unwrap_err().contains(m), "{t}") }
    }
}
