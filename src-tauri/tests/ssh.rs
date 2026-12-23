//! Tes ke server SSH asli. Jalankan tests/server.sh dulu.
use std::{fs, path::PathBuf, sync::{mpsc, Arc, Mutex}, time::Duration};
use tempest_ssh::{askpass::Kind, keys, secrets, session::{Emit, Event, Manager}, sftp::Transfers, store::{Auth, Server}};

const PASS: &str = "rahasia 123";
struct T { m: Arc<Manager>, ev: mpsc::Receiver<Event>, emit: Emit, out: Arc<Mutex<Vec<u8>>>, dir: PathBuf }

fn base() -> PathBuf { std::env::temp_dir().join("tempest-test") }
fn setup(name: &str) -> T {
    // Tiap tes punya known_hosts sendiri, jadi pertanyaan host key selalu muncul.
    let dir = base().join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    std::env::set_var("TEMPEST_SSH_CONFIG", base().join("config"));
    let (tx, ev) = mpsc::channel();
    let tx = Mutex::new(tx);
    let emit: Emit = Arc::new(move |e| { let _ = tx.lock().unwrap().send(e); });
    let m = Manager::new(dir.join("run"), env!("CARGO_BIN_EXE_tempest-ssh").into(), emit.clone()).unwrap();
    T { m, ev, emit, out: Default::default(), dir }
}
fn server(id: &str, auth: Auth) -> Server {
    Server { id: format!("test-{id}"), name: id.into(), host: "127.0.0.1".into(), port: 22022, user: "tester".into(), auth,
        key_path: base().join("key.pem").display().to_string(), ..Default::default() }
}
impl T {
    fn open(&self, s: Server) {
        let o = self.out.clone();
        self.m.open("sesi0001".into(), s, 80, 24, Box::new(move |b| o.lock().unwrap().extend(b))).unwrap();
    }
    fn next(&self) -> Event {
        loop { match self.ev.recv_timeout(Duration::from_secs(20)).expect("tidak ada kejadian") { Event::Transfer(_) => {} e => return e } }
    }
    /// Menjawab host key kalau ditanya, lalu mengembalikan kejadian berikutnya.
    fn after_hostkey(&self) -> Event {
        match self.next() {
            Event::Prompt { id, kind: Kind::HostKey, text, .. } => { assert!(text.contains("SHA256:")); self.m.answer_prompt(&id, Some("yes".into())); self.next() }
            e => e,
        }
    }
    fn wait_output(&self, s: &str) {
        for _ in 0..100 { if String::from_utf8_lossy(&self.out.lock().unwrap()).contains(s) { return } std::thread::sleep(Duration::from_millis(50)) }
        panic!("output tidak muncul: {}", String::from_utf8_lossy(&self.out.lock().unwrap()));
    }
}

#[test] #[ignore]
fn password_wrong_then_right_then_saved() {
    let t = setup("password");
    let s = server("password", Auth::Password);
    secrets::set(&s.id, "salah").unwrap();
    t.open(s.clone());
    // Password tersimpan salah: user harus ditanya, bukan dicoba terus.
    let Event::Prompt { id, kind: Kind::Password, retry: true, .. } = t.after_hostkey() else { panic!() };
    t.m.answer_prompt(&id, Some(PASS.into()));
    assert!(matches!(t.next(), Event::Ready { .. }));
    t.m.write("sesi0001", b"echo hasil-$((40+2)); exit 7\n").unwrap();
    t.wait_output("hasil-42");
    assert!(matches!(t.next(), Event::Closed { code: 7, connected: true, .. }));

    secrets::set(&s.id, PASS).unwrap();
    t.open(s.clone());
    assert!(matches!(t.next(), Event::Ready { .. }), "password tersimpan harus langsung masuk");
    t.m.close("sesi0001");
    assert!(matches!(t.next(), Event::Closed { .. }));
    secrets::delete(&s.id).unwrap();
}

#[test] #[ignore]
fn cancel_prompt_and_unreachable() {
    let t = setup("cancel");
    t.open(server("cancel", Auth::Password));
    let mut e = t.after_hostkey();
    while let Event::Prompt { id, .. } = e { t.m.answer_prompt(&id, None); e = t.next() }
    assert!(matches!(e, Event::Closed { code: 255, connected: false, .. }));
    t.open(Server { port: 1, ..server("mati", Auth::Password) });
    assert!(matches!(t.next(), Event::Closed { connected: false, .. }));
    t.wait_output("refused");
    assert!(t.m.open("x".into(), Server { host: "-oProxyCommand=id".into(), ..server("x", Auth::Password) }, 80, 24, Box::new(|_| {})).is_err());
}

#[test] #[ignore]
fn key_login_and_flow_control() {
    let t = setup("key");
    t.open(server("key", Auth::Key));
    assert!(matches!(t.after_hostkey(), Event::Ready { .. }));
    t.m.resize("sesi0001", 132, 43).unwrap();
    t.m.write("sesi0001", b"stty size\n").unwrap();
    t.wait_output("43 132");
    // Tanpa ack, output harus berhenti di sekitar 1 MB.
    t.m.write("sesi0001", b"head -c 5000000 /dev/zero | tr '\\0' x\n").unwrap();
    std::thread::sleep(Duration::from_secs(2));
    let n = t.out.lock().unwrap().len();
    assert!((1 << 20..1_200_000).contains(&n), "{n}");
    t.m.ack("sesi0001", 10_000_000);
    std::thread::sleep(Duration::from_millis(500));
    assert!(t.out.lock().unwrap().len() > n);
    t.m.close("sesi0001");
    assert!(matches!(t.next(), Event::Closed { .. }), "tab harus bisa ditutup walau output tertahan");
}

#[test] #[ignore]
fn sftp_roundtrip() {
    let t = setup("sftp");
    t.open(server("sftp", Auth::Key));
    assert!(matches!(t.after_hostkey(), Event::Ready { .. }));
    let src = t.dir.join("src/folder ujian");
    fs::create_dir_all(src.join("dalam/kosong")).unwrap();
    let big: Vec<u8> = (0..20_000_003u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
    fs::write(src.join("besar 'x\" $(id).bin"), &big).unwrap();
    fs::write(src.join("dalam/kecil.txt"), "halo é").unwrap();
    fs::write(src.join("nol"), "").unwrap();
    std::os::unix::fs::symlink("..", src.join("putar")).unwrap();
    let back = t.dir.join("back");
    fs::create_dir_all(&back).unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let r = t.m.remote("sesi0001").await.unwrap();
        let home = r.home().await.unwrap();
        let _ = r.delete(&format!("{home}/folder ujian")).await;
        let tr = Transfers::default();
        let t0 = std::time::Instant::now();
        tr.run("u".into(), "s".into(), r.clone(), true, src.display().to_string(), home.clone(), t.emit.clone()).await;
        let remote = format!("{home}/folder ujian");
        let names: Vec<_> = r.list(&remote).await.unwrap().into_iter().map(|e| (e.name, e.dir, e.size)).collect();
        assert_eq!(names, [("dalam".to_string(), true, names[0].2), ("besar 'x\" $(id).bin".into(), false, big.len() as u64), ("nol".into(), false, 0)]);
        tr.run("d".into(), "s".into(), r.clone(), false, remote.clone(), back.display().to_string(), t.emit.clone()).await;
        eprintln!("unggah+unduh 2x20MB: {:?}", t0.elapsed());
        let b = back.join("folder ujian");
        assert!(fs::read(b.join("besar 'x\" $(id).bin")).unwrap() == big);
        assert_eq!(fs::read_to_string(b.join("dalam/kecil.txt")).unwrap(), "halo é");
        assert!(b.join("dalam/kosong").is_dir() && b.join("nol").exists() && !b.join("putar").exists());
        assert!(!b.join("nol.part").exists());

        r.rename(&remote, &format!("{home}/baru")).await.unwrap();
        r.mkdir(&remote).await.unwrap();
        assert!(r.rename(&format!("{home}/baru"), &remote).await.is_err(), "tidak boleh menimpa");
        r.delete(&format!("{home}/baru")).await.unwrap();
        r.delete(&remote).await.unwrap();
        assert!(r.list(&remote).await.is_err());
        tr.run("p".into(), "s".into(), r.clone(), true, src.join("nol").display().to_string(), "/etc".into(), t.emit.clone()).await;
    });
    let mut states = vec![];
    while let Ok(Event::Transfer(p)) = t.ev.try_recv() { if p.state != "running" { states.push((p.id, p.state, p.done == p.total, p.error)) } }
    assert_eq!(states[0], ("u".into(), "done", true, "".into()));
    assert_eq!(states[1], ("d".into(), "done", true, "".into()));
    assert!(states[2].1 == "failed" && states[2].3.contains("Izin ditolak"), "{:?}", states[2]);
    t.m.close_all();
}

#[test] #[ignore]
fn keychain_with_passphrase() {
    let t = setup("keychain");
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_tempest-ssh"));
    // Key yang sama dengan yang dikenal server, tapi dikunci passphrase.
    let locked = t.dir.join("locked.pem");
    fs::copy(base().join("key.pem"), &locked).unwrap();
    assert!(std::process::Command::new("ssh-keygen").args(["-q", "-p", "-P", "", "-N", "buka pintu", "-f"]).arg(&locked).stdout(std::process::Stdio::null()).status().unwrap().success());
    let text = keys::normalize(&fs::read_to_string(&locked).unwrap()).unwrap();
    assert_eq!(keys::inspect(&text, "", t.m.dir(), &exe).unwrap_err(), "PASSPHRASE");
    assert_eq!(keys::inspect(&text, "keliru", t.m.dir(), &exe).unwrap_err(), "Passphrase salah");
    let k = keys::inspect(&text, "buka pintu", t.m.dir(), &exe).unwrap();
    assert!(k.encrypted && k.kind == "ED25519" && k.fingerprint.starts_with("SHA256:"));
    assert!(fs::read_to_string(base().join("key.pem.pub")).unwrap().starts_with(&k.public));
    let new = keys::generate(t.m.dir(), &exe).unwrap();
    assert!(!keys::inspect(&keys::normalize(&new).unwrap(), "", t.m.dir(), &exe).unwrap().encrypted);
    assert_eq!(fs::read_dir(t.m.dir()).unwrap().count(), 1, "hanya socket askpass yang boleh tersisa");

    secrets::set(&keys::secret_id("tes"), &text).unwrap();
    let s = Server { key_id: "tes".into(), key_path: String::new(), ..server("keychain", Auth::Key) };
    t.open(s.clone());
    let Event::Prompt { id, kind: Kind::Passphrase, retry: false, .. } = t.after_hostkey() else { panic!() };
    t.m.answer_prompt(&id, Some("buka pintu".into()));
    assert!(matches!(t.next(), Event::Ready { .. }));
    assert!(!t.m.dir().join("sesi0001.key").exists(), "key sementara harus sudah dihapus");
    t.m.close("sesi0001");
    assert!(matches!(t.next(), Event::Closed { .. }));

    secrets::set(&keys::passphrase_id("tes"), "buka pintu").unwrap();
    t.open(s);
    assert!(matches!(t.next(), Event::Ready { .. }), "passphrase tersimpan harus langsung dipakai");
    keys::forget("tes").unwrap();
    t.m.close_all();
}

#[test] #[ignore]
fn login_with_certificate() {
    let t = setup("cert");
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_tempest-ssh"));
    let key = keys::read_file(&base().join("signed.pem")).unwrap();
    assert!(key.certificate.is_empty() && key.key.contains("PRIVATE KEY"));
    let cert = keys::read_file(&base().join("signed-cert.pub")).unwrap();
    assert!(cert.key.is_empty());
    let info = keys::inspect(&key.key, "", t.m.dir(), &exe).unwrap();
    let (cert, until) = keys::check_cert(&cert.certificate, &info.fingerprint, t.m.dir(), &exe).unwrap();
    assert!(until.starts_with("20"), "{until}");
    let other = keys::inspect(&keys::generate(t.m.dir(), &exe).unwrap(), "", t.m.dir(), &exe).unwrap();
    assert!(keys::check_cert(&cert, &other.fingerprint, t.m.dir(), &exe).unwrap_err().contains("bukan pasangan"));

    secrets::set(&keys::secret_id("tes-cert"), &key.key).unwrap();
    let s = Server { key_id: "tes-cert".into(), key_path: String::new(), certificate: cert, ..server("cert", Auth::Key) };
    t.open(s.clone());
    assert!(matches!(t.after_hostkey(), Event::Ready { .. }), "certificate harus diterima");
    assert_eq!(fs::read_dir(t.m.dir()).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().contains(".key")).count(), 0);
    t.m.close("sesi0001");
    assert!(matches!(t.next(), Event::Closed { .. }));
    t.open(Server { certificate: String::new(), ..s });
    // Key-nya ditolak, jadi server beralih menanyakan password.
    assert!(matches!(t.next(), Event::Prompt { kind: Kind::Password, .. }), "tanpa certificate key harus ditolak");
    t.m.close_all();
    keys::forget("tes-cert").unwrap();
}
