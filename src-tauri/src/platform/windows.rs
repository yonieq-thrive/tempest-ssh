//! Windows: ACL pengganti chmod, named pipe pengganti unix socket, DPAPI, dan pencarian ssh.exe.
use std::{ffi::{c_void, OsStr, OsString}, fs, io, mem::{size_of, zeroed}, os::windows::{ffi::{OsStrExt, OsStringExt}, fs::OpenOptionsExt,
    io::FromRawHandle, process::CommandExt}, path::{Path, PathBuf}, process::Command, ptr::{null, null_mut}, sync::{Mutex, OnceLock}};
use windows_sys::Win32::{Foundation::*, Security::{Authorization::*, Cryptography::*, *}, Storage::FileSystem::*,
    System::{JobObjects::*, Pipes::*, Threading::*}};

pub(super) const KEYGEN: &str = "ssh-keygen.exe";
/// SSH_ASKPASS_REQUIRE ada sejak OpenSSH 8.4. Rilis OpenSSH for Windows pertama sesudahnya adalah 8.6.
const MIN_SSH: (u32, u32) = (8, 6);
/// Dari winnt.h; windows-sys menaruhnya di modul lain yang tidak dibutuhkan selain ini.
const ACCESS_ALLOWED_ACE_TYPE: u32 = 0;

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> { s.as_ref().encode_wide().chain([0]).collect() }
fn last() -> io::Error { io::Error::last_os_error() }
unsafe fn from_wide(p: *const u16) -> String {
    let mut n = 0;
    while *p.add(n) != 0 { n += 1 }
    String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
}

pub fn runtime_base() -> PathBuf { dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("tempest-ssh").join("run") }

/// Benar kalau `pid` masih berjalan dan programnya aplikasi ini juga. Nomor proses di Windows cepat dipakai ulang.
pub fn alive(pid: &OsStr) -> bool {
    let Some(pid) = pid.to_str().and_then(|p| p.parse::<u32>().ok()) else { return false };
    let Ok(me) = std::env::current_exe() else { return true };
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() { return false }
        let (mut code, mut buf, mut len) = (0u32, [0u16; 1024], 1024u32);
        let running = GetExitCodeProcess(h, &mut code) != 0 && code == STILL_ACTIVE as u32
            && QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(h);
        running && OsString::from_wide(&buf[..len as usize]).to_string_lossy().eq_ignore_ascii_case(&me.to_string_lossy())
    }
}

/// SID user yang menjalankan aplikasi, misalnya "S-1-5-21-…-1001".
fn user_sid() -> io::Result<&'static str> {
    static SID: OnceLock<String> = OnceLock::new();
    if let Some(s) = SID.get() { return Ok(s) }
    let sid = unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 { return Err(last()) }
        let mut len = 0;
        GetTokenInformation(token, TokenUser, null_mut(), 0, &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        let ok = GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), len, &mut len);
        CloseHandle(token);
        if ok == 0 { return Err(last()) }
        sid_string((*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid)?
    };
    Ok(SID.get_or_init(|| sid))
}
unsafe fn sid_string(sid: PSID) -> io::Result<String> {
    let mut s = null_mut();
    if ConvertSidToStringSidW(sid, &mut s) == 0 { return Err(last()) }
    let out = from_wide(s);
    LocalFree(s.cast());
    Ok(out)
}

struct Sd(PSECURITY_DESCRIPTOR);
impl Drop for Sd { fn drop(&mut self) { unsafe { LocalFree(self.0) }; } }
/// Hanya user ini (dan SYSTEM) yang punya akses; izin dari folder induk tidak diwarisi.
fn private_sd(dir: bool) -> io::Result<Sd> {
    let sid = user_sid()?;
    let i = if dir { "OICI" } else { "" };
    let sddl = wide(format!("O:{sid}D:P(A;{i};FA;;;{sid})(A;{i};FA;;;SY)"));
    let mut sd = null_mut();
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, null_mut()) } == 0 { return Err(last()) }
    Ok(Sd(sd))
}
fn protect(path: &Path, dir: bool) -> io::Result<()> {
    let sd = private_sd(dir)?;
    unsafe {
        let (mut present, mut defaulted, mut dacl, mut owner) = (0, 0, null_mut(), null_mut());
        GetSecurityDescriptorDacl(sd.0, &mut present, &mut dacl, &mut defaulted);
        GetSecurityDescriptorOwner(sd.0, &mut owner, &mut defaulted);
        let p = wide(path);
        let info = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
        // Mengganti pemilik bisa ditolak kalau file milik akun lain; izinnya tetap dirapikan.
        let mut r = SetNamedSecurityInfoW(p.as_ptr(), SE_FILE_OBJECT, info | OWNER_SECURITY_INFORMATION, owner, null_mut(), dacl, null());
        if r != 0 { r = SetNamedSecurityInfoW(p.as_ptr(), SE_FILE_OBJECT, info, null_mut(), null_mut(), dacl, null()) }
        if r != 0 { return Err(io::Error::from_raw_os_error(r as i32)) }
    }
    Ok(())
}

pub fn private_dir(p: &Path) -> io::Result<()> { fs::create_dir_all(p)?; protect(p, true) }

/// File baru yang sejak dibuat sudah hanya bisa dibuka user ini.
pub fn create_private(p: &Path, new: bool) -> io::Result<fs::File> {
    if !new { if let Err(e) = fs::remove_file(p) { if e.kind() != io::ErrorKind::NotFound { return Err(e) } } }
    let sd = private_sd(false)?;
    let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: 0 };
    let h = unsafe { CreateFileW(wide(p).as_ptr(), GENERIC_WRITE, 0, &sa, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, null_mut()) };
    if h == INVALID_HANDLE_VALUE { return Err(last()) }
    Ok(unsafe { fs::File::from_raw_handle(h) })
}

/// Aturan yang sama dengan ssh.exe: pemilik dan semua yang diberi akses hanya user ini, SYSTEM, atau Administrators.
pub fn key_too_open(path: &Path) -> io::Result<bool> {
    let me = user_sid()?;
    let trusted = |sid: PSID| unsafe { sid_string(sid) }.is_ok_and(|s| s == me || s == "S-1-5-18" || s == "S-1-5-32-544");
    unsafe {
        let (mut owner, mut dacl, mut sd) = (null_mut(), null_mut(), null_mut());
        let r = GetNamedSecurityInfoW(wide(path).as_ptr(), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner, null_mut(), &mut dacl, null_mut(), &mut sd);
        if r != 0 { return Err(io::Error::from_raw_os_error(r as i32)) }
        let _sd = Sd(sd);
        // DACL kosong (null) berarti semua orang boleh membuka.
        if !trusted(owner) || dacl.is_null() { return Ok(true) }
        for i in 0..(*dacl).AceCount as u32 {
            let mut ace = null_mut();
            if GetAce(dacl, i, &mut ace) == 0 { continue }
            let h = &*ace.cast::<ACE_HEADER>();
            if h.AceType as u32 != ACCESS_ALLOWED_ACE_TYPE || h.AceFlags as u32 & INHERIT_ONLY_ACE != 0 { continue }
            let a = &*ace.cast::<ACCESS_ALLOWED_ACE>();
            if a.Mask != 0 && !trusted((&a.SidStart as *const u32).cast_mut().cast()) { return Ok(true) }
        }
    }
    Ok(false)
}
pub fn fix_key_permission(p: &Path) -> io::Result<()> { protect(p, false) }

/// Jalur askpass: named pipe dengan nama acak yang hanya bisa dibuka user ini, dan tidak dari jaringan.
pub type Stream = fs::File;
pub struct Listener { name: Vec<u16>, next: Mutex<Option<usize>> }
impl Listener {
    pub fn bind(_dir: &Path) -> io::Result<(Self, OsString)> {
        let name = format!(r"\\.\pipe\tempest-ssh-{}-{}", std::process::id(), uuid::Uuid::new_v4().simple());
        let l = Self { name: wide(&name), next: Mutex::new(None) };
        // Instans pertama dibuat sekarang dengan FIRST_PIPE_INSTANCE, jadi nama ini pasti milik proses ini.
        *l.next.lock().unwrap() = Some(l.create(true)? as usize);
        Ok((l, name.into()))
    }
    fn create(&self, first: bool) -> io::Result<HANDLE> {
        let sd = private_sd(false)?;
        let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: 0 };
        let open = PIPE_ACCESS_DUPLEX | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
        let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
        let h = unsafe { CreateNamedPipeW(self.name.as_ptr(), open, mode, PIPE_UNLIMITED_INSTANCES, 8192, 8192, 0, &sa) };
        if h == INVALID_HANDLE_VALUE { Err(last()) } else { Ok(h) }
    }
    pub fn accept(&self) -> io::Result<Stream> {
        let h = match self.next.lock().unwrap().take() { Some(h) => h as HANDLE, None => self.create(false)? };
        let f = unsafe { fs::File::from_raw_handle(h) };
        if unsafe { ConnectNamedPipe(h, null_mut()) } == 0 {
            let e = last();
            if e.raw_os_error() != Some(ERROR_PIPE_CONNECTED as i32) { return Err(e) }
        }
        Ok(f)
    }
}
pub fn connect(addr: &OsStr) -> io::Result<Stream> {
    for _ in 0..50 {
        // SECURITY_IDENTIFICATION: server pipe tidak bisa memakai identitas helper ini.
        match fs::OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(addr) {
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => unsafe { WaitNamedPipeW(wide(addr).as_ptr(), 200); },
            r => return r,
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}
/// Pipe yang ditutup sebelum dibaca membuang isinya, jadi tunggu sampai helper membacanya.
pub fn finish(s: &Stream) { let _ = s.sync_all(); }

/// Program konsol dijalankan tanpa jendela, supaya tidak ada jendela hitam yang berkedip.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut c = Command::new(program);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// Proses ssh dimasukkan ke job yang ikut ditutup bersama aplikasi, termasuk kalau aplikasi crash.
pub fn adopt(pid: Option<u32>) {
    static JOB: OnceLock<usize> = OnceLock::new();
    let job = *JOB.get_or_init(|| unsafe {
        let j = CreateJobObjectW(null(), null());
        if j.is_null() { return 0 }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(j, JobObjectExtendedLimitInformation, (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(), size_of_val(&info) as u32);
        j as usize
    });
    let Some(pid) = pid.filter(|_| job != 0) else { return };
    unsafe {
        let p = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
        if !p.is_null() { AssignProcessToJobObject(job as HANDLE, p); CloseHandle(p); }
    }
}

struct Ssh { path: PathBuf, problem: Option<String> }
fn found() -> &'static Ssh { static S: OnceLock<Ssh> = OnceLock::new(); S.get_or_init(find_ssh) }
pub fn ssh() -> &'static Path { &found().path }
pub fn ssh_problem() -> Option<String> { found().problem.clone() }

/// "OpenSSH_for_Windows_9.5p2, LibreSSL 3.8.2" -> (9, 5). Build lain (Git, MSYS, Cygwin) tidak dipakai.
fn parse_version(v: &str) -> Option<(u32, u32)> {
    let v = v.trim().strip_prefix("OpenSSH_for_Windows_")?;
    let mut n = v.split(|c: char| !c.is_ascii_digit()).map(|x| x.parse().ok());
    Some((n.next()??, n.next()??))
}

/// Mencari ssh.exe di PATH lalu di folder bawaan Windows, dan memakai yang pertama memenuhi syarat.
fn find_ssh() -> Ssh {
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    if let Some(r) = std::env::var_os("SystemRoot") { dirs.push(Path::new(&r).join(r"System32\OpenSSH")) }
    let mut old = None;
    let mut other = None;
    for p in dirs.into_iter().map(|d| d.join("ssh.exe")).filter(|p| p.is_file()) {
        let out = command(&p).arg("-V").output().map(|o| String::from_utf8_lossy(&o.stderr).into_owned()).unwrap_or_default();
        match parse_version(&out) {
            Some(v) if v >= MIN_SSH => return Ssh { path: p, problem: None },
            Some(v) => { old.get_or_insert(format!("{}.{}", v.0, v.1)); }
            None => { other.get_or_insert(p); }
        }
    }
    let how = "Pasang OpenSSH for Windows terbaru dengan perintah \"winget install Microsoft.OpenSSH.Preview\" (atau dari github.com/PowerShell/Win32-OpenSSH/releases), lalu buka ulang Tempest SSH.";
    let problem = match (old, other) {
        (Some(v), _) => format!("OpenSSH di Windows ini versi {v}, sedangkan Tempest SSH butuh versi {}.{} atau lebih baru. {how}", MIN_SSH.0, MIN_SSH.1),
        (None, Some(p)) => format!("ssh yang ditemukan ({}) bukan OpenSSH for Windows. {how}", p.display()),
        (None, None) => format!("Program ssh tidak ditemukan. {how}"),
    };
    Ssh { path: "ssh.exe".into(), problem: Some(problem) }
}

/// Daftar drive untuk panel Laptop, misalnya ["C:", "D:"].
pub fn drives() -> Vec<String> {
    let m = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|i| m & (1 << i) != 0).map(|i| format!("{}:", (b'A' + i) as char)).collect()
}
pub fn hidden(m: &fs::Metadata) -> bool { use std::os::windows::fs::MetadataExt; m.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0 }

/// DPAPI: hanya akun Windows ini yang bisa membuka hasilnya. `label` ikut dikunci, jadi file tidak bisa ditukar.
pub fn seal(data: &[u8], label: &str) -> io::Result<Vec<u8>> { dpapi(data, label, true) }
pub fn unseal(data: &[u8], label: &str) -> io::Result<Vec<u8>> { dpapi(data, label, false) }
fn dpapi(data: &[u8], label: &str, seal: bool) -> io::Result<Vec<u8>> {
    let entropy = format!("tempest-ssh\0{label}");
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() };
    let extra = CRYPT_INTEGER_BLOB { cbData: entropy.len() as u32, pbData: entropy.as_ptr().cast_mut() };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    let ok = unsafe {
        if seal { CryptProtectData(&input, null(), &extra, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out) }
        else { CryptUnprotectData(&input, null_mut(), &extra, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out) }
    };
    if ok == 0 { return Err(last()) }
    let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
    unsafe { LocalFree(out.pbData.cast::<c_void>()) };
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_ssh_version() {
        assert_eq!(parse_version("OpenSSH_for_Windows_9.5p2, LibreSSL 3.8.2\r\n"), Some((9, 5)));
        assert_eq!(parse_version("OpenSSH_for_Windows_8.1p1, LibreSSL 3.0.2"), Some((8, 1)));
        assert_eq!(parse_version("OpenSSH_9.8p1, OpenSSL 3.2.2 4 Jun 2024"), None, "ssh dari Git/MSYS");
        assert!((8, 1) < MIN_SSH && (9, 5) >= MIN_SSH && (10, 0) >= MIN_SSH);
    }
    #[test]
    fn private_files_and_dpapi() {
        let d = std::env::temp_dir().join(format!("tempest-acl-{}", uuid::Uuid::new_v4()));
        private_dir(&d).unwrap();
        let f = d.join("x.key");
        use std::io::Write;
        create_private(&f, true).unwrap().write_all(b"rahasia").unwrap();
        assert!(create_private(&f, true).is_err(), "create_new harus gagal kalau sudah ada");
        assert!(!key_too_open(&f).unwrap());
        assert_eq!(fs::read(&f).unwrap(), b"rahasia");
        let sealed = seal(b"isi key", "a").unwrap();
        assert_eq!(unseal(&sealed, "a").unwrap(), b"isi key");
        assert!(unseal(&sealed, "b").is_err(), "label lain tidak boleh bisa membuka");
        fs::remove_dir_all(&d).unwrap();
    }
}
