pub mod askpass;
pub mod backup;
pub mod keys;
pub mod platform;
pub mod secrets;
pub mod session;
pub mod sftp;
pub mod store;

use keys::{Key, Keychain};
use serde::Deserialize;
use session::{Event, Manager};
use std::{path::PathBuf, sync::{Arc, Mutex}};
use store::{Server, Store};
use tauri::{ipc::{Channel, InvokeResponseBody}, Emitter, Manager as _, State};

type R<T> = Result<T, String>;
struct App { store: Mutex<Store>, keychain: Mutex<Keychain>, sessions: Arc<Manager>, transfers: Arc<sftp::Transfers>, emit: session::Emit, import: Mutex<Option<backup::Plan>> }

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> R<T> + Send + 'static) -> R<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn servers(app: State<App>) -> Vec<Server> { app.store.lock().unwrap().list().to_vec() }

#[derive(Deserialize)]
struct Save { server: Server, password: Option<String> }

/// Password: None = jangan diubah, "" = hapus.
#[tauri::command]
async fn save_servers(app: State<'_, App>, items: Vec<Save>) -> R<()> {
    let mut list = vec![];
    let mut passwords = vec![];
    for mut i in items {
        if i.server.id.is_empty() { i.server.id = uuid::Uuid::new_v4().to_string() }
        i.server.validate().map_err(|e| format!("{}: {e}", i.server.name))?;
        if let Some(p) = i.password { passwords.push((i.server.id.clone(), p)) }
        list.push(i.server);
    }
    blocking(move || {
        for (id, p) in passwords { if p.is_empty() { secrets::delete(&id)? } else { secrets::set(&id, &p)? } }
        Ok(())
    }).await?;
    app.store.lock().unwrap().put(list)
}

#[tauri::command]
async fn delete_server(app: State<'_, App>, id: String) -> R<()> {
    let key = id.clone();
    blocking(move || { secrets::delete(&key)?; secrets::delete(&format!("{key}:passphrase")) }).await?;
    app.store.lock().unwrap().remove(&id)
}

#[tauri::command]
fn keys(app: State<App>) -> Vec<Key> { app.keychain.lock().unwrap().list().to_vec() }

#[derive(Deserialize)]
#[serde(tag = "from", rename_all = "lowercase")]
enum Source { Text { text: String }, New }

/// Gagal dengan "PASSPHRASE" kalau key terkunci dan passphrase belum diisi.
#[tauri::command]
async fn add_key(app: State<'_, App>, name: String, source: Source, certificate: String, passphrase: String) -> R<Key> {
    if name.trim().is_empty() { return Err("Label wajib diisi".into()) }
    let m = app.sessions.clone();
    let generated = matches!(source, Source::New);
    let (mut key, text, passphrase) = blocking(move || {
        let raw = match source {
            Source::Text { text } => text,
            Source::New => keys::generate(m.dir(), m.exe())?,
        };
        let text = keys::normalize(&raw)?;
        let mut key = keys::inspect(&text, &passphrase, m.dir(), m.exe())?;
        (key.certificate, key.cert_until) = keys::check_cert(&certificate, &key.fingerprint, m.dir(), m.exe())?;
        Ok((key, text, passphrase))
    }).await?;
    app.keychain.lock().unwrap().check_new(&key)?;
    key.id = uuid::Uuid::new_v4().to_string();
    key.name = name.trim().into();
    key.generated = generated;
    key.created = now();
    let (id, encrypted) = (key.id.clone(), key.encrypted);
    blocking(move || {
        secrets::set(&keys::secret_id(&id), &text)?;
        if encrypted { secrets::set(&keys::passphrase_id(&id), &passphrase)? }
        Ok(())
    }).await?;
    app.keychain.lock().unwrap().add(key.clone())?;
    Ok(key)
}
#[tauri::command]
async fn read_key_file(path: String) -> R<keys::Dropped> { blocking(move || keys::read_file(&session::expand(&path))).await }
#[tauri::command]
async fn update_key(app: State<'_, App>, id: String, name: String, certificate: String) -> R<()> {
    let m = app.sessions.clone();
    let fp = app.keychain.lock().unwrap().list().iter().find(|k| k.id == id).ok_or("Key tidak ditemukan")?.fingerprint.clone();
    let cert = blocking(move || keys::check_cert(&certificate, &fp, m.dir(), m.exe())).await?;
    app.keychain.lock().unwrap().update(&id, &name, cert)
}
#[tauri::command]
fn apply_key(app: State<App>, id: String, servers: Vec<String>) -> R<()> {
    if !app.keychain.lock().unwrap().list().iter().any(|k| k.id == id) { return Err("Key tidak ditemukan".into()) }
    app.store.lock().unwrap().apply_key(&id, &servers)
}
/// Server yang memakai key ini kembali ke login password.
#[tauri::command]
async fn delete_key(app: State<'_, App>, id: String) -> R<()> {
    app.store.lock().unwrap().apply_key(&id, &[])?;
    let k = id.clone();
    blocking(move || keys::forget(&k)).await?;
    app.keychain.lock().unwrap().remove(&id)
}
fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

#[tauri::command]
async fn save_password(id: String, password: String) -> R<()> { blocking(move || secrets::set(&id, &password)).await }

#[tauri::command]
fn fix_key_permission(path: String) -> R<()> { session::fix_key_permission(&path) }

#[tauri::command]
async fn open_session(app: State<'_, App>, id: String, server_id: String, cols: u16, rows: u16, output: Channel<InvokeResponseBody>) -> R<()> {
    let mut s = app.store.lock().unwrap().get(&server_id).ok_or("Server tidak ditemukan")?;
    let (m, mut server) = (app.sessions.clone(), s.clone());
    if let Some(k) = app.keychain.lock().unwrap().list().iter().find(|k| k.id == s.key_id) { server.certificate = k.certificate.clone() }
    blocking(move || m.open(id, server, cols, rows, Box::new(move |b| { let _ = output.send(InvokeResponseBody::Raw(b)); }))).await?;
    s.last_used = now();
    app.store.lock().unwrap().put(vec![s])
}

#[tauri::command]
fn write_session(app: State<App>, id: String, data: String) -> R<()> { app.sessions.write(&id, data.as_bytes()) }
#[tauri::command]
fn ack_session(app: State<App>, id: String, bytes: usize) { app.sessions.ack(&id, bytes) }
#[tauri::command]
fn resize_session(app: State<App>, id: String, cols: u16, rows: u16) -> R<()> { app.sessions.resize(&id, cols, rows) }
#[tauri::command]
fn close_session(app: State<App>, id: String) { app.sessions.close(&id) }
#[tauri::command]
fn answer_prompt(app: State<App>, id: String, value: Option<String>) { app.sessions.answer_prompt(&id, value) }

/// Dipanggil saat aplikasi dibuka: pesan yang jelas kalau ssh di laptop ini tidak bisa dipakai.
#[tauri::command]
async fn check_ssh() -> Option<String> { tauri::async_runtime::spawn_blocking(platform::ssh_problem).await.ok().flatten() }

#[tauri::command]
fn local_home() -> String { dirs::home_dir().unwrap_or_else(|| PathBuf::from("/")).display().to_string() }
#[tauri::command]
async fn list_local(path: String) -> R<Vec<sftp::Entry>> { sftp::list_local(&path).await }
#[tauri::command]
async fn remote_home(app: State<'_, App>, session: String) -> R<String> { app.sessions.remote(&session).await?.home().await }
#[tauri::command]
async fn list_remote(app: State<'_, App>, session: String, path: String) -> R<Vec<sftp::Entry>> { app.sessions.remote(&session).await?.list(&path).await }
#[tauri::command]
async fn mkdir_remote(app: State<'_, App>, session: String, path: String) -> R<()> { app.sessions.remote(&session).await?.mkdir(&path).await }
#[tauri::command]
async fn rename_remote(app: State<'_, App>, session: String, from: String, to: String) -> R<()> { app.sessions.remote(&session).await?.rename(&from, &to).await }
#[tauri::command]
async fn delete_remote(app: State<'_, App>, session: String, path: String) -> R<()> { app.sessions.remote(&session).await?.delete(&path).await }

#[tauri::command]
async fn transfer(app: State<'_, App>, id: String, session: String, upload: bool, from: String, to_dir: String) -> R<()> {
    let remote = app.sessions.remote(&session).await?;
    app.transfers.run(id, session, remote, upload, from, to_dir, app.emit.clone()).await;
    Ok(())
}
#[tauri::command]
fn cancel_transfer(app: State<App>, id: String) { app.transfers.cancel(&id) }

/// Tanpa password, data rahasia tidak ikut diekspor.
#[tauri::command]
async fn export_backup(app: State<'_, App>, path: String, password: Option<String>, settings: serde_json::Value) -> R<backup::Exported> {
    let (servers, keys) = (app.store.lock().unwrap().list().to_vec(), app.keychain.lock().unwrap().list().to_vec());
    blocking(move || {
        let (data, warnings) = backup::collect(servers, keys, settings, password.is_some(), &secrets::get)?;
        backup::export(&path, data, warnings, password.as_deref(), now())
    }).await
}
#[tauri::command]
async fn inspect_backup(path: String) -> R<backup::Info> { blocking(move || backup::info(&backup::read(path.as_ref())?)).await }
/// Memeriksa seluruh isi file tanpa mengubah apa pun. Hasilnya disimpan sampai apply_backup atau discard_backup.
#[tauri::command]
async fn open_backup(app: State<'_, App>, path: String, password: String) -> R<backup::Preview> {
    let (servers, keys, m) = (app.store.lock().unwrap().list().to_vec(), app.keychain.lock().unwrap().list().to_vec(), app.sessions.clone());
    let plan = blocking(move || {
        let data = backup::decode(&backup::read(path.as_ref())?, &password)?;
        backup::plan(data, &servers, &keys, &secrets::get, &|t, p| keys::inspect(t, p, m.dir(), m.exe()), &|c, f| keys::check_cert(c, f, m.dir(), m.exe()))
    }).await?;
    let preview = plan.preview();
    *app.import.lock().unwrap() = Some(plan);
    Ok(preview)
}
#[tauri::command]
async fn apply_backup(h: tauri::AppHandle, replace: std::collections::HashSet<String>, progress: Channel<backup::Progress>) -> R<backup::Summary> {
    blocking(move || {
        let app = h.state::<App>();
        let plan = app.import.lock().unwrap().take().ok_or("Tidak ada impor yang sedang berjalan")?;
        backup::apply(plan, &replace, &app.store, &app.keychain, &|p| { let _ = progress.send(p); })
    }).await
}
#[tauri::command]
fn discard_backup(app: State<App>) { app.import.lock().unwrap().take(); }

/// Folder runtime per proses, jadi dua jendela aplikasi tidak saling mengganggu.
/// Sisa sesi lama (misalnya key sementara setelah aplikasi crash) dibersihkan di sini.
fn runtime_dir() -> PathBuf {
    let base = platform::runtime_base();
    for e in std::fs::read_dir(&base).into_iter().flatten().flatten() {
        if !platform::alive(&e.file_name()) { let _ = std::fs::remove_dir_all(e.path()); }
    }
    base.join(std::process::id().to_string())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|a| {
            let h = a.handle().clone();
            let emit: session::Emit = Arc::new(move |e: Event| { let _ = h.emit("tempest", e); });
            let conf = dirs::config_dir().ok_or("Folder config tidak ditemukan")?.join("tempest-ssh");
            a.manage(App {
                store: Mutex::new(Store::open(conf.join("servers.json"))?),
                keychain: Mutex::new(Keychain::open(conf.join("keys.json"))?),
                sessions: Manager::new(runtime_dir(), std::env::current_exe()?, emit.clone())?,
                transfers: Default::default(), emit, import: Default::default(),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![check_ssh, servers, save_servers, delete_server, save_password, keys, add_key, read_key_file, update_key, apply_key, delete_key, fix_key_permission,
            open_session, write_session, ack_session, resize_session, close_session, answer_prompt,
            local_home, list_local, remote_home, list_remote, mkdir_remote, rename_remote, delete_remote, transfer, cancel_transfer,
            export_backup, inspect_backup, open_backup, apply_backup, discard_backup])
        .build(tauri::generate_context!())
        .expect("gagal membuka aplikasi")
        .run(|h, e| if let tauri::RunEvent::Exit = e { h.state::<App>().sessions.close_all() });
}
