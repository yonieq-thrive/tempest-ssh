use std::{ffi::OsStr, fs, io, os::unix::{fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt}, net::{UnixListener, UnixStream}},
    path::{Path, PathBuf}, process::Command};

pub(super) const KEYGEN: &str = "ssh-keygen";

pub fn runtime_base() -> PathBuf { dirs::runtime_dir().unwrap_or_else(std::env::temp_dir).join("tempest-ssh") }
/// Folder runtime milik proses yang sudah tidak ada boleh dihapus.
pub fn alive(pid: &OsStr) -> bool { Path::new("/proc").join(pid).exists() }

pub fn private_dir(p: &Path) -> io::Result<()> { fs::DirBuilder::new().recursive(true).mode(0o700).create(p) }
/// `new`: gagal kalau file sudah ada. Kalau tidak, isinya ditimpa.
pub fn create_private(p: &Path, new: bool) -> io::Result<fs::File> {
    let mut o = fs::OpenOptions::new();
    o.write(true).mode(0o600);
    if new { o.create_new(true) } else { o.create(true).truncate(true) };
    o.open(p)
}

/// ssh menolak key yang bisa dibaca user lain.
pub fn key_too_open(p: &Path) -> io::Result<bool> { Ok(fs::metadata(p)?.permissions().mode() & 0o077 != 0) }
pub fn fix_key_permission(p: &Path) -> io::Result<()> { fs::set_permissions(p, fs::Permissions::from_mode(0o600)) }

/// Jalur askpass: unix socket di folder runtime yang hanya bisa dibuka pemiliknya.
pub type Stream = UnixStream;
pub struct Listener(UnixListener);
impl Listener {
    pub fn bind(dir: &Path) -> io::Result<(Self, std::ffi::OsString)> {
        let p = dir.join("ask");
        Ok((Self(UnixListener::bind(&p)?), p.into()))
    }
    pub fn accept(&self) -> io::Result<Stream> { self.0.accept().map(|(s, _)| s) }
}
pub fn connect(addr: &OsStr) -> io::Result<Stream> { UnixStream::connect(addr) }
/// Memastikan balasan sudah terkirim sebelum koneksi ditutup.
pub fn finish(_: &Stream) {}

pub fn command(program: impl AsRef<OsStr>) -> Command { Command::new(program) }
pub fn ssh() -> &'static Path { Path::new("ssh") }
/// Alasan ssh tidak bisa dipakai, kalau ada.
pub fn ssh_problem() -> Option<String> { None }
/// Di Windows, proses anak didaftarkan supaya ikut berhenti saat aplikasi ditutup.
pub fn adopt(_pid: Option<u32>) {}
