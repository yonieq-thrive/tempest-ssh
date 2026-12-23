//! Sesi SSH: satu proses `ssh` di dalam PTY per tab.
//! Linux: SFTP menumpang koneksi yang sama lewat ControlMaster, jadi login cukup sekali.
//! Windows: OpenSSH for Windows tidak punya ControlMaster, jadi SFTP membuka proses ssh kedua
//! dengan key dan jawaban login yang sama, dan tanda tersambung dikirim lewat LocalCommand.
use crate::{askpass::{self, Kind}, keys, platform, secrets, sftp::Remote, store::{Auth, Server}};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use std::{collections::{HashMap, HashSet}, ffi::OsString, fs, io::{BufRead, BufReader, Read, Write},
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
    /// Token untuk proses SFTP terpisah (Windows), supaya jawabannya dihitung terpisah dari terminal.
    sftp_token: String,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    flow: Arc<Flow>,
    /// Linux: socket ControlMaster. Windows: awalan nama file key sementara.
    control: PathBuf,
    #[cfg(windows)]
    ready: std::sync::atomic::AtomicBool,
    /// Password atau passphrase tersimpan cukup dicoba sekali; kalau ditolak, user yang ditanya.
    tried: Mutex<HashSet<Kind>>,
    tried_sftp: Mutex<HashSet<Kind>>,
    /// Windows: jawaban login terakhir, dipakai sekali lagi untuk SFTP. Hanya di memori, hilang saat tab ditutup.
    used: Mutex<HashMap<Kind, String>>,
    remote: tokio::sync::Mutex<Option<Arc<Remote>>>,
}

impl Session {
    #[cfg(unix)]
    fn up(&self) -> bool { self.control.exists() }
    #[cfg(windows)]
    fn up(&self) -> bool { self.ready.load(std::sync::atomic::Ordering::Acquire) }
    fn remember(&self, kind: Kind, answer: &str) {
        if cfg!(windows) { self.used.lock().unwrap().insert(kind, answer.into()); }
    }
    fn kill_remote(&self) {
        if let Ok(r) = self.remote.try_lock() { if let Some(r) = r.as_ref() { r.kill() } }
    }
}

pub struct Manager {
    dir: PathBuf,
    exe: PathBuf,
    /// Alamat jalur askpass: path socket atau nama pipe.
    ask: OsString,
    emit: Emit,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    prompts: Mutex<HashMap<String, (String, mpsc::Sender<Option<String>>)>>,
}

impl Manager {
    pub fn new(dir: PathBuf, exe: PathBuf, emit: Emit) -> Result<Arc<Self>, String> {
        let err = |e: std::io::Error| format!("{}: {e}", dir.display());
        let _ = fs::remove_dir_all(&dir);
        platform::private_dir(&dir).map_err(err)?;
        let (listener, ask) = platform::Listener::bind(&dir).map_err(err)?;
        let m = Arc::new(Self { dir, exe, ask, emit, sessions: Default::default(), prompts: Default::default() });
        let me = m.clone();
        std::thread::spawn(move || loop {
            match listener.accept() {
                Ok(s) => { let me = me.clone(); std::thread::spawn(move || me.serve_askpass(s)); }
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        });
        Ok(m)
    }

    pub fn dir(&self) -> &Path { &self.dir }
    pub fn exe(&self) -> &Path { &self.exe }

    fn serve_askpass(&self, stream: platform::Stream) {
        let mut line = String::new();
        if BufReader::new(&stream).take(8192).read_line(&mut line).is_err() { return }
        let Ok(req) = serde_json::from_str::<askpass::Request>(&line) else { return };
        let found = self.sessions.lock().unwrap().iter().find(|(_, s)| s.token == req.token || s.sftp_token == req.token).map(|(k, s)| (k.clone(), s.clone()));
        let answer = found.and_then(|(id, s)| {
            let sftp = s.sftp_token == req.token;
            if req.ready {
                #[cfg(windows)]
                if !sftp { s.ready.store(true, std::sync::atomic::Ordering::Release) }
                return Some(String::new());
            }
            self.answer_for(&id, &s, &req.prompt, sftp)
        });
        let _ = writeln!(&stream, "{}", serde_json::to_string(&answer).unwrap());
        platform::finish(&stream);
    }

    fn answer_for(&self, session: &str, s: &Session, prompt: &str, sftp: bool) -> Option<String> {
        let kind = askpass::classify(prompt, &s.server.user, &s.server.host);
        let mut retry = false;
        let saved = match kind {
            Kind::Password => Some(s.server.id.clone()),
            Kind::Passphrase if s.server.key_id.is_empty() => Some(format!("{}:passphrase", s.server.id)),
            Kind::Passphrase => Some(keys::passphrase_id(&s.server.key_id)),
            _ => None,
        };
        if let Some(saved) = &saved {
            retry = !(if sftp { &s.tried_sftp } else { &s.tried }).lock().unwrap().insert(kind);
            if !retry {
                let known = if sftp { s.used.lock().unwrap().get(&kind).cloned() } else { None };
                if let Some(p) = known.or_else(|| secrets::get(saved).ok().flatten()) { s.remember(kind, &p); return Some(p) }
            }
        }
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = mpsc::channel();
        self.prompts.lock().unwrap().insert(id.clone(), (session.into(), tx));
        (self.emit)(Event::Prompt { session: session.into(), id: id.clone(), kind, text: prompt.into(), retry });
        let answer = rx.recv_timeout(Duration::from_secs(180)).ok().flatten();
        self.prompts.lock().unwrap().remove(&id);
        if let (Some(_), Some(a)) = (&saved, &answer) { s.remember(kind, a) }
        answer
    }

    pub fn answer_prompt(&self, id: &str, value: Option<String>) {
        if let Some((_, tx)) = self.prompts.lock().unwrap().remove(id) { let _ = tx.send(value); }
    }

    /// Variabel lingkungan yang membuat ssh bertanya lewat aplikasi ini.
    fn askpass_env(&self, token: &str) -> [(&'static str, OsString); 4] {
        [("SSH_ASKPASS", self.exe.clone().into()), ("SSH_ASKPASS_REQUIRE", "force".into()), (askpass::ENV_SOCK, self.ask.clone()), (askpass::ENV_TOKEN, token.into())]
    }

    pub fn open(self: &Arc<Self>, id: String, server: Server, cols: u16, rows: u16, output: Output) -> Result<(), String> {
        server.validate()?;
        if let Some(p) = platform::ssh_problem() { return Err(p) }
        let control = self.dir.join(&id[..id.len().min(8)]);
        // Key dari Keychain hanya ada di folder runtime selama proses login.
        let temp_key = control.with_extension("key");
        let token = uuid::Uuid::new_v4().to_string();
        let pair = native_pty_system().openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }).map_err(|e| e.to_string())?;
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        let key = prepare_key(&server, &temp_key)?;

        let mut cmd = CommandBuilder::new(platform::ssh());
        for a in ssh_args(&server, &self.link_options(&control), key.as_deref(), false) { cmd.arg(a) }
        cmd.env("TERM", "xterm-256color");
        for (k, v) in self.askpass_env(&token) { cmd.env(k, v) }
        if let Some(h) = dirs::home_dir() { cmd.cwd(h) }

        // Kunci dipegang selama spawn, supaya askpass tidak datang sebelum sesinya terdaftar.
        let mut sessions = self.sessions.lock().unwrap();
        let spawned = pair.slave.spawn_command(cmd);
        if spawned.is_err() { keys::remove_temp(&temp_key) }
        let mut child = spawned.map_err(|e| format!("Gagal menjalankan ssh: {e}"))?;
        platform::adopt(child.process_id());
        drop(pair.slave);
        let flow = Arc::new(Flow::default());
        let s = Arc::new(Session {
            server, token, sftp_token: uuid::Uuid::new_v4().to_string(), writer: Arc::new(Mutex::new(writer)), master: Mutex::new(Some(pair.master)),
            killer: Mutex::new(child.clone_killer()), flow: flow.clone(), control: control.clone(),
            #[cfg(windows)]
            ready: Default::default(),
            tried: Default::default(), tried_sftp: Default::default(), used: Default::default(), remote: Default::default(),
        });
        sessions.insert(id.clone(), s.clone());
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
                // Linux: socket ControlMaster baru muncul setelah login berhasil. Windows: kabar dari LocalCommand.
                if !connected && s.up() { connected = true; keys::remove_temp(&temp_key); (me.emit)(Event::Ready { session: id.clone() }) }
                match child.try_wait() {
                    Ok(Some(st)) => break normal_code(st.exit_code()),
                    Ok(None) => std::thread::sleep(Duration::from_millis(if connected { 300 } else { 60 })),
                    Err(_) => break 255,
                }
            };
            // ConPTY baru melepas sisa output (dan EOF) setelah pseudoconsole-nya ditutup.
            #[cfg(windows)]
            drop(s.master.lock().unwrap().take());
            let _ = pump.join();
            s.kill_remote();
            me.sessions.lock().unwrap().remove(&id);
            me.prompts.lock().unwrap().retain(|_, (x, _)| *x != id);
            let _ = fs::remove_file(&control);
            keys::remove_temp(&temp_key);
            (me.emit)(Event::Closed { session: id, code, connected });
        });
        Ok(())
    }

    /// Opsi ssh yang memberi tahu aplikasi bahwa login berhasil.
    #[cfg(unix)]
    fn link_options(&self, control: &Path) -> Vec<String> {
        vec!["ControlMaster=yes".into(), "ControlPersist=no".into(), format!("ControlPath={}", control.display())]
    }
    #[cfg(windows)]
    fn link_options(&self, _: &Path) -> Vec<String> {
        // LocalCommand dijalankan ssh setelah login berhasil. '%' harus digandakan karena ssh mengartikannya sebagai token.
        let exe = self.exe.display().to_string().replace('%', "%%");
        vec!["PermitLocalCommand=yes".into(), format!("LocalCommand=\"{exe}\" {} {}", askpass::READY[0], askpass::READY[1])]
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
        let m = s.master.lock().unwrap();
        let r = m.as_ref().ok_or("Sesi sudah tertutup")?.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
        r.map_err(|e| e.to_string())
    }
    pub fn close(&self, id: &str) {
        if let Ok(s) = self.get(id) { s.flow.close(); let _ = s.killer.lock().unwrap().kill(); s.kill_remote(); }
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
        if !s.up() { return Err("Belum tersambung ke server".into()) }
        let r = Arc::new(self.connect_sftp(&s).await?);
        *slot = Some(r.clone());
        Ok(r)
    }

    #[cfg(unix)]
    async fn connect_sftp(&self, s: &Session) -> Result<Remote, String> {
        let mut c = tokio::process::Command::new(platform::ssh());
        c.args(["-o", "ControlMaster=no", "-o", "BatchMode=yes", "-o"]).arg(format!("ControlPath={}", s.control.display()))
            .args(["-p", &s.server.port.to_string(), "-l", &s.server.user, "-s", "--", &s.server.host, "sftp"])
            .stderr(std::process::Stdio::null());
        Remote::connect(c, Duration::from_secs(20)).await
    }
    /// Login kedua dengan key yang sama. Password atau passphrase yang tadi berhasil dipakai sekali lagi lewat askpass.
    #[cfg(windows)]
    async fn connect_sftp(&self, s: &Session) -> Result<Remote, String> {
        let temp_key = s.control.with_extension("sftp.key");
        let key = prepare_key(&s.server, &temp_key)?;
        let mut c = platform::command(platform::ssh());
        c.args(ssh_args(&s.server, &[], key.as_deref(), true)).envs(self.askpass_env(&s.sftp_token)).stderr(std::process::Stdio::piped());
        // Bisa menunggu user menjawab pertanyaan login, jadi batas waktunya lebih longgar.
        let r = Remote::connect(c.into(), Duration::from_secs(200)).await;
        keys::remove_temp(&temp_key);
        r
    }
}

/// ssh.exe di dalam ConPTY keluar dengan exit(-1) untuk koneksi yang putus. Di Linux nilai itu terbaca 255.
fn normal_code(code: u32) -> u32 { if cfg!(windows) && code as i32 == -1 { 255 } else { code } }

/// Key dari Keychain ditulis ke `temp` dan harus dihapus setelah login. Key dari file diperiksa izinnya dulu.
fn prepare_key(server: &Server, temp: &Path) -> Result<Option<PathBuf>, String> {
    Ok(match server.auth {
        Auth::Password => None,
        Auth::Key if server.key_id.is_empty() => { check_key(&server.key_path)?; Some(expand(&server.key_path)) }
        Auth::Key => {
            let text = secrets::get(&keys::secret_id(&server.key_id))?.ok_or_else(|| format!("Isi key ini tidak ada di {}. Tambahkan lagi lewat Keychain.", secrets::PLACE))?;
            keys::write_temp(temp, &text)?;
            // ssh otomatis memakai certificate bernama <key>-cert.pub.
            if !server.certificate.is_empty() {
                if let Err(e) = keys::write_temp(&keys::cert_path(temp), &format!("{}\n", server.certificate)) { keys::remove_temp(temp); return Err(e) }
            }
            Some(temp.to_path_buf())
        }
    })
}

fn opt(v: &mut Vec<String>, o: String) { v.push("-o".into()); v.push(o) }

fn ssh_args(s: &Server, link: &[String], key: Option<&Path>, sftp: bool) -> Vec<String> {
    let mut a = vec![];
    // Dipakai tes otomatis supaya known_hosts milik user tidak ikut berubah.
    if let Ok(f) = std::env::var("TEMPEST_SSH_CONFIG") { a.extend(["-F".into(), f]) }
    for o in ["ConnectTimeout=15", "ServerAliveInterval=30", "ServerAliveCountMax=3", "StrictHostKeyChecking=ask", "NumberOfPasswordPrompts=3"] { opt(&mut a, o.into()) }
    for o in link { opt(&mut a, o.clone()) }
    match key {
        None => {
            opt(&mut a, "PubkeyAuthentication=no".into());
            opt(&mut a, "PreferredAuthentications=password,keyboard-interactive".into());
        }
        Some(k) => { opt(&mut a, "IdentitiesOnly=yes".into()); a.extend(["-i".into(), k.display().to_string()]) }
    }
    a.extend(["-p".into(), s.port.to_string(), "-l".into(), s.user.clone()]);
    if sftp { a.push("-s".into()) }
    a.extend(["--".into(), s.host.clone()]);
    if sftp { a.push("sftp".into()) }
    a
}

pub fn expand(p: &str) -> PathBuf {
    let rest = p.strip_prefix("~/").or_else(|| if cfg!(windows) { p.strip_prefix("~\\") } else { None });
    match (rest, dirs::home_dir()) { (Some(r), Some(h)) => h.join(r), _ => PathBuf::from(p) }
}

/// ssh menolak key yang bisa dibaca user lain; beri tahu sebelum mencoba.
fn check_key(path: &str) -> Result<(), String> {
    let p = expand(path);
    if platform::key_too_open(&p).map_err(|e| format!("File key {}: {e}", p.display()))? { return Err(format!("KEY_PERMISSION:{}", p.display())) }
    Ok(())
}

pub fn fix_key_permission(path: &str) -> Result<(), String> {
    platform::fix_key_permission(&expand(path)).map_err(|e| e.to_string())
}
