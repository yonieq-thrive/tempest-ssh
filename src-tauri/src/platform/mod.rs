//! Bagian yang berbeda antara Linux dan Windows: izin file, jalur askpass, folder runtime,
//! dan program ssh. Kode lain cukup memakai fungsi di sini.
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// `ssh-keygen` dari folder yang sama dengan `ssh`, supaya versinya cocok.
pub fn ssh_keygen() -> std::path::PathBuf {
    let ssh = ssh();
    match ssh.parent() { Some(d) if !d.as_os_str().is_empty() => d.join(KEYGEN), _ => KEYGEN.into() }
}
