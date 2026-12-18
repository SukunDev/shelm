# M8: Sambung ulang forward dan autentikasi SOCKS5

> Tanggal: 2026-12-15 · Fitur yang ditunda dari M4.

## Sambung ulang forward
- Bila koneksi SSH sebuah forward putus, rule tidak lagi menjadi `gagal`. Rule masuk status **`↻ ulang Ns`** lalu disambung ulang di background.
- **Jadwal:** 2, 4, 8, 16, 32, lalu 60 detik, **tanpa batas** selama rule tidak dihentikan. Forward memang dimaksudkan untuk terus hidup.
- Baris detail menampilkan percobaan berikutnya dan error terakhir. `Enter` pada rule yang sedang menunggu akan menghentikannya.
- Port lokal dilepas selama menunggu, lalu dibuka lagi saat tersambung. Forward **R** didaftarkan ulang di server.
- **Satu login per host.** Bila beberapa forward ke host yang sama putus bersamaan, hanya satu yang login ulang. Yang lain menunggu, lalu memakai koneksi baru itu. Koneksi pane terminal yang sudah tersambung lagi (M7) juga dipakai bersama.
- **Tanpa prompt.** Percobaan otomatis hanya memakai jawaban yang bisa diambil langsung dari vault yang sedang terbuka. Bila butuh input (fingerprint baru, passphrase atau password yang tidak tersimpan, atau vault terkunci), percobaan berhenti dengan status **`perlu login manual — tekan Enter untuk start`**, dan start manual menampilkan prompt seperti biasa.
- Indikator `⇄ N forward` hanya menghitung forward yang sedang aktif.

## Autentikasi SOCKS5 (forward D)
- Form forward punya dua field baru:
  - **User SOCKS** (hanya untuk D; kosong = tanpa autentikasi)
  - **Password SOCKS** (ditampilkan `•••`; kosong saat edit = tidak diubah)
- User disimpan di `forwards.toml` sebagai `socks_user`. **Password hanya di vault**, entri `fwd/<id>/socks`. Bila vault belum dibuat atau terkunci, dialog vault muncul saat menyimpan.
- Saat rule D dengan user di-start, password diambil dari vault. Bila vault terkunci, muncul dialog "Buka vault" (`Password SOCKS "<nama>" tersimpan di vault`).
- Klien wajib login user/password (RFC 1929):
  - klien yang tidak menawarkan metode user/password ditolak (`05 FF`)
  - user atau password salah ditolak (`01 01`)
  - pembandingan dibuat constant-time, dan password tidak pernah masuk log
- Kolom target di panel menampilkan `SOCKS5 + auth`.
- **Peringatan:** menyimpan rule D tanpa user dengan bind bukan loopback (misalnya `0.0.0.0:1080`) memunculkan peringatan "SOCKS terbuka di … tanpa autentikasi".
- Menghapus rule juga menghapus entri vault-nya (bila vault terbuka). Begitu juga saat user SOCKS dikosongkan.

## Implementasi
- `shelm-ssh::forward`:
  - `SocksAuth { user, pass: Zeroizing<String> }`, dengan `Debug` yang menyembunyikan password.
  - `Spec::Dynamic { bind, auth }`.
  - `socks5_handshake(s, auth)` dan `socks5_login` (RFC 1929), memakai `ct_eq`.
- `shelm-ssh::prompt`:
  - `Prompt::VaultSecret { label, vault_key }`: rahasia yang hanya dijawab dari vault.
  - `Prompt::vault_only()`.
- `shelm-core::forwards`: `Forward.socks_user`, `socks_user()`, `socks_vault_key()`, dan `open_without_auth()`.
- `shelm-tui`:
  - `fwd_ui`:
    - `FwdRuntime::{Starting { retry }, Reconnecting { attempt, retry_at, error }}`
    - `fwd_delay()`
    - `check_forwards`, yang menjalankan satu percobaan per host
    - `start_forward_with(fid, retry)`
    - password SOCKS lewat `VaultSecret`
    - penyimpanan password ke vault dan peringatan
  - `vault_ui`:
    - `silent_ctx` / `silent_blocked` untuk percobaan tanpa prompt
    - `VaultModal::with_note`
  - `form`: field User/Password SOCKS dan `socks_password()`.

## Pengujian
- Unit test:
  - handshake (kredensial benar, password salah, user salah, klien tanpa metode user/password, dan test lama tanpa auth)
  - `Debug` tanpa password dan `ct_eq`
  - `socks_user` / `open_without_auth` / round-trip TOML
  - field form SOCKS
  - jadwal backoff forward
- **E2E 10/10** terhadap `linuxserver/openssh-server` (`AllowTcpForwarding yes`), shelm dijalankan lewat tmux dengan config terisolasi:
  - rule D + user/password dibuat lewat form; vault dibuat dari dialog; `forwards.toml` hanya berisi `socks_user`; tidak ada plaintext di `vault.shelm`
  - SOCKS dengan kredensial benar membaca banner `SSH-2.0-OpenSSH_10.3` lewat tunnel; password salah dan user salah ditolak `01 01`; klien tanpa auth ditolak `05 FF`
  - L (`12222`) dan R (`nc` di server menerima `HELLO_FROM_LOCAL`) berjalan
  - `docker restart`: ketiga forward tersambung lagi dalam ±2 detik dengan **1 login** di log sshd (sebelum perbaikan grup per host: 3 login), dan trafik SOCKS/L/R pulih
  - server mati: jeda bertambah 2 → 4 → 8 → 16 detik; `Enter` menghentikan rule; rule lain pulih saat server hidup
  - vault terkunci saat start rule D: dialog "Buka vault", lalu forward berjalan
  - key ber-passphrase: setelah restart tidak ada prompt dan status "perlu login manual"; `Enter` memunculkan prompt passphrase, lalu forward berjalan lagi
  - pane terminal dan forward ke host yang sama putus bersamaan: keduanya pulih

## Belum dikerjakan
- SOCKS4/4a dan forward ke Unix socket.
- ~~Kecepatan transfer live per forward~~: selesai di M15, lihat [`22-m15-kecepatan-forward.md`](22-m15-kecepatan-forward.md).
