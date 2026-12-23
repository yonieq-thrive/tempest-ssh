//! ssh menanyakan password lewat program SSH_ASKPASS. Program itu adalah binary ini sendiri,
//! yang meneruskan pertanyaannya ke aplikasi lewat unix socket.
use serde::{Deserialize, Serialize};
use std::{io::{BufRead, BufReader, Write}, os::unix::net::UnixStream};

pub const ENV_SOCK: &str = "TEMPEST_ASKPASS_SOCK";
/// Jawaban langsung, dipakai saat memeriksa key dengan ssh-keygen.
pub const ENV_ANSWER: &str = "TEMPEST_ASKPASS_ANSWER";
pub const ENV_TOKEN: &str = "TEMPEST_ASKPASS_TOKEN";

#[derive(Serialize, Deserialize)]
pub struct Request { pub token: String, pub prompt: String }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind { HostKey, Password, Passphrase, Other }

pub fn classify(prompt: &str, user: &str, host: &str) -> Kind {
    if prompt.contains("(yes/no") { return Kind::HostKey }
    // Pertanyaan dari server selalu diawali "(user@host)", jadi server tidak bisa memancing passphrase.
    if prompt.starts_with("Enter passphrase for key '") { return Kind::Passphrase }
    let p = prompt.to_lowercase();
    // Password tersimpan hanya diberikan kalau pertanyaannya memang untuk user@host ini.
    if p.contains("password") && prompt.contains(&format!("{user}@{host}")) { Kind::Password } else { Kind::Other }
}

/// Mode askpass: mengembalikan exit code. Dipanggil oleh ssh, bukan oleh user.
pub fn run_helper() -> i32 {
    if let Ok(a) = std::env::var(ENV_ANSWER) { println!("{a}"); return 0 }
    let ask = || -> Option<String> {
        let mut s = UnixStream::connect(std::env::var_os(ENV_SOCK)?).ok()?;
        let req = Request { token: std::env::var(ENV_TOKEN).ok()?, prompt: std::env::args().nth(1).unwrap_or_default() };
        writeln!(s, "{}", serde_json::to_string(&req).ok()?).ok()?;
        let mut line = String::new();
        BufReader::new(s).read_line(&mut line).ok()?;
        serde_json::from_str::<Option<String>>(&line).ok()?
    };
    match ask() { Some(a) => { println!("{a}"); 0 } None => 1 }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn secrets_only_for_the_right_question() {
        let c = |p| classify(p, "deploy", "10.0.0.5");
        assert_eq!(c("deploy@10.0.0.5's password: "), Kind::Password);
        assert_eq!(c("(deploy@10.0.0.5) Password: "), Kind::Password);
        assert_eq!(c("lain@10.0.0.9's password: "), Kind::Other);
        assert_eq!(c("Enter passphrase for key '/run/x': "), Kind::Passphrase);
        assert_eq!(c("(deploy@10.0.0.5) Enter passphrase for key '/run/x': "), Kind::Other);
    }
}
