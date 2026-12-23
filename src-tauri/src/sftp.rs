//! Operasi file di server dan transfer dua arah.
use crate::{session::{Emit, Event}, store::Server};
use russh_sftp::client::SftpSession;
use serde::Serialize;
use std::{collections::HashMap, path::{Path, PathBuf}, process::Stdio,
    sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex}, time::{Duration, Instant, UNIX_EPOCH}};
use tokio::{fs, io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt}, process::{Child, Command}};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry { pub name: String, pub dir: bool, pub link: bool, pub size: u64, pub modified: u64 }

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub id: String, pub session: String, pub upload: bool, pub name: String,
    pub done: u64, pub total: u64, pub state: &'static str, pub error: String,
}

pub struct Remote { sftp: SftpSession, child: Mutex<Child> }

impl Remote {
    pub async fn connect(s: &Server, control: &Path) -> Result<Self, String> {
        let mut child = Command::new("ssh")
            .args(["-o", "ControlMaster=no", "-o", "BatchMode=yes", "-o"]).arg(format!("ControlPath={}", control.display()))
            .args(["-p", &s.port.to_string(), "-l", &s.user, "-s", "--", &s.host, "sftp"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true)
            .spawn().map_err(|e| format!("Gagal membuka SFTP: {e}"))?;
        let stream = tokio::io::join(child.stdout.take().unwrap(), child.stdin.take().unwrap());
        let sftp = tokio::time::timeout(Duration::from_secs(20), SftpSession::new(stream)).await
            .map_err(|_| "Server tidak membalas permintaan SFTP".to_string())?
            .map_err(|e| format!("Server ini tidak mendukung SFTP: {e}"))?;
        Ok(Self { sftp, child: Mutex::new(child) })
    }
    pub fn alive(&self) -> bool { matches!(self.child.lock().unwrap().try_wait(), Ok(None)) }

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
            out.push(Entry { dir: m.file_type().is_dir(), link, size: m.size.unwrap_or(0), modified: m.mtime.unwrap_or(0) as u64, name });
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
fn join(dir: &str, name: &str) -> String { format!("{}/{name}", dir.trim_end_matches('/')) }
fn sort(v: &mut [Entry]) { v.sort_by_key(|e| (!e.dir, e.name.to_lowercase())) }

pub async fn list_local(path: &str) -> Result<Vec<Entry>, String> {
    let mut rd = fs::read_dir(path).await.map_err(|e| format!("{path}: {e}"))?;
    let mut out = vec![];
    while let Some(e) = rd.next_entry().await.map_err(|e| e.to_string())? {
        let Ok(name) = e.file_name().into_string() else { continue };
        let link = e.file_type().await.map(|t| t.is_symlink()).unwrap_or(false);
        let Ok(m) = fs::metadata(e.path()).await else { continue };
        let modified = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        out.push(Entry { name, dir: m.is_dir(), link, size: m.len(), modified });
    }
    sort(&mut out);
    Ok(out)
}

enum Job { Dir(String), File { from: String, to: String, size: u64 } }

/// Menyalin satu file atau folder. `from`/`to_dir` ditafsirkan sesuai arah.
#[derive(Default)]
pub struct Transfers { cancel: Mutex<HashMap<String, Arc<AtomicBool>>> }

impl Transfers {
    pub fn cancel(&self, id: &str) { if let Some(c) = self.cancel.lock().unwrap().get(id) { c.store(true, Ordering::Relaxed) } }

    pub async fn run(&self, id: String, session: String, remote: Arc<Remote>, upload: bool, from: String, to_dir: String, emit: Emit) {
        let stop = Arc::new(AtomicBool::new(false));
        self.cancel.lock().unwrap().insert(id.clone(), stop.clone());
        let name = Path::new(&from).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut t = Tracker { p: Progress { id: id.clone(), session, upload, name: name.clone(), state: "running", ..Default::default() }, last: Instant::now(), emit, stop };
        t.send();
        let r = if !safe_name(&name) { Err("Nama file tidak valid".into()) }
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
        if m.is_file() { t.p.total += m.len(); jobs.push(Job::File { from: src.to_string_lossy().into(), to: dst, size: m.len() }); continue }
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
            Job::File { from, to, .. } => {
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
    let dst = to.to_string_lossy().into_owned();
    if m.file_type().is_dir() {
        let mut stack = vec![(from.to_string(), dst)];
        while let Some((src, dst)) = stack.pop() {
            t.check()?;
            jobs.push(Job::Dir(dst.clone()));
            for e in remote.list(&src).await? {
                let (s, d) = (join(&src, &e.name), join(&dst, &e.name));
                if e.dir { if !e.link { stack.push((s, d)) } }
                else { t.p.total += e.size; jobs.push(Job::File { from: s, to: d, size: e.size }) }
            }
        }
    } else { let size = m.size.unwrap_or(0); t.p.total = size; jobs.push(Job::File { from: from.into(), to: dst, size }) }
    for j in jobs {
        match j {
            Job::Dir(d) => fs::create_dir_all(&d).await.map_err(|e| format!("{d}: {e}"))?,
            Job::File { from, to, size } => {
                // Diunduh ke file .part dulu, jadi file lama aman kalau koneksi putus.
                let part = format!("{to}.part");
                let mut r = remote.sftp.open(from.as_str()).await.map_err(|e| format!("{from}: {}", msg(e)))?;
                let mut w = fs::File::create(&part).await.map_err(|e| format!("{part}: {e}"))?;
                let before = t.p.done;
                let res = copy(&mut r, &mut w, t).await.and_then(|_| {
                    if t.p.done - before < size { Err(format!("{from}: unduhan terpotong")) } else { Ok(()) }
                });
                if let Err(e) = res { let _ = fs::remove_file(&part).await; return Err(e) }
                fs::rename(&part, &to).await.map_err(|e| format!("{to}: {e}"))?;
            }
        }
    }
    Ok(())
}
