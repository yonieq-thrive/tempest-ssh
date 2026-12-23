# Tempest SSH

Klien SSH dan SFTP desktop (Tauri: Rust + React). Koneksinya memakai `ssh` bawaan sistem.

- Daftar server: `~/.config/tempest-ssh/servers.json` (tanpa password)
- Password: Secret Service (GNOME Keyring / KWallet), nama layanan `tempest-ssh`

## Perintah

```
npm install
npm run tauri dev                      # mode pengembangan
npm run tauri build -- --no-bundle     # hasil: src-tauri/target/release/tempest-ssh
npm run tauri build                    # sekaligus paket .deb
```

## Tes

```
cd src-tauri
cargo test                                                    # tes unit
tests/server.sh                                               # server SSH sekali pakai (podman)
cargo test --test ssh -- --ignored --test-threads=1
tests/server.sh stop
```

## Susunan

| Berkas | Isi |
|---|---|
| `src-tauri/src/session.rs` | Proses `ssh` per tab, terminal, ControlMaster |
| `src-tauri/src/askpass.rs` | Menjawab pertanyaan password dan host key dari `ssh` |
| `src-tauri/src/sftp.rs` | Daftar file, unggah, unduh |
| `src/App.tsx` | Layar utama, tab, pencarian |
| `src/settings.ts` | Setting, disimpan di localStorage aplikasi |
| `src-tauri/src/keys.rs` | Keychain: isi key di keyring, data umumnya di `keys.json` |
| `src/Keychain.tsx` | Halaman Keychain, tambah key, terapkan ke server |
| `src/Files.tsx` | Panel file dan drag & drop |
