//! Ekspor dan impor semua data lewat satu file JSON.
//!
//! Dengan password ekspor, seluruh data (termasuk alamat server) disegel dengan
//! Argon2id + XChaCha20-Poly1305. Karena semuanya tersegel, host di dalam file tidak bisa
//! diubah orang lain untuk memancing password. Tanpa password, data rahasia tidak ikut.
use crate::{keys::{self, Key, Keychain}, secrets, store::{self, Auth, Server, Store}};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::{aead::{Aead, Generate, KeyInit, Payload}, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::{BTreeMap, HashMap, HashSet}, fs, path::{Path, PathBuf}, sync::Mutex};

const FORMAT: &str = "tempest-ssh-backup";
const VERSION: u32 = 1;
const MAX_FILE: u64 = 20 * 1024 * 1024;
pub const MIN_PASSWORD: usize = 10;
/// Teks error ini dikenali tampilan: password ditanyakan lagi, bukan dianggap file rusak.
const WRONG_PASSWORD: &str = "PASSWORD";

type R<T> = Result<T, String>;
pub type Lookup<'a> = &'a dyn Fn(&str) -> R<Option<String>>;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    format: String, version: u32,
    #[serde(default)] app: String,
    #[serde(default)] exported_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")] data: Option<Data>,
    #[serde(default, skip_serializing_if = "Option::is_none")] sealed: Option<Sealed>,
}
#[derive(Serialize, Deserialize)]
struct Sealed { kdf: String, memory: u32, iterations: u32, parallelism: u32, salt: String, cipher: String, nonce: String, data: String }

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Data { pub servers: Vec<Server>, pub keys: Vec<Key>, #[serde(default)] pub settings: Value, #[serde(default, skip_serializing_if = "Secrets::is_empty")] pub secrets: Secrets }
/// Dipetakan dengan id yang dipakai di dalam file.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Secrets { passwords: BTreeMap<String, String>, passphrases: BTreeMap<String, String>, keys: BTreeMap<String, KeySecret> }
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct KeySecret { private: String, passphrase: String }
impl Secrets { fn is_empty(&self) -> bool { self.passwords.is_empty() && self.passphrases.is_empty() && self.keys.is_empty() } }

fn passphrase_of(server: &str) -> String { format!("{server}:passphrase") }

// ---------- Ekspor ----------

#[derive(Serialize)]
pub struct Exported { path: String, servers: usize, keys: usize, warnings: Vec<String> }

pub fn collect(servers: Vec<Server>, keys: Vec<Key>, settings: Value, with_secrets: bool, get: Lookup) -> R<(Data, Vec<String>)> {
    let (mut s, mut warnings) = (Secrets::default(), vec![]);
    let files = servers.iter().filter(|s| s.auth == Auth::Key && s.key_id.is_empty()).count();
    if files > 0 { warnings.push(format!("{files} server memakai file .pem di luar Keychain. File .pem-nya tidak ikut, jadi salin sendiri atau masukkan dulu ke Keychain.")) }
    if with_secrets {
        for v in &servers {
            if let Some(p) = get(&v.id)? { s.passwords.insert(v.id.clone(), p); }
            if let Some(p) = get(&passphrase_of(&v.id))? { s.passphrases.insert(v.id.clone(), p); }
        }
        for k in &keys {
            let (text, pass) = (get(&keys::secret_id(&k.id))?, get(&keys::passphrase_id(&k.id))?.unwrap_or_default());
            match text {
                Some(private) if !k.encrypted || !pass.is_empty() => { s.keys.insert(k.id.clone(), KeySecret { private, passphrase: pass }); }
                _ => warnings.push(format!("Isi key \"{}\" tidak ditemukan lengkap di {}, jadi tidak ikut diekspor.", k.name, secrets::PLACE)),
            }
        }
    }
    Ok((Data { servers, keys, settings, secrets: s }, warnings))
}

fn derive(password: &str, salt: &[u8], memory: u32, iterations: u32, parallelism: u32) -> R<[u8; 32]> {
    let mut key = [0u8; 32];
    let p = Params::new(memory, iterations, parallelism, Some(32)).map_err(|e| format!("Pengaturan enkripsi tidak valid: {e}"))?;
    Argon2::new(Algorithm::Argon2id, Version::V0x13, p).hash_password_into(password.as_bytes(), salt, &mut key).map_err(|e| format!("Gagal membuat kunci enkripsi: {e}"))?;
    Ok(key)
}
fn aad(version: u32) -> String { format!("{FORMAT}:{version}") }

pub fn encode(data: Data, password: Option<&str>, now: u64) -> R<Vec<u8>> {
    let mut f = Envelope { format: FORMAT.into(), version: VERSION, app: env!("CARGO_PKG_VERSION").into(), exported_at: now, data: None, sealed: None };
    match password {
        None => {
            if !data.secrets.is_empty() { return Err("Data rahasia hanya boleh diekspor dengan password".into()) }
            f.data = Some(data);
        }
        Some(p) => {
            if p.chars().count() < MIN_PASSWORD { return Err(format!("Password ekspor minimal {MIN_PASSWORD} karakter")) }
            let (memory, iterations, parallelism) = (64 * 1024, 3, 1);
            let (salt, nonce) = (<[u8; 16]>::generate(), XNonce::generate());
            let key = derive(p, &salt, memory, iterations, parallelism)?;
            let plain = serde_json::to_vec(&data).map_err(|e| e.to_string())?;
            let sealed = XChaCha20Poly1305::new(&key.into()).encrypt(&nonce, Payload { msg: &plain, aad: aad(VERSION).as_bytes() }).map_err(|_| "Gagal mengenkripsi data")?;
            f.sealed = Some(Sealed { kdf: "argon2id".into(), memory, iterations, parallelism, salt: B64.encode(salt), cipher: "xchacha20-poly1305".into(), nonce: B64.encode(nonce), data: B64.encode(sealed) });
        }
    }
    serde_json::to_vec_pretty(&f).map_err(|e| e.to_string())
}

pub fn export(path: &str, data: Data, warnings: Vec<String>, password: Option<&str>, now: u64) -> R<Exported> {
    let mut p = PathBuf::from(path);
    if p.extension().is_none() {
        // Dialog simpan sudah menanyakan soal timpa, tapi untuk nama tanpa akhiran ini.
        p.set_extension("json");
        if p.exists() { return Err(format!("{} sudah ada. Pilih nama lain.", p.display())) }
    }
    let (servers, keys) = (data.servers.len(), if password.is_some() { data.secrets.keys.len() } else { 0 });
    let bytes = encode(data, password, now)?;
    let tmp = p.with_file_name(format!(".tempest-{}.tmp", uuid::Uuid::new_v4()));
    store::replace_with(&p, &tmp, &bytes).map_err(|e| format!("Gagal menulis {}: {e}", p.display()))?;
    Ok(Exported { path: p.display().to_string(), servers, keys, warnings })
}

// ---------- Membaca file ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info { encrypted: bool, app: String, exported_at: u64 }

pub fn read(path: &Path) -> R<Vec<u8>> {
    let m = fs::metadata(path).map_err(|e| format!("File tidak bisa dibuka: {e}"))?;
    if !m.is_file() { return Err("Yang dipilih bukan file.".into()) }
    if m.len() > MAX_FILE { return Err("File ini terlalu besar untuk hasil ekspor Tempest SSH.".into()) }
    fs::read(path).map_err(|e| format!("File tidak bisa dibaca: {e}"))
}
fn envelope(bytes: &[u8]) -> R<Envelope> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| if e.is_eof() { "File ini terpotong. Coba salin atau unduh ulang.".to_string() } else { "Isi file ini bukan JSON.".to_string() })?;
    if v.get("format").and_then(Value::as_str) != Some(FORMAT) { return Err("Ini file JSON, tapi bukan hasil ekspor Tempest SSH.".into()) }
    match v.get("version").and_then(Value::as_u64) {
        Some(n) if n == VERSION as u64 => {}
        Some(n) if n > VERSION as u64 => return Err("File ini dibuat oleh Tempest SSH yang lebih baru. Perbarui dulu aplikasi di komputer ini.".into()),
        _ => return Err("Versi format file ini tidak dikenal.".into()),
    }
    let f: Envelope = serde_json::from_value(v).map_err(|e| format!("Susunan data di file ini tidak cocok: {e}"))?;
    if f.data.is_some() == f.sealed.is_some() { return Err("File ini tidak lengkap: bagian datanya tidak ada.".into()) }
    Ok(f)
}
pub fn info(bytes: &[u8]) -> R<Info> { envelope(bytes).map(|f| Info { encrypted: f.sealed.is_some(), app: f.app, exported_at: f.exported_at }) }

pub fn decode(bytes: &[u8], password: &str) -> R<Data> {
    let f = envelope(bytes)?;
    let Some(s) = f.sealed else {
        let mut d = f.data.ok_or("File ini tidak lengkap")?;
        // File terbuka bisa diedit siapa saja, jadi rahasia di dalamnya tidak dipercaya.
        d.secrets = Default::default();
        return Ok(d);
    };
    if s.kdf != "argon2id" || s.cipher != "xchacha20-poly1305" { return Err("Jenis enkripsi file ini tidak didukung.".into()) }
    // Batas atas mencegah file jahat menghabiskan memori.
    if s.memory > 256 * 1024 || s.iterations > 10 || s.parallelism > 4 { return Err("Pengaturan enkripsi file ini tidak wajar.".into()) }
    let raw = |t: &str| B64.decode(t).map_err(|_| "Bagian terenkripsi file ini rusak.".to_string());
    let (salt, nonce, body) = (raw(&s.salt)?, raw(&s.nonce)?, raw(&s.data)?);
    let nonce: [u8; 24] = nonce.try_into().map_err(|_| "Bagian terenkripsi file ini rusak.")?;
    if password.is_empty() { return Err(WRONG_PASSWORD.into()) }
    let key = derive(password, &salt, s.memory, s.iterations, s.parallelism)?;
    let plain = XChaCha20Poly1305::new(&key.into()).decrypt(&nonce.into(), Payload { msg: &body, aad: aad(f.version).as_bytes() }).map_err(|_| WRONG_PASSWORD)?;
    serde_json::from_slice(&plain).map_err(|e| format!("Susunan data di file ini tidak cocok: {e}"))
}

// ---------- Membandingkan dengan data yang sudah ada ----------

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status { New, Same, Conflict }
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Diff { field: &'static str, old: String, new: String }
struct Item<T> { source: String, status: Status, value: T, old_name: String, diffs: Vec<Diff>, secrets: Vec<(String, Option<String>)> }
pub struct Plan { servers: Vec<Item<Server>>, keys: Vec<Item<Key>>, settings: Value, warnings: Vec<String> }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewItem { id: String, status: Status, name: String, detail: String, group: String, production: bool, old_name: String, diffs: Vec<Diff> }
#[derive(Serialize)]
pub struct Preview { servers: Vec<PreviewItem>, keys: Vec<PreviewItem>, settings: Value, warnings: Vec<String> }

impl Plan {
    pub fn preview(&self) -> Preview {
        Preview {
            servers: self.servers.iter().map(|i| PreviewItem {
                id: i.source.clone(), status: i.status, name: i.value.name.clone(), detail: format!("{}@{}:{}", i.value.user, i.value.host, i.value.port),
                group: i.value.group.clone(), production: i.value.production, old_name: i.old_name.clone(), diffs: i.diffs.clone() }).collect(),
            keys: self.keys.iter().map(|i| PreviewItem {
                id: i.source.clone(), status: i.status, name: i.value.name.clone(), detail: format!("{} · {}", i.value.kind, i.value.fingerprint),
                group: String::new(), production: false, old_name: i.old_name.clone(), diffs: i.diffs.clone() }).collect(),
            settings: self.settings.clone(), warnings: self.warnings.clone(),
        }
    }
}

struct Diffs(Vec<Diff>);
impl Diffs {
    fn text(&mut self, field: &'static str, old: &str, new: &str) { if old != new { self.0.push(Diff { field, old: old.into(), new: new.into() }) } }
    /// Nilai rahasia tidak pernah dikirim ke tampilan, cukup diberi tahu bahwa isinya beda.
    fn secret(&mut self, field: &'static str, old: Option<&str>, new: Option<&str>) {
        if new.is_some() && old != new { self.0.push(Diff { field, old: if old.is_some() { "tersimpan" } else { "belum ada" }.into(), new: "beda, dari file".into() }) }
    }
}

/// Id dari file dipakai lagi kalau aman, supaya impor berikutnya mudah dicocokkan.
fn fresh_id(id: &str, used: &mut HashSet<String>) -> String {
    let id = match uuid::Uuid::parse_str(id) { Ok(u) if !used.contains(&u.to_string()) => u, _ => uuid::Uuid::new_v4() }.to_string();
    used.insert(id.clone());
    id
}

/// `inspect` memeriksa private key sungguhan; `cert` memastikan certificate pasangan key-nya.
pub fn plan(data: Data, servers: &[Server], keychain: &[Key], get: Lookup,
    inspect: &dyn Fn(&str, &str) -> R<Key>, cert: &dyn Fn(&str, &str) -> R<(String, String)>) -> R<Plan> {
    let mut warnings = vec![];
    let sec = &data.secrets;
    for (what, ids) in [("server", data.servers.iter().map(|s| &s.id).collect::<Vec<_>>()), ("key", data.keys.iter().map(|k| &k.id).collect())] {
        if ids.iter().any(|i| i.is_empty()) || ids.iter().collect::<HashSet<_>>().len() != ids.len() { return Err(format!("Data {what} di file ini rusak: id kosong atau ganda.")) }
    }

    let mut used: HashSet<String> = servers.iter().map(|s| s.id.clone()).chain(keychain.iter().map(|k| k.id.clone())).collect();
    let (mut key_ids, mut by_print) = (HashMap::<String, String>::new(), HashMap::<String, String>::new());
    let mut keys = vec![];
    for k in &data.keys {
        let fail = |e: String| format!("Key \"{}\" di file ini bermasalah: {}", k.name, if e == "PASSPHRASE" { "passphrase-nya tidak ada.".into() } else { e });
        let (mut v, mut secret) = (k.clone(), None);
        if let Some(s) = sec.keys.get(&k.id) {
            let text = keys::normalize(&s.private).map_err(fail)?;
            let real = inspect(&text, &s.passphrase).map_err(fail)?;
            v = Key { name: k.name.clone(), created: k.created, generated: k.generated, certificate: k.certificate.clone(), ..real };
            secret = Some((text, v.encrypted.then(|| s.passphrase.clone())));
        }
        if let Some(id) = by_print.get(&v.fingerprint) { key_ids.insert(k.id.clone(), id.clone()); continue }
        let local = keychain.iter().find(|x| x.fingerprint == v.fingerprint);
        if local.is_none() && secret.is_none() { continue }
        v.name = v.name.trim().to_string();
        if v.name.is_empty() { return Err("Ada key tanpa nama di file ini.".into()) }
        (v.certificate, v.cert_until) = cert(&v.certificate, &v.fingerprint).map_err(fail)?;
        v.id = match local { Some(l) => l.id.clone(), None => fresh_id(&k.id, &mut used) };
        key_ids.insert(k.id.clone(), v.id.clone());
        by_print.insert(v.fingerprint.clone(), v.id.clone());
        let mut d = Diffs(vec![]);
        if let Some(l) = local {
            d.text("Nama", &l.name, &v.name);
            if l.certificate != v.certificate { let t = |c: &str| if c.is_empty() { "tidak ada" } else { "ada" }; d.0.push(Diff { field: "Certificate", old: t(&l.certificate).into(), new: if v.certificate.is_empty() { "tidak ada" } else { "beda, dari file" }.into() }) }
            if secret.is_none() { (v.kind, v.public, v.encrypted) = (l.kind.clone(), l.public.clone(), l.encrypted) }
            else if l.encrypted != v.encrypted { let t = |e: bool| if e { "ada" } else { "tidak ada" }; d.text("Passphrase", t(l.encrypted), t(v.encrypted)) }
            (v.created, v.generated) = (l.created, l.generated);
        }
        let secrets = secret.map_or(vec![], |(text, pass)| vec![(keys::secret_id(&v.id), Some(text)), (keys::passphrase_id(&v.id), pass)]);
        keys.push(Item { source: k.id.clone(), status: status(local.is_some(), &d), old_name: local.map_or(String::new(), |l| l.name.clone()), diffs: d.0, value: v, secrets });
    }

    // Server yang sama = host, port, dan user sama. Satu server lokal hanya boleh berpasangan sekali.
    let same = |a: &Server, b: &Server| a.host.eq_ignore_ascii_case(&b.host) && a.port == b.port && a.user == b.user;
    let mut pair: HashMap<usize, usize> = HashMap::new();
    let mut taken = HashSet::new();
    for by_id in [true, false] {
        for (i, s) in data.servers.iter().enumerate() {
            if pair.contains_key(&i) { continue }
            if let Some(n) = servers.iter().enumerate().position(|(n, l)| !taken.contains(&n) && same(s, l) && (!by_id || s.id == l.id)) { pair.insert(i, n); taken.insert(n); }
        }
    }
    let mut lost = 0;
    let mut out = vec![];
    for (i, s) in data.servers.iter().enumerate() {
        let local = pair.get(&i).map(|n| &servers[*n]);
        let mut v = s.clone();
        v.name = v.name.trim().into();
        if v.auth == Auth::Password { v.key_id.clear(); v.key_path.clear() }
        else if !v.key_id.is_empty() {
            match key_ids.get(&v.key_id) {
                Some(id) => { v.key_id = id.clone(); v.key_path.clear() }
                None => { lost += 1; v.auth = Auth::Password; v.key_id.clear(); v.key_path.clear() }
            }
        }
        v.validate().map_err(|e| format!("Server \"{}\" di file ini tidak valid: {e}", s.name))?;
        v.id = match local { Some(l) => l.id.clone(), None => fresh_id(&s.id, &mut used) };
        let (pw, pp) = (sec.passwords.get(&s.id), sec.passphrases.get(&s.id));
        let mut d = Diffs(vec![]);
        if let Some(l) = local {
            let login = |s: &Server| match s.auth {
                Auth::Password => "Password".to_string(),
                Auth::Key if s.key_id.is_empty() => s.key_path.clone(),
                Auth::Key => format!("Key {}", keychain.iter().find(|k| k.id == s.key_id).map(|k| &k.name).or(keys.iter().find(|k| k.value.id == s.key_id).map(|k| &k.value.name)).map_or("?", |n| n)),
            };
            let yes = |b: bool| if b { "ya" } else { "tidak" };
            d.text("Nama", &l.name, &v.name);
            d.text("Grup", &l.group, &v.group);
            if (l.auth, &l.key_id, &l.key_path) != (v.auth, &v.key_id, &v.key_path) { d.0.push(Diff { field: "Login", old: login(l), new: login(&v) }) }
            d.secret("Password", get(&l.id)?.as_deref(), pw.map(String::as_str));
            d.secret("Passphrase", get(&passphrase_of(&l.id))?.as_deref(), pp.map(String::as_str));
            d.text("Label", &l.tags.join(", "), &v.tags.join(", "));
            d.text("Catatan", &l.note, &v.note);
            d.text("Production", yes(l.production), yes(v.production));
            v.last_used = v.last_used.max(l.last_used);
        }
        let mut secrets = vec![];
        if let Some(p) = pw { secrets.push((v.id.clone(), Some(p.clone()))) }
        if let Some(p) = pp { secrets.push((passphrase_of(&v.id), Some(p.clone()))) }
        out.push(Item { source: s.id.clone(), status: status(local.is_some(), &d), old_name: local.map_or(String::new(), |l| l.name.clone()), diffs: d.0, value: v, secrets });
    }
    if lost > 0 { warnings.push(format!("{lost} server memakai key yang isinya tidak ada di file ini. Kalau diimpor, login-nya jadi pakai password sampai key-nya dipasang lagi.")) }
    Ok(Plan { servers: out, keys, settings: data.settings, warnings })
}
fn status(exists: bool, d: &Diffs) -> Status { if !exists { Status::New } else if d.0.is_empty() { Status::Same } else { Status::Conflict } }

// ---------- Menulis ----------

#[derive(Clone, Serialize)]
pub struct Progress { done: usize, total: usize, label: String }
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Summary { added: usize, replaced: usize, kept: usize, same: usize }

/// `replace` berisi id (dari file) milik data dobel yang diganti; sisanya dipertahankan.
/// Kalau ada yang gagal di tengah, semua dikembalikan seperti semula.
pub fn apply(plan: Plan, replace: &HashSet<String>, store: &Mutex<Store>, keychain: &Mutex<Keychain>, tell: &dyn Fn(Progress)) -> R<Summary> {
    let mut sum = Summary::default();
    let mut pick = |status: Status, source: &str| match status {
        Status::New => { sum.added += 1; true }
        Status::Same => { sum.same += 1; false }
        Status::Conflict if replace.contains(source) => { sum.replaced += 1; true }
        Status::Conflict => { sum.kept += 1; false }
    };
    let keys: Vec<_> = plan.keys.into_iter().filter(|i| pick(i.status, &i.source)).collect();
    let servers: Vec<_> = plan.servers.into_iter().filter(|i| pick(i.status, &i.source)).collect();

    let total = keys.len() + servers.len();
    let mut undo: Vec<(String, Option<String>)> = vec![];
    let mut write = |list: &[(String, Option<String>)]| -> R<()> {
        for (id, v) in list {
            let old = secrets::get(id)?;
            if old == *v { continue }
            undo.push((id.clone(), old));
            match v { Some(v) => secrets::set(id, v)?, None => secrets::delete(id)? }
        }
        Ok(())
    };
    let mut done = 0;
    let mut written = Ok(());
    for (name, list) in keys.iter().map(|i| (&i.value.name, &i.secrets)).chain(servers.iter().map(|i| (&i.value.name, &i.secrets))) {
        tell(Progress { done, total, label: name.clone() });
        written = write(list);
        if written.is_err() { break }
        done += 1;
    }
    let result = written.and_then(|_| {
        let mut kc = keychain.lock().unwrap();
        let old = kc.list().to_vec();
        kc.put(keys.into_iter().map(|i| i.value).collect())?;
        store.lock().unwrap().put(servers.into_iter().map(|i| i.value).collect()).map_err(|e| match kc.restore(old) { Ok(()) => e, Err(x) => format!("{e} ({x})") })
    });
    if let Err(e) = result {
        let failed = undo.iter().rev().filter(|(id, old)| match old { Some(v) => secrets::set(id, v), None => secrets::delete(id) }.is_err()).count();
        return Err(if failed == 0 { format!("{e}. Semua data dikembalikan seperti semula.") } else { format!("{e}. {failed} data di {} gagal dikembalikan, jadi cek lagi password server yang dobel.", secrets::PLACE) });
    }
    tell(Progress { done: total, total, label: String::new() });
    Ok(sum)
}

#[cfg(test)]
mod tests {
    use super::*;
    const PW: &str = "kalimat rahasia";
    const A: &str = "11111111-1111-4111-8111-111111111111";
    const B: &str = "22222222-2222-4222-8222-222222222222";
    const K: &str = "33333333-3333-4333-8333-333333333333";
    fn server(id: &str, name: &str, host: &str) -> Server { Server { id: id.into(), name: name.into(), host: host.into(), port: 22, user: "root".into(), ..Default::default() } }
    fn key(id: &str, name: &str) -> Key { Key { id: id.into(), name: name.into(), fingerprint: "SHA256:x".into(), kind: "ED25519".into(), ..Default::default() } }
    fn none(_: &str) -> R<Option<String>> { Ok(None) }
    fn inspect(_: &str, _: &str) -> R<Key> { Ok(key("", "")) }
    fn cert(c: &str, _: &str) -> R<(String, String)> { Ok((c.into(), String::new())) }
    fn pem() -> String { "-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----\n".into() }
    fn full() -> Data {
        let mut s = server(A, "api", "10.0.0.1"); s.auth = Auth::Key; s.key_id = K.into();
        let get = |id: &str| Ok(match id { i if i == B => Some("pw-db".to_string()), i if i == format!("key:{K}") => Some(pem()), _ => None });
        collect(vec![s, server(B, "db", "10.0.0.2")], vec![key(K, "kantor")], serde_json::json!({"fontSize": 16}), true, &get).unwrap().0
    }
    fn run(d: Data, s: &[Server], k: &[Key], get: Lookup) -> Plan { plan(d, s, k, get, &inspect, &cert).unwrap_or_else(|e| panic!("{e}")) }

    #[test]
    fn sealed_file_hides_everything_and_opens_again() {
        let bytes = encode(full(), Some(PW), 7).unwrap();
        let text = String::from_utf8(bytes.clone()).unwrap();
        for s in ["10.0.0.1", "api", "pw-db", "PRIVATE KEY", "kantor"] { assert!(!text.contains(s), "{s} terbaca") }
        assert!(info(&bytes).unwrap().encrypted);
        let d = decode(&bytes, PW).unwrap();
        assert_eq!(d.servers, full().servers);
        assert_eq!(d.secrets.passwords[B], "pw-db");
        assert_eq!(decode(&bytes, "kalimat rahasiA").err().unwrap(), WRONG_PASSWORD);
        assert_ne!(encode(full(), Some(PW), 7).unwrap(), bytes, "salt dan nonce harus selalu baru");
    }
    #[test]
    fn changed_file_is_rejected() {
        let mut v: Value = serde_json::from_slice(&encode(full(), Some(PW), 7).unwrap()).unwrap();
        let mut raw = B64.decode(v["sealed"]["data"].as_str().unwrap()).unwrap();
        raw[20] ^= 1;
        v["sealed"]["data"] = B64.encode(raw).into();
        assert!(decode(&serde_json::to_vec(&v).unwrap(), PW).is_err());
        v["sealed"]["memory"] = 4_000_000.into();
        assert!(decode(&serde_json::to_vec(&v).unwrap(), PW).err().unwrap().contains("tidak wajar"));
    }
    #[test]
    fn plain_file_never_has_secrets() {
        assert!(encode(full(), None, 7).is_err());
        assert!(encode(full(), Some("pendek"), 7).is_err());
        let d = collect(full().servers, full().keys, Value::Null, false, &|_| panic!("keyring tidak boleh dibaca")).unwrap().0;
        let bytes = encode(d, None, 7).unwrap();
        assert!(!info(&bytes).unwrap().encrypted);
        let mut v: Value = serde_json::from_slice(&bytes).unwrap();
        v["data"]["secrets"] = serde_json::json!({"passwords": {A: "titipan"}});
        assert!(decode(&serde_json::to_vec(&v).unwrap(), "").unwrap().secrets.is_empty());
    }
    #[test]
    fn explains_wrong_files() {
        for (t, m) in [("halo", "bukan JSON"), ("{\"format\":\"tempest", "terpotong"), ("{}", "bukan hasil ekspor"), ("[1]", "bukan hasil ekspor"),
            (r#"{"format":"tempest-ssh-backup","version":2}"#, "lebih baru"), (r#"{"format":"tempest-ssh-backup","version":1}"#, "tidak lengkap"),
            (r#"{"format":"tempest-ssh-backup","version":1,"data":{"servers":5,"keys":[]}}"#, "tidak cocok")] { assert!(info(t.as_bytes()).err().unwrap().contains(m), "{t}") }
    }
    #[test]
    fn empty_computer_gets_everything() {
        let p = run(full(), &[], &[], &none);
        assert!(p.servers.iter().all(|i| i.status == Status::New) && p.keys[0].status == Status::New);
        assert_eq!((p.servers[0].value.key_id.as_str(), p.keys[0].value.id.as_str()), (K, K));
        assert_eq!(p.servers[1].secrets, vec![(B.to_string(), Some("pw-db".to_string()))]);
    }
    #[test]
    fn finds_duplicates_by_address() {
        let mut l = server("lokal", "nama lama", "10.0.0.2"); l.note = "catatan".into();
        let p = run(full(), &[l], &[key("klokal", "kantor")], &|i| Ok((i == "lokal").then(|| "pw-lama".into())));
        assert_eq!((p.keys[0].status, p.servers[0].status, p.servers[1].status), (Status::Same, Status::New, Status::Conflict));
        assert_eq!(p.servers[0].value.key_id, "klokal", "server baru memakai key yang sudah ada");
        assert_eq!(p.servers[1].value.id, "lokal");
        assert_eq!(p.servers[1].diffs.iter().map(|d| d.field).collect::<Vec<_>>(), ["Nama", "Password", "Catatan"]);
        assert!(!serde_json::to_string(&p.preview()).unwrap().contains("pw-"), "password bocor ke tampilan");
        let again = run(full(), &full().servers, &full().keys, &|i| Ok((i == B).then(|| "pw-db".into())));
        assert!(again.servers.iter().all(|i| i.status == Status::Same), "data yang sama persis tidak ditanyakan");
    }
    #[test]
    fn same_address_twice_stays_two() {
        let d = || Data { servers: vec![server(A, "satu", "h"), server(B, "dua", "h")], ..Default::default() };
        let p = run(d(), &[server(B, "dua", "h"), server(A, "satu", "h")], &[], &none);
        assert!(p.servers.iter().all(|i| i.status == Status::Same));
        let p = run(d(), &[server("x", "satu", "h")], &[], &none);
        assert_eq!((p.servers[0].status, p.servers[1].status), (Status::Same, Status::New));
    }
    #[test]
    fn missing_key_falls_back_to_password() {
        let mut d = full(); d.secrets = Default::default();
        let p = run(d, &[], &[], &none);
        assert!(p.keys.is_empty() && p.servers[0].value.auth == Auth::Password && p.warnings.len() == 1);
    }
    #[test]
    fn bad_entries_stop_the_import() {
        let go = |s: Server| plan(Data { servers: vec![s], ..Default::default() }, &[], &[], &none, &inspect, &cert).err().unwrap();
        assert!(go(server(A, "x", "-oProxyCommand=id")).contains("Host tidak valid"));
        assert!(go(server("", "x", "h")).contains("rusak"));
        let p = run(Data { servers: vec![server("key:abc", "x", "h")], ..Default::default() }, &[], &[], &none);
        assert!(uuid::Uuid::parse_str(&p.servers[0].value.id).is_ok(), "id aneh dari file tidak dipakai");
    }
}
