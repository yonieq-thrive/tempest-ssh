<div align="center">

<img src="src-tauri/icons/icon.png" width="96" alt="Ikon Tempest SSH">

# Tempest SSH

Klien SSH dan SFTP desktop untuk Linux, dibuat untuk yang harus mengurus banyak server.

</div>

![Terminal Tempest SSH dengan daftar server di samping](docs/gambar/terminal.png)

Koneksinya memakai `ssh` bawaan sistem, bukan implementasi SSH sendiri. Password dan private key disimpan di keyring laptop, bukan di file biasa. Tidak ada akun dan tidak ada sinkronisasi ke cloud.

> Semua server, alamat, dan key di gambar halaman ini adalah contoh.

## Daftar isi

- [Fitur](#fitur)
- [Pemasangan](#pemasangan)
- [Cara pakai](#cara-pakai)
- [Pintasan keyboard](#pintasan-keyboard)
- [Penyimpanan dan keamanan](#penyimpanan-dan-keamanan)
- [Mengatasi masalah](#mengatasi-masalah)
- [Batasan](#batasan)
- [Pengembangan](#pengembangan)
- [Lisensi](#lisensi)

## Fitur

- **Daftar server** dengan grup, label, favorit, catatan, dan pencarian cepat
- **Terminal banyak tab**, login dengan password, key (`.pem`), atau certificate SSH
- **Keychain**: simpan key sekali, lalu terapkan ke banyak server
- **Transfer file** dengan drag & drop, lewat koneksi yang sama dengan terminal
- **Penanda production**: tab merah dan peringatan khusus sebelum menghapus file
- **Status koneksi yang jelas**: membedakan login ditolak, server tidak terjangkau, koneksi terputus, dan identitas server yang berubah
- **Sidebar yang bisa diciutkan** untuk layar kecil

## Pemasangan

Dikembangkan dan dites di Parrot OS 7 (berbasis Debian) dengan KDE Plasma.

### Unduh paket siap pakai

Ambil dari halaman [Releases](https://github.com/yonieq-thrive/tempest-ssh/releases). Semua paket untuk Linux 64-bit (x86_64).

| File | Untuk | Cara pasang |
|---|---|---|
| `.deb` | Debian 12+, Ubuntu 22.04+, Parrot, Kali, Mint | `sudo apt install ./Tempest-SSH_*.deb` |
| `.rpm` | Fedora | `sudo dnf install ./Tempest-SSH-*.rpm` |
| `.AppImage` | Distro lain, tanpa dipasang | `chmod +x Tempest-SSH_*.AppImage`, lalu jalankan |

AppImage tetap membutuhkan `ssh` dan keyring dari sistem. Cocokkan unduhan dengan `sha256sum -c SHA256SUMS --ignore-missing`.

### Build dari source

#### 1. Kebutuhan

| Kebutuhan | Versi |
|---|---|
| Rust | 1.85 atau lebih baru |
| Node.js | dikembangkan dengan versi 24 LTS |
| OpenSSH client | bawaan distro |
| Keyring | layanan Secret Service, misalnya GNOME Keyring |

Pustaka sistem di Debian, Ubuntu, atau Parrot:

```bash
sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev librsvg2-dev openssh-client
```

#### 2. Build

```bash
git clone git@github.com:yonieq-thrive/tempest-ssh.git
cd tempest-ssh
npm install
npm run tauri build
```

Build pertama butuh beberapa menit karena semua pustaka Rust dikompilasi.

#### 3. Pasang

```bash
sudo apt install "./src-tauri/target/release/bundle/deb/Tempest SSH_0.1.1_amd64.deb"
```

Tanpa hak root, cukup salin programnya:

```bash
install -Dm755 src-tauri/target/release/tempest-ssh ~/.local/bin/tempest-ssh
```

## Cara pakai

### Menambah server

Klik **+ Server**, lalu isi form. Cara tercepat adalah menempel perintah SSH di kolom pertama, misalnya `ssh deploy@api.example.com -p 2222`. Host, user, port, dan file key (`-i`) terisi sendiri.

![Form tambah server](docs/gambar/tambah-server.png)

- **Grup**: kalau grupnya sudah punya server, user, port, dan cara loginnya ikut disalin.
- **Password** boleh dikosongkan. Aplikasi akan menanyakannya saat konek dan menawarkan untuk menyimpannya.
- **Server production** memberi warna merah pada tab dan garis atas jendela.

### Mencari dan menyambung

Klik server di sidebar, atau tekan `Ctrl+K` lalu ketik sebagian nama, grup, alamat, atau label. `Ctrl+klik` membuka tab kedua ke server yang sama.

![Pencarian cepat](docs/gambar/cari.png)

Saat pertama kali menyambung, aplikasi menampilkan sidik jari server untuk dikonfirmasi. Selama proses berjalan, layar ini muncul dan bisa dibatalkan kapan saja.

![Layar menyambungkan](docs/gambar/menyambungkan.png)

### Memindahkan file

Tekan tombol **File** atau `Ctrl+Shift+F`. Panel kiri adalah laptop, panel kanan adalah server.

![Panel file saat menyeret file ke server](docs/gambar/file.png)

- **Unggah**: seret dari panel laptop ke panel server, atau langsung dari file manager.
- **Unduh**: seret dari panel server ke panel laptop, atau pilih filenya lalu klik **Unduh**.
- Beberapa file dan folder bisa sekaligus dengan `Ctrl+klik`.
- Aplikasi bertanya dulu sebelum menimpa file yang sudah ada.

### Keychain

Satu key sering dipakai di banyak server. Di Keychain, key cukup dimasukkan sekali.

![Halaman Keychain](docs/gambar/keychain.png)

**Menambah key.** Label dan private key wajib diisi, certificate opsional. Isinya bisa ditempel ke template yang tersedia, atau jatuhkan filenya ke area di bawah form. Private key dan certificate boleh dijatuhkan bersamaan.

![Form tambah key dengan area drag and drop](docs/gambar/tambah-key.png)

**Menerapkan ke server.** Setelah key disimpan, centang server yang memakainya. Satu grup bisa dicentang sekaligus. Server yang centangnya dilepas kembali login dengan password.

![Memilih server untuk sebuah key](docs/gambar/terapkan-key.png)

| Format | Didukung |
|---|---|
| RSA dan EC (PEM), PKCS#8, OpenSSH | Ya |
| Key dengan passphrase | Ya, passphrase ikut disimpan di keyring |
| Certificate SSH (`*-cert.pub`) | Ya, masa berlakunya tampil di kartu |
| PuTTY (`.ppk`) | Belum, ubah dulu ke OpenSSH lewat PuTTYgen |
| Certificate TLS/SSL (`.crt`) | Tidak, ini bukan certificate SSH |

Kalau memakai **Buat baru**, salin **Public key** dari kartunya ke `~/.ssh/authorized_keys` di tiap server sebelum dipakai login.

### Saat koneksi terputus

![Kartu koneksi terputus dan sidebar yang diciutkan](docs/gambar/terputus.png)

| Kartu | Artinya |
|---|---|
| Sesi berakhir | Keluar dengan normal |
| Koneksi terputus | Jaringan, VPN, atau server putus di tengah sesi |
| Server tidak terjangkau | VPN mati, atau host dan port salah |
| Login ditolak | User, password, atau key tidak diterima |
| Identitas server berubah | Server diinstal ulang, atau koneksi mungkin disadap |

**Lihat terminal** menampilkan lagi output terakhir. Kalau jaringan mati diam-diam, kartunya baru muncul setelah sekitar 1,5 menit karena aplikasi menunggu dulu kalau-kalau koneksinya pulih.

### Setting

![Dialog setting](docs/gambar/setting.png)

Ukuran font, bentuk kursor, riwayat baris, salin otomatis, file tersembunyi, serta user dan port bawaan untuk server baru. Perubahan langsung berlaku di terminal yang terbuka.

### Ekspor dan impor

Buka **Setting**, lalu pilih **Ekspor** atau **Impor** untuk memindahkan data ke komputer lain. Semuanya masuk ke satu file `.json`.

![Dialog impor saat ada data dobel](docs/gambar/impor.png)

| Pilihan ekspor | Isi | Perlindungan |
|---|---|---|
| Semua data | Server, password, Keychain, dan setting | Seluruh isi file dienkripsi dengan password ekspor |
| Tanpa data rahasia | Daftar server dan setting | Tidak dienkripsi, alamat server bisa dibaca |

Saat impor, seluruh isi file diperiksa dulu sebelum ada yang berubah:

- **Server dianggap sama** kalau host, port, dan user-nya sama. **Key dianggap sama** kalau sidik jarinya sama.
- Data yang isinya beda ditampilkan berdampingan, lalu dipilih **Pertahankan** atau **Ganti** satu per satu. Bawaannya Pertahankan.
- Data yang sudah persis sama dilewati.
- Kalau penyimpanan gagal di tengah, semua dikembalikan seperti semula.

Password ekspor tidak disimpan di mana pun. Kalau lupa, file itu tidak bisa dibuka lagi. File `.pem` yang dipakai langsung dari disk, bukan lewat Keychain, tidak ikut diekspor.

## Pintasan keyboard

| Tombol | Fungsi |
|---|---|
| `Ctrl+K` | Cari server (di luar terminal) |
| `Ctrl+Shift+K` | Cari server, juga dari dalam terminal |
| `Ctrl+Shift+F` | Buka atau tutup panel file |
| `Ctrl+Shift+B` | Ciutkan atau lebarkan sidebar |
| `Ctrl+Shift+W` | Tutup tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Pindah tab |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | Salin dan tempel di terminal |
| `Ctrl+klik` server | Buka di tab baru |
| Klik tengah pada tab | Tutup tab |

`Ctrl+K` tidak dipakai di dalam terminal karena bash dan nano menggunakannya.

## Penyimpanan dan keamanan

| Data | Lokasi |
|---|---|
| Daftar server | `~/.config/tempest-ssh/servers.json` |
| Nama key, sidik jari, public key, certificate | `~/.config/tempest-ssh/keys.json` |
| File ekspor | Lokasi yang dipilih sendiri. Dienkripsi dengan Argon2id dan XChaCha20-Poly1305 kalau berisi data rahasia |
| Password, private key, passphrase | Keyring, dengan nama layanan `tempest-ssh` |
| Identitas server | `~/.ssh/known_hosts`, sama dengan `ssh` biasa |

- Kedua file JSON hanya bisa dibaca pemiliknya (izin `600`) dan tidak berisi password atau private key.
- Password diserahkan ke `ssh` lewat `SSH_ASKPASS`, jadi tidak pernah muncul di daftar proses.
- Password tersimpan hanya diberikan kalau pertanyaannya memang untuk `user@host` server tersebut, dan hanya sekali. Setelah itu aplikasi bertanya ke pengguna.
- Private key dari Keychain ditulis ke folder runtime (`$XDG_RUNTIME_DIR`) saat login, lalu dihapus setelah tersambung.

**Cadangan.** Menyalin folder `~/.config/tempest-ssh` hanya mencadangkan daftarnya. Simpan sendiri file `.pem` aslinya, karena private key tidak bisa dilihat lagi dari aplikasi. Untuk memindahkan semuanya sekaligus, pakai [Ekspor](#ekspor-dan-impor).

## Mengatasi masalah

| Masalah | Yang bisa dicoba |
|---|---|
| Server tidak terjangkau | Nyalakan VPN, lalu cek host dan port |
| Password terus ditanya | Pastikan keyring aktif dan tidak terkunci, dan centang pilihan simpan |
| File key ditolak karena izinnya | Klik **Perbaiki izin dan sambungkan** |
| Login ditolak setelah memakai key baru | Pasang public key-nya di `~/.ssh/authorized_keys` pada server |
| Identitas server berubah | Pastikan ke admin server. Kalau memang diinstal ulang, jalankan `ssh-keygen -R alamat-server` |

## Batasan

- Baru dites di Linux.
- File belum bisa diseret keluar jendela ke file manager. Untuk mengunduh, seret ke panel laptop.
- Belum ada port forwarding, snippet perintah, dan layar terbagi.
- Kalau host yang diisi adalah alias `HostName` dari `~/.ssh/config`, password tersimpan tidak diberikan otomatis. Isi alamat aslinya, atau pakai key.

## Pengembangan

Dibuat dengan [Tauri 2](https://tauri.app) (Rust), React, TypeScript, dan [xterm.js](https://xtermjs.org).

```bash
npm run tauri dev                      # mode pengembangan
npm run check                          # cek tipe TypeScript
npm run tauri build -- --no-bundle     # program saja, tanpa paket .deb
```

### Tes

Tes integrasi memakai server SSH sekali pakai di container, jadi butuh [Podman](https://podman.io) dan keyring yang tidak terkunci.

```bash
cd src-tauri
cargo test                                             # tes unit
tests/server.sh                                        # nyalakan server percobaan
cargo test --test ssh -- --ignored --test-threads=1    # tes integrasi
tests/server.sh stop                                   # matikan dan bersihkan
```

### Membuat rilis

Samakan versi di `package.json`, `src-tauri/Cargo.toml`, dan `src-tauri/tauri.conf.json`, lalu commit dan kirim tag-nya. GitHub Actions mem-build semua paket dan menerbitkannya di Releases.

```bash
git tag v0.1.1
git push origin v0.1.1
```

### Cara kerja

```mermaid
flowchart LR
    UI["Tampilan<br>React + xterm.js"] <--> App["Backend<br>Rust"]
    App -->|PTY| SSH["ssh"]
    App -->|SFTP| Mux["ssh, koneksi yang sama"]
    SSH -->|SSH_ASKPASS| App
    App <--> Key["Keyring"]
    SSH --> Server["Server"]
    Mux --> SSH
```

Tiap tab menjalankan satu proses `ssh` di dalam PTY dengan `ControlMaster`. Panel file menumpang koneksi itu, jadi tidak perlu login dua kali.

### Susunan kode

| Berkas | Isi |
|---|---|
| `src-tauri/src/session.rs` | Proses `ssh` per tab, terminal, ControlMaster |
| `src-tauri/src/askpass.rs` | Menjawab pertanyaan password dan host key dari `ssh` |
| `src-tauri/src/sftp.rs` | Daftar file, unggah, unduh |
| `src-tauri/src/keys.rs` | Keychain: memeriksa, merapikan, dan menyimpan key |
| `src-tauri/src/secrets.rs` | Akses ke keyring |
| `src-tauri/src/store.rs` | Daftar server |
| `src/App.tsx` | Layar utama, tab, sidebar, pencarian |
| `src/Terminal.tsx` | Terminal |
| `src/Files.tsx` | Panel file dan drag & drop |
| `src/Keychain.tsx` | Halaman Keychain |
| `src/Status.tsx` | Layar menyambungkan dan terputus |
| `src/Dialogs.tsx` | Form server, setting, dan pertanyaan login |
| `src/Backup.tsx`, `src-tauri/src/backup.rs` | Ekspor, impor, enkripsi file, dan pencocokan data dobel |
| `src/Slime.tsx` | Animasi slime |
| `src/settings.ts` | Nilai bawaan dan penyimpanan setting |

## Lisensi

Tempest SSH dirilis dengan [lisensi MIT](LICENSE).
