//! Operasi file di server dan transfer dua arah.
use crate::{platform, session::{Emit, Event}};
use russh_sftp::client::SftpSession;
use serde::Serialize;
use std::{collections::{HashMap, HashSet}, path::{Path, PathBuf}, process::Stdio,
    sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex}, time::{Duration, Instant, UNIX_EPOCH}};
use tokio::{fs, io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt}, process::{Child, Command}};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry { pub name: String, pub dir: bool, pub link: bool, pub size: u64, pub modified: u64, pub hidden: bool }

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub id: String, pub session: String, pub upload: bool, pub name: String,
    pub done: u64, pub total: u64, pub state: &'static str, pub error: String,
}

pub struct Remote { sftp: SftpSession, child: Mutex<Child> }

impl Remote {
    /// `cmd` adalah perintah ssh yang membuka subsystem sftp. Kalau stderr-nya disalurkan, baris terakhirnya dipakai sebagai pesan gagal.
    pub async fn connect(mut cmd: Command, wait: Duration) -> Result<Self, String> {
        let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true)
            .spawn().map_err(|e| format!("Gagal membuka SFTP: {e}"))?;
        platform::adopt(child.id());
        let stderr = child.stderr.take().map(|mut e| tokio::spawn(async move {
            let mut b = vec![];
            let _ = (&mut e).take(64 * 1024).read_to_end(&mut b).await;
            String::from_utf8_lossy(&b).lines().map(str::trim).filter(|l| !l.is_empty()).last().unwrap_or_default().to_string()
        }));
        let stream = tokio::io::join(child.stdout.take().unwrap(), child.stdin.take().unwrap());
        let r = tokio::time::timeout(wait, SftpSession::new(stream)).await;
        let fail = match r {
            Ok(Ok(sftp)) => return Ok(Self { sftp, child: Mutex::new(child) }),
            Ok(Err(e)) => format!("Server ini tidak mendukung SFTP: {e}"),
            Err(_) => "Server tidak membalas permintaan SFTP".into(),
        };
        let _ = child.start_kill();
        let why = match stderr { Some(t) => t.await.unwrap_or_default(), None => String::new() };
        Err(if why.is_empty() { fail } else { format!("Gagal membuka SFTP: {why}") })
    }
    pub fn alive(&self) -> bool { matches!(self.child.lock().unwrap().try_wait(), Ok(None)) }
    pub fn kill(&self) { let _ = self.child.lock().unwrap().start_kill(); }

    pub async fn home(&self) -> Result<String, String> {
        self.sftp.canonicalize(".").await.map(|p| p.to_string()).map_err(msg)
    }
    pub async fn list(&self, path: &str) -> Result<Vec<Entry>, String> {
        let mut out = vec![];
        for e in self.sftp.read_dir(path).await.map_err(msg)? {
            // Nama berisi '/' atau ".." dari server jahat bisa menulis ke luar folder tujuan.
            let Ok(name) = String::from_utf8(e.file_name().as_bytes().to_vec()) else { continue };
            if !safe_name(&name) { continue }
            let (mut m, link) = (e.metadata(), e.file_type().is_symlink());
            if link { if let Ok(t) = self.sftp.metadata(join(path, &name)).await { m = t } }
            out.push(Entry { dir: m.file_type().is_dir(), link, size: m.size.unwrap_or(0), modified: m.mtime.unwrap_or(0) as u64, hidden: name.starts_with('.'), name });
        }
        sort(&mut out);
        Ok(out)
    }
    pub async fn mkdir(&self, path: &str) -> Result<(), String> { self.sftp.create_dir(path).await.map_err(msg) }
    pub async fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        if self.sftp.try_exists(to).await.map_err(msg)? { return Err("Nama itu sudah dipakai".into()) }
        self.sftp.rename(from, to).await.map_err(msg)
    }
    /// Folder dihapus beserta isinya. Symlink hanya dihapus tautannya, isinya tidak disentuh.
    pub async fn delete(&self, path: &str) -> Result<(), String> {
        if !self.sftp.symlink_metadata(path).await.map_err(msg)?.file_type().is_dir() {
            return self.sftp.remove_file(path).await.map_err(msg);
        }
        let (mut stack, mut dirs) = (vec![path.to_string()], vec![]);
        while let Some(d) = stack.pop() {
            for e in self.sftp.read_dir(d.as_str()).await.map_err(msg)? {
                let Ok(name) = String::from_utf8(e.file_name().as_bytes().to_vec()) else { return Err("Ada nama file yang tidak bisa dibaca".into()) };
                if name == "." || name == ".." { continue }
                if !safe_name(&name) { return Err(format!("Nama file mencurigakan: {name}")) }
                let p = join(&d, &name);
                if e.file_type().is_dir() { stack.push(p) } else { self.sftp.remove_file(p).await.map_err(msg)? }
            }
            dirs.push(d);
        }
        for d in dirs.iter().rev() { self.sftp.remove_dir(d.as_str()).await.map_err(msg)? }
        Ok(())
    }
}

fn msg(e: impl std::fmt::Display) -> String {
    let s = e.to_string();
    if s.contains("ermission denied") { "Izin ditolak oleh server".into() }
    else if s.contains("o such file") { "File atau folder tidak ditemukan".into() } else { s }
}
fn safe_name(n: &str) -> bool { !n.is_empty() && n != "." && n != ".." && !n.contains(['/', '\0']) }

/// Nama dari server yang boleh dipakai sebagai nama file di Windows. Tanpa ini, nama seperti
/// "..\\x", "C:x", "file:stream", atau "NUL" bisa menulis ke luar folder tujuan atau ke perangkat.
pub fn windows_name_ok(n: &str) -> bool {
    if !safe_name(n) || n.ends_with(['.', ' ']) || n.chars().any(|c| c < ' ' || "<>:\"/\\|?*".contains(c)) { return false }
    let stem = n.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let port = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"));
    let reserved = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
        || port.is_some_and(|d| (d.len() == 1 && d.as_bytes()[0].is_ascii_digit()) || ["¹", "²", "³"].contains(&d));
    !reserved
}
/// Nama terakhir dari path. Path laptop di Windows memakai '\\', path server selalu '/'.
fn base_name(p: &str, local: bool) -> String {
    if local { Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() }
    else { p.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string() }
}
fn join(dir: &str, name: &str) -> String { format!("{}/{name}", dir.trim_end_matches('/')) }
fn sort(v: &mut [Entry]) { v.sort_by_key(|e| (!e.dir, e.name.to_lowercase())) }

pub async fn list_local(path: &str) -> Result<Vec<Entry>, String> {
    // Windows: path kosong berarti daftar drive.
    #[cfg(windows)]
    if path.is_empty() { return Ok(platform::drives().into_iter().map(|name| Entry { name, dir: true, link: false, size: 0, modified: 0, hidden: false }).collect()) }
    let mut rd = fs::read_dir(path).await.map_err(|e| format!("{path}: {e}"))?;
    let mut out = vec![];
    while let Some(e) = rd.next_entry().await.map_err(|e| e.to_string())? {
        let Ok(name) = e.file_name().into_string() else { continue };
        let link = e.file_type().await.map(|t| t.is_symlink()).unwrap_or(false);
        let Ok(m) = fs::metadata(e.path()).await else { continue };
        let modified = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        #[cfg(windows)]
        let hidden = name.starts_with('.') || platform::hidden(&m);
        #[cfg(not(windows))]
        let hidden = name.starts_with('.');
        out.push(Entry { name, dir: m.is_dir(), link, size: m.len(), modified, hidden });
    }
    sort(&mut out);
    Ok(out)
}

enum Job { Dir(String), File { from: String, to: String } }
enum Local { Dir(PathBuf), File { from: String, to: PathBuf, size: u64 } }

/// Menyalin satu file atau folder. `from`/`to_dir` ditafsirkan sesuai arah.
#[derive(Default)]
pub struct Transfers { cancel: Mutex<HashMap<String, Arc<AtomicBool>>> }

impl Transfers {
    pub fn cancel(&self, id: &str) { if let Some(c) = self.cancel.lock().unwrap().get(id) { c.store(true, Ordering::Relaxed) } }

    pub async fn run(&self, id: String, session: String, remote: Arc<Remote>, upload: bool, from: String, to_dir: String, emit: Emit) {
        let stop = Arc::new(AtomicBool::new(false));
        self.cancel.lock().unwrap().insert(id.clone(), stop.clone());
        let name = base_name(&from, upload);
        let mut t = Tracker { p: Progress { id: id.clone(), session, upload, name: name.clone(), state: "running", ..Default::default() }, last: Instant::now(), emit, stop };
        t.send();
        let r = if !safe_name(&name) { Err("Nama file tidak valid".into()) }
                else if !upload && cfg!(windows) && !windows_name_ok(&name) { Err(format!("Nama \"{name}\" tidak bisa dipakai di Windows")) }
                else if upload { do_upload(&remote, &from, &join(&to_dir, &name), &mut t).await }
                else { do_download(&remote, &from, &Path::new(&to_dir).join(&name), &mut t).await };
        match r {
            Ok(()) => t.p.state = "done",
            Err(_) if t.stop.load(Ordering::Relaxed) => t.p.state = "canceled",
            Err(e) => { t.p.state = "failed"; t.p.error = e }
        }
        t.send();
        self.cancel.lock().unwrap().remove(&id);
    }
}

struct Tracker { p: Progress, last: Instant, emit: Emit, stop: Arc<AtomicBool> }
impl Tracker {
    fn send(&self) { (self.emit)(Event::Transfer(self.p.clone())) }
    fn add(&mut self, n: u64) -> Result<(), String> {
        self.p.done += n;
        if self.last.elapsed() > Duration::from_millis(120) { self.last = Instant::now(); self.send() }
        self.check()
    }
    fn check(&self) -> Result<(), String> { if self.stop.load(Ordering::Relaxed) { Err("Dibatalkan".into()) } else { Ok(()) } }
}

async fn copy(r: &mut (impl AsyncRead + Unpin), w: &mut (impl AsyncWrite + Unpin), t: &mut Tracker) -> Result<(), String> {
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = r.read(&mut buf).await.map_err(msg)?;
        if n == 0 { break }
        w.write_all(&buf[..n]).await.map_err(msg)?;
        t.add(n as u64)?;
    }
    w.shutdown().await.map_err(msg)
}

async fn do_upload(remote: &Remote, from: &str, to: &str, t: &mut Tracker) -> Result<(), String> {
    let mut jobs = vec![];
    let mut stack = vec![(PathBuf::from(from), to.to_string())];
    while let Some((src, dst)) = stack.pop() {
        t.check()?;
        let m = fs::metadata(&src).await.map_err(|e| format!("{}: {e}", src.display()))?;
        if m.is_file() { t.p.total += m.len(); jobs.push(Job::File { from: src.to_string_lossy().into(), to: dst }); continue }
        if !m.is_dir() { continue }
        jobs.push(Job::Dir(dst.clone()));
        let mut rd = fs::read_dir(&src).await.map_err(|e| e.to_string())?;
        while let Some(e) = rd.next_entry().await.map_err(|e| e.to_string())? {
            // Symlink ke folder dilewati supaya tidak berputar tanpa akhir.
            let ty = e.file_type().await.map_err(|e| e.to_string())?;
            if ty.is_symlink() && !fs::metadata(e.path()).await.is_ok_and(|m| m.is_file()) { continue }
            let name = e.file_name().into_string().map_err(|_| format!("Nama file tidak didukung di {}", src.display()))?;
            stack.push((e.path(), join(&dst, &name)));
        }
    }
    for j in jobs {
        match j {
            Job::Dir(d) => if !remote.sftp.try_exists(d.as_str()).await.map_err(msg)? { remote.mkdir(&d).await? },
            Job::File { from, to } => {
                let mut r = fs::File::open(&from).await.map_err(|e| format!("{from}: {e}"))?;
                // Ditulis langsung seperti scp, jadi izin dan pemilik file lama di server tetap.
                let mut w = remote.sftp.create(to.as_str()).await.map_err(|e| format!("{to}: {}", msg(e)))?;
                copy(&mut r, &mut w, t).await?;
            }
        }
    }
    Ok(())
}

async fn do_download(remote: &Remote, from: &str, to: &Path, t: &mut Tracker) -> Result<(), String> {
    let mut jobs = vec![];
    let m = remote.sftp.metadata(from).await.map_err(msg)?;
    if m.file_type().is_dir() {
        let mut stack = vec![(from.to_string(), to.to_path_buf())];
        while let Some((src, dst)) = stack.pop() {
            t.check()?;
            jobs.push(Local::Dir(dst.clone()));
            // Windows tidak membedakan huruf besar-kecil, jadi "A.txt" dan "a.txt" akan saling menimpa.
            let mut seen = HashSet::new();
            for e in remote.list(&src).await? {
                if cfg!(windows) && !windows_name_ok(&e.name) { return Err(format!("{}: nama ini tidak bisa dipakai di Windows", join(&src, &e.name))) }
                if cfg!(windows) && !seen.insert(e.name.to_lowercase()) { return Err(format!("{}: ada nama lain yang hanya beda huruf besar-kecil", join(&src, &e.name))) }
                let (s, d) = (join(&src, &e.name), dst.join(&e.name));
                if e.dir { if !e.link { stack.push((s, d)) } }
                else { t.p.total += e.size; jobs.push(Local::File { from: s, to: d, size: e.size }) }
            }
        }
    } else { let size = m.size.unwrap_or(0); t.p.total = size; jobs.push(Local::File { from: from.into(), to: to.to_path_buf(), size }) }
    for j in jobs {
        match j {
            Local::Dir(d) => fs::create_dir_all(&d).await.map_err(|e| format!("{}: {e}", d.display()))?,
            Local::File { from, to, size } => {
                // Diunduh ke file .part dulu, jadi file lama aman kalau koneksi putus.
                let mut part = to.clone().into_os_string();
                part.push(".part");
                let part = PathBuf::from(part);
                let mut r = remote.sftp.open(from.as_str()).await.map_err(|e| format!("{from}: {}", msg(e)))?;
                let mut w = fs::File::create(&part).await.map_err(|e| format!("{}: {e}", part.display()))?;
                let before = t.p.done;
                let res = copy(&mut r, &mut w, t).await.and_then(|_| {
                    if t.p.done - before < size { Err(format!("{from}: unduhan terpotong")) } else { Ok(()) }
                });
                drop(w);
                if let Err(e) = res { let _ = fs::remove_file(&part).await; return Err(e) }
                fs::rename(&part, &to).await.map_err(|e| format!("{}: {e}", to.display()))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_names() {
        for ok in ["laporan akhir.pdf", "a.b.c", "CONFIG", "com10", "nul-x.txt", ".bashrc", "é"] { assert!(windows_name_ok(ok), "{ok}") }
        for bad in ["..\\x", "a\\b", "C:x", "file:stream", "a<b", "a|b", "a?", "a*", "a\"b", "tab\t", "titik.", "spasi ", "NUL", "nul.txt", "Con .txt",
                    "COM1", "lpt9.log", "COM¹", "CONIN$", "..", ".", "", "a/b"] { assert!(!windows_name_ok(bad), "{bad:?}") }
    }
    #[test]
    fn base_per_side() {
        assert_eq!(base_name("/home/a/x\\y", false), "x\\y");
        assert_eq!(base_name("/home/a/dir/", false), "dir");
        assert_eq!(base_name("/", false), "");
    }
}
