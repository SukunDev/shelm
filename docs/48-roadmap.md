# Roadmap M40–M52

> Tanggal: 2026-12-23 · Disetujui user setelah audit v0.6.0. Menggantikan sisa roadmap pasca-MVP di `02-design-spec.md` §4 untuk hal yang tidak lagi dikerjakan (sync, impor cloud).

## Arah produk
**Local-first SSH & Lightweight Server Management TUI for Linux.**

Fokus:
- manajemen koneksi SSH;
- kredensial dan key yang aman;
- sesi terminal;
- SFTP;
- tunnel dan port forwarding;
- monitoring server ringan;
- session log dan riwayat.

**Tidak dikerjakan:**
- sinkronisasi vault atau config antar mesin, termasuk lewat git, Dropbox, Syncthing, atau cloud storage;
- integrasi provider cloud (DigitalOcean, Vultr, Hetzner, dan lainnya);
- manajemen multi-device.

Fitur besar baru di luar roadmap ini butuh persetujuan user lebih dulu.

## Aturan pengerjaan
- Satu milestone dikerjakan sampai selesai dan lulus uji, lalu menunggu persetujuan user sebelum milestone berikutnya dimulai.
- Satu milestone = satu commit di `development`, satu dokumen di `docs/`, dan entri di `00-keputusan.md`.
- Setiap milestone:
  - dimulai dengan analisis kode yang ada dan rencana perubahan;
  - mengidentifikasi breaking change;
  - lulus unit test, E2E yang relevan, `fmt`, dan `clippy -D warnings`;
  - menjaga kompatibilitas config dan vault yang sudah ada;
  - menyertakan review keamanan dan dokumentasi;
  - teks UI-nya direview copywriter.
- Hindari dependency baru bila yang sudah ada cukup. Pengecualian yang sudah disetujui: `zbus` untuk keyring (M43).

## Hasil audit (v0.6.0)
| Butir roadmap user | Kondisi | Milestone |
|---|---|---|
| 1.1 OS keyring | Selesai di M43 | M43 ✔ |
| 1.2 Password saat impor | Tidak diperlukan; lihat M40 | (ditutup) |
| 1.3 CertificateFile, HostKeyAlias | Selesai di M42 | M42 ✔ |
| 1.4 Urutan login | Selesai di M41 | M41 ✔ |
| 1.5 ProxyCommand di wizard | Selesai di M40 | M40 ✔ |
| 2.1 Checksum setelah resume | Selesai di M44 | M44 ✔ |
| 2.2 Riwayat monitoring di disk | Selesai di M47 | M47 ✔ |
| 2.3 Session log persisten | Selesai di M45 | M45 ✔ |
| 2.4 Riwayat koneksi | Selesai di M46 | M46 ✔ |
| 3.1 Port forwarding | Sudah ada (L/R/D, SOCKS4/5, Unix socket, start/stop, laju); detail tunnel opsional tidak dikerjakan di M48 | — |
| 3.2 Snippet | Konfirmasi perintah berisiko selesai di M48 | M48 ✔ |
| 3.3 Grup dan tag | Sudah ada | — |
| 3.4 Multi sesi dan split | Sudah ada | — |
| 4.1–4.2 Theme dan aksen | Selesai di M49 (warna semantik) dan M50 (preset, aksen) | M49 ✔, M50 ✔ |
| 4.3 Shortcut | Sudah ada (`[keys]`) | — |
| 4.4 Ringkasan server | Info jaringan selesai di M47 (M51 digabung) | M47 ✔ |
| 4.5 Konsistensi UX | Satu putaran selesai di M52 | M52 ✔ |

Masalah arsitektur yang ditemukan:
- 166 pemakaian `Color::` di 15 file UI di luar `ui/theme.rs`. Ini menghalangi preset theme, jadi harus dibereskan di M49 sebelum M50.
- Urutan login dan logika 2FA ditulis langsung di `shelm-ssh/src/auth.rs`. M41 mengubahnya menjadi loop per metode, dan alur 2FA harus diuji ulang.
- Binary rilis adalah static musl, sehingga binding C `libsecret` tidak bisa dipakai. Keyring memakai `zbus` (Rust murni).
- Penyimpanan baru (riwayat koneksi, riwayat monitoring) ditaruh di `shelm-core`, mengikuti `recent.rs` dan `specs.rs`. Penghapusan file lama lewat `cleanup.rs`.
- Prinsip isolasi (#30) tetap berlaku: sertifikat dan alias host key hanya dibaca dari `hosts.toml` dan keychain shelm.

## Milestone

### Phase 1: SSH core & security
- **M40: ProxyCommand di wizard.**
  - Field proxy command di langkah Lanjutan.
  - Ditolak bila digabung dengan jump host.
  - **Migrasi password lama dihapus dari scope.** Entri vault `ssh/<alias>/password` hanya ada sebelum commit `8ae5df0` (2026-12-15), sehari sebelum v0.1.0, jadi tidak ada versi rilis yang pernah membuatnya. `~/.ssh/config` tidak punya directive password, sehingga tidak ada sumber password lain yang didukung.
- **M41: urutan login yang bisa diatur.**
  - Field `auth = ["publickey", "password", "keyboard-interactive"]` di host, grup, dan defaults, diwariskan seperti `jump`.
  - Field kosong = perilaku sekarang.
  - Impor `PreferredAuthentications`.
  - Uji E2E ulang 2FA dan password di container.
- **M42: `CertificateFile` dan `HostKeyAlias`.** Butuh M41.
  - Field `certificate` (path atau keychain); kalau kosong, `<key>-cert.pub` dicari otomatis.
  - Field `host_key_alias` sebagai nama di known_hosts.
  - Keduanya ikut diimpor.
  - Uji E2E memakai `TrustedUserCAKeys` di container.
  - Di luar cakupan: host certificate (`@cert-authority`).
- **M43: OS keyring lewat Secret Service (`zbus`).**
  - Opt-in.
  - Yang disimpan adalah kunci vault hasil derivasi (32 byte), bukan master password.
  - Format `vault.shelm` tidak berubah.
  - Kalau D-Bus atau keyring tidak tersedia, fallback ke prompt master password.
  - Ada cara mematikan fitur ini dan menghapus kunci dari keyring.
  - Ganti master password atau mematikan fitur menghapus entri keyring.
  - Uji `gnome-keyring` di container dengan `dbus-run-session`; KWallet diuji manual.

### Phase 2: reliability & persistence
- **M44: verifikasi checksum setelah resume.**
  - SHA-256 di kedua sisi. Di server diutamakan lewat perintah (`sha256sum`, lalu `shasum -a 256`, lalu `openssl dgst -sha256`).
  - Bila tidak bisa menjalankan perintah, file dibaca ulang lewat SFTP, dengan progress dan bisa dibatalkan.
  - Status transfer dibedakan:
    - **verified**: checksum cocok;
    - **unverified**: verifikasi dibatalkan atau tidak mungkin dilakukan, dan tidak pernah ditampilkan sebagai sukses;
    - **failed**: checksum beda, dengan opsi transfer ulang dari awal.
  - shelm tidak boleh mengklaim file terverifikasi bila belum.
- **M45: pulihkan log manual.**
  - Status log per pane disimpan di `session.json`, terpisah dari setelan `log` di `hosts.toml`.
  - Saat dipulihkan, log ditulis ke file baru yang tidak pernah menimpa file lama.
- **M46: riwayat koneksi.**
  - Isi: host, waktu, durasi, dan status (connected, failed + alasan, closed).
  - Tidak menyimpan password, key, passphrase, atau kredensial lain.
  - Dibatasi jumlah entri dan `log_retention_days`.
  - Panel dengan filter, connect ulang, dan hapus riwayat.
- **M47: riwayat monitoring di disk.**
  - Sampel CPU dan RAM diringkas per menit, maksimal 24 jam per host, dalam file ring berukuran tetap.
  - Batas total penyimpanan ditulis jelas, dan file host yang sudah dihapus ikut dibersihkan.
  - Tanpa database.
  - Bila probe dan mekanisme pengumpulannya sama, M51 (info jaringan) digabung ke sini tanpa memperbesar scope.

### Phase 3: productivity (melengkapi celah)
- **M48:**
  - konfirmasi untuk snippet yang berisi perintah berisiko, dengan pola yang bisa diatur;
  - opsional: detail tunnel (koneksi aktif, error terakhir).

### Phase 4: personalization & polish
- **M49:** semua warna yang ditulis langsung dipindah ke peran warna semantik di `ui/theme.rs`, **tanpa perubahan tampilan**.
- **M50:** preset theme dan warna aksen global. Butuh M49. Tetap aman untuk terminal 16 dan 256 warna.
- **M51:** info jaringan di ringkasan server (interface, laju rx/tx dari `/proc/net/dev`), bila tidak sudah digabung ke M47.
- **M52:** satu putaran review konsistensi navigasi dan teks. Termasuk temuan M40: label wizard "Direct (no jump host)" sebenarnya ikut jump host grup. Temuan M42: `(import manually in Keychain)` memakai huruf K besar. Temuan M46: label palette `Scroll history up/down` (scrollback) muncul bersama `Connection history` saat mencari "history"; `No matches.` di panel snippet memakai titik. Temuan M50: dua jalur pesan berbeda untuk `settings.toml` rusak (theme vs keyring) dan dua kalimat untuk error yang sama di `keyring_ui.rs`. Temuan M48: konfirmasi hapus snippet menerima Enter sebagai "ya", sedangkan konfirmasi berisiko/PROD hanya `y`.

### Phase 5: TUI yang bisa diklik (disetujui user 2026-12-30)
- **M53 ✔:** peta klik, tab bar, dan status bar; klik tidak tembus wizard.
- **M54 ✔:** daftar, form, wizard, dialog, dan prompt. Konfirmasi yang baru terbuka (<400 ms) mengabaikan klik.
- **M55 ✔:** menu klik kanan di kartu host, tab, dan baris SFTP.
- **M56:** sorotan hover; dirilis di 0.8.0, lalu dihapus atas permintaan user (#110). Gerakan mouse tetap tidak memicu gambar ulang.

### Phase 6: workspace hidup dan panel samping (0.9.0, disetujui user 2026-12-30)
- **M57 ✔:** workspace hidup.
- **M58 ✔:** satu daftar workspace.
- **M59–M60 ✔:** panel samping penuh, rel, dan otomatis. Rencana lengkap: lihat [`65-rencana-layout-0.9.md`](65-rencana-layout-0.9.md).

## Ketergantungan
- M41 harus selesai sebelum M42.
- M49 harus selesai sebelum M50.
- M51 bisa digabung ke M47.
- M53 harus selesai sebelum M54–M56.
- Milestone lain bisa dikerjakan terpisah, tetapi tetap berurutan sesuai daftar.

## Kompatibilitas
- Semua field baru opsional, dan default-nya sama dengan perilaku sekarang.
- Format vault tidak berubah.
- Tidak ada migrasi wajib.
