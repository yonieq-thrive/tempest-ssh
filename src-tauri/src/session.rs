//! Sesi SSH: satu proses `ssh` di dalam PTY per tab. SFTP menumpang koneksi yang sama
//! lewat ControlMaster, jadi login cukup sekali.
use crate::{askpass::{self, Kind}, keys, secrets, sftp::Remote, store::{Auth, Server}};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use std::{collections::{HashMap, HashSet}, fs, io::{BufRead, BufReader, Read, Write},
    os::unix::{fs::{DirBuilderExt, PermissionsExt}, net::{UnixListener, UnixStream}},
    path::{Path, PathBuf}, sync::{mpsc, Arc, Condvar, Mutex}, time::Duration};

/// Kejadian yang dikirim ke tampilan.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Event {
    Ready { session: String },
    Closed { session: String, code: u32, connected: bool },
    Prompt { session: String, id: String, kind: Kind, text: String, retry: bool },
    Transfer(crate::sftp::Progress),
}
pub type Emit = Arc<dyn Fn(Event) + Send + Sync>;
pub type Output = Box<dyn Fn(Vec<u8>) + Send>;

/// Output yang belum ditampilkan terminal dibatasi, supaya `cat` file besar tidak memenuhi RAM.
const MAX_UNACKED: usize = 1 << 20;

#[derive(Default)]
struct Flow { state: Mutex<(usize, bool)>, wake: Condvar }
impl Flow {
    fn wait_and_add(&self, n: usize) {
        let mut g = self.state.lock().unwrap();
        while g.0 > MAX_UNACKED && !g.1 { g = self.wake.wait(g).unwrap() }
        g.0 += n;
    }
    fn ack(&self, n: usize) { let mut g = self.state.lock().unwrap(); g.0 = g.0.saturating_sub(n); self.wake.notify_all() }
    fn close(&self) { self.state.lock().unwrap().1 = true; self.wake.notify_all() }
}

struct Session {
    server: Server,
    token: String,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    flow: Arc<Flow>,
    control: PathBuf,
    /// Password atau passphrase tersimpan cukup dicoba sekali; kalau ditolak, user yang ditanya.
    tried: Mutex<HashSet<Kind>>,
    remote: tokio::sync::Mutex<Option<Arc<Remote>>>,
}

pub struct Manager {
    dir: PathBuf,
    exe: PathBuf,
    emit: Emit,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    prompts: Mutex<HashMap<String, (String, mpsc::Sender<Option<String>>)>>,
}

impl Manager {
    pub fn new(dir: PathBuf, exe: PathBuf, emit: Emit) -> Result<Arc<Self>, String> {
        let err = |e: std::io::Error| format!("{}: {e}", dir.display());
        let _ = fs::remove_dir_all(&dir);
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).map_err(err)?;
        let listener = UnixListener::bind(dir.join("ask")).map_err(err)?;
        let m = Arc::new(Self { dir, exe, emit, sessions: Default::default(), prompts: Default::default() });
        let me = m.clone();
        std::thread::spawn(move || for s in listener.incoming().flatten() {
            let me = me.clone();
            std::thread::spawn(move || me.serve_askpass(s));
        });
        Ok(m)
    }

    pub fn dir(&self) -> &Path { &self.dir }
    pub fn exe(&self) -> &Path { &self.exe }

    fn serve_askpass(&self, stream: UnixStream) {
        let mut line = String::new();
        if BufReader::new(&stream).take(8192).read_line(&mut line).is_err() { return }
        let Ok(req) = serde_json::from_str::<askpass::Request>(&line) else { return };
        let found = self.sessions.lock().unwrap().iter().find(|(_, s)| s.token == req.token).map(|(k, s)| (k.clone(), s.clone()));
        let answer = found.and_then(|(id, s)| self.answer_for(&id, &s, &req.prompt));
        let _ = writeln!(&stream, "{}", serde_json::to_string(&answer).unwrap());
    }

    fn answer_for(&self, session: &str, s: &Session, prompt: &str) -> Option<String> {
        let kind = askpass::classify(prompt, &s.server.user, &s.server.host);
        let mut retry = false;
        let saved = match kind {
            Kind::Password => Some(s.server.id.clone()),
            Kind::Passphrase if s.server.key_id.is_empty() => Some(format!("{}:passphrase", s.server.id)),
            Kind::Passphrase => Some(keys::passphrase_id(&s.server.key_id)),
            _ => None,
        };
        if let Some(saved) = saved {
            retry = !s.tried.lock().unwrap().insert(kind);
            if !retry { if let Ok(Some(p)) = secrets::get(&saved) { return Some(p) } }
        }
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = mpsc::channel();
        self.prompts.lock().unwrap().insert(id.clone(), (session.into(), tx));
        (self.emit)(Event::Prompt { session: session.into(), id: id.clone(), kind, text: prompt.into(), retry });
        let answer = rx.recv_timeout(Duration::from_secs(180)).ok().flatten();
        self.prompts.lock().unwrap().remove(&id);
        answer
    }

    pub fn answer_prompt(&self, id: &str, value: Option<String>) {
        if let Some((_, tx)) = self.prompts.lock().unwrap().remove(id) { let _ = tx.send(value); }
    }

    pub fn open(self: &Arc<Self>, id: String, server: Server, cols: u16, rows: u16, output: Output) -> Result<(), String> {
        server.validate()?;
        let control = self.dir.join(&id[..id.len().min(8)]);
        // Key dari Keychain hanya ada di folder runtime (memori) selama proses login.
        let temp_key = control.with_extension("key");
        let key = match server.auth {
            Auth::Password => None,
            Auth::Key if server.key_id.is_empty() => { check_key(&server.key_path)?; Some(expand(&server.key_path)) }
            Auth::Key => {
                let text = secrets::get(&keys::secret_id(&server.key_id))?.ok_or("Isi key ini tidak ada di keyring. Tambahkan lagi lewat Keychain.")?;
                keys::write_temp(&temp_key, &text)?;
                // ssh otomatis memakai certificate bernama <key>-cert.pub.
                if !server.certificate.is_empty() { keys::write_temp(&keys::cert_path(&temp_key), &format!("{}\n", server.certificate))? }
                Some(temp_key.clone())
            }
        };
        let token = uuid::Uuid::new_v4().to_string();
        let pair = native_pty_system().openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }).map_err(|e| e.to_string())?;

        let mut cmd = CommandBuilder::new("ssh");
        for a in ssh_args(&server, &control, key.as_deref()) { cmd.arg(a) }
        cmd.env("TERM", "xterm-256color");
        cmd.env("SSH_ASKPASS", &self.exe);
        cmd.env("SSH_ASKPASS_REQUIRE", "force");
        cmd.env(askpass::ENV_SOCK, self.dir.join("ask"));
        cmd.env(askpass::ENV_TOKEN, &token);
        if let Some(h) = dirs::home_dir() { cmd.cwd(h) }

        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        // Kunci dipegang selama spawn, supaya askpass tidak datang sebelum sesinya terdaftar.
        let mut sessions = self.sessions.lock().unwrap();
        let mut child = pair.slave.spawn_command(cmd).map_err(|e| format!("Gagal menjalankan ssh: {e}"))?;
        drop(pair.slave);
        let flow = Arc::new(Flow::default());
        sessions.insert(id.clone(), Arc::new(Session {
            server, token, writer: Arc::new(Mutex::new(writer)), master: Mutex::new(pair.master),
            killer: Mutex::new(child.clone_killer()), flow: flow.clone(), control: control.clone(),
            tried: Default::default(), remote: Default::default(),
        }));
        drop(sessions);

        let pump = std::thread::spawn(move || {
            let mut buf = vec![0u8; 32 * 1024];
            while let Ok(n @ 1..) = reader.read(&mut buf) {
                flow.wait_and_add(n);
                output(buf[..n].to_vec());
            }
        });
        let me = self.clone();
        std::thread::spawn(move || {
            let mut connected = false;
            let code = loop {
                // Socket ControlMaster baru muncul setelah login berhasil.
                if !connected && control.exists() { connected = true; keys::remove_temp(&temp_key); (me.emit)(Event::Ready { session: id.clone() }) }
                match child.try_wait() {
                    Ok(Some(st)) => break st.exit_code(),
                    Ok(None) => std::thread::sleep(Duration::from_millis(if connected { 300 } else { 60 })),
                    Err(_) => break 255,
                }
            };
            let _ = pump.join();
            me.sessions.lock().unwrap().remove(&id);
            me.prompts.lock().unwrap().retain(|_, (s, _)| *s != id);
            let _ = fs::remove_file(&control);
            keys::remove_temp(&temp_key);
            (me.emit)(Event::Closed { session: id, code, connected });
        });
        Ok(())
    }

    fn get(&self, id: &str) -> Result<Arc<Session>, String> {
        self.sessions.lock().unwrap().get(id).cloned().ok_or_else(|| "Sesi sudah tertutup".into())
    }
    pub fn write(&self, id: &str, data: &[u8]) -> Result<(), String> {
        let w = self.get(id)?.writer.clone();
        let mut w = w.lock().unwrap();
        w.write_all(data).and_then(|_| w.flush()).map_err(|e| e.to_string())
    }
    pub fn ack(&self, id: &str, n: usize) { if let Ok(s) = self.get(id) { s.flow.ack(n) } }
    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), String> {
        let s = self.get(id)?;
        let r = s.master.lock().unwrap().resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
        r.map_err(|e| e.to_string())
    }
    pub fn close(&self, id: &str) {
        if let Ok(s) = self.get(id) { s.flow.close(); let _ = s.killer.lock().unwrap().kill(); }
    }
    pub fn close_all(&self) {
        let ids: Vec<_> = self.sessions.lock().unwrap().keys().cloned().collect();
        for id in ids { self.close(&id) }
        let _ = fs::remove_dir_all(&self.dir);
    }

    /// Koneksi SFTP dibuat saat pertama dipakai, dan dibuat ulang kalau putus.
    pub async fn remote(&self, id: &str) -> Result<Arc<Remote>, String> {
        let s = self.get(id)?;
        let mut slot = s.remote.lock().await;
        if let Some(r) = slot.as_ref() { if r.alive() { return Ok(r.clone()) } }
        if !s.control.exists() { return Err("Belum tersambung ke server".into()) }
        let r = Arc::new(Remote::connect(&s.server, &s.control).await?);
        *slot = Some(r.clone());
        Ok(r)
    }
}

fn opt(v: &mut Vec<String>, o: String) { v.push("-o".into()); v.push(o) }

fn ssh_args(s: &Server, control: &Path, key: Option<&Path>) -> Vec<String> {
    let mut a = vec![];
    // Dipakai tes otomatis supaya known_hosts milik user tidak ikut berubah.
    if let Ok(f) = std::env::var("TEMPEST_SSH_CONFIG") { a.extend(["-F".into(), f]) }
    for o in ["ControlMaster=yes", "ControlPersist=no", "ConnectTimeout=15", "ServerAliveInterval=30",
              "ServerAliveCountMax=3", "StrictHostKeyChecking=ask", "NumberOfPasswordPrompts=3"] { opt(&mut a, o.into()) }
    opt(&mut a, format!("ControlPath={}", control.display()));
    match key {
        None => {
            opt(&mut a, "PubkeyAuthentication=no".into());
            opt(&mut a, "PreferredAuthentications=password,keyboard-interactive".into());
        }
        Some(k) => { opt(&mut a, "IdentitiesOnly=yes".into()); a.extend(["-i".into(), k.display().to_string()]) }
    }
    a.extend(["-p".into(), s.port.to_string(), "-l".into(), s.user.clone(), "--".into(), s.host.clone()]);
    a
}

pub fn expand(p: &str) -> PathBuf {
    match (p.strip_prefix("~/"), dirs::home_dir()) { (Some(r), Some(h)) => h.join(r), _ => PathBuf::from(p) }
}

/// ssh menolak key yang bisa dibaca user lain; beri tahu sebelum mencoba.
fn check_key(path: &str) -> Result<(), String> {
    let p = expand(path);
    let m = fs::metadata(&p).map_err(|e| format!("File key {}: {e}", p.display()))?;
    if m.permissions().mode() & 0o077 != 0 { return Err(format!("KEY_PERMISSION:{}", p.display())) }
    Ok(())
}

pub fn fix_key_permission(path: &str) -> Result<(), String> {
    fs::set_permissions(expand(path), fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())
}
