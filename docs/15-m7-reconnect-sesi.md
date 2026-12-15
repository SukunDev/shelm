# M7: Sambung ulang sesi dengan hitungan mundur

> Tanggal: 2026-12-15 · Fitur yang ditunda dari M2. Sebelumnya hanya ada sambung ulang manual (`r`).

## Perilaku
- Bila **koneksi SSH putus** (server restart, jaringan hilang), pane terminal dan SFTP tidak langsung berakhir. Sebagai gantinya muncul kotak di tengah pane:

  ```
  ⚠ Koneksi SSH terputus
  Sambung ulang dalam 4 dtk (percobaan 1/5)
  Gagal: <error percobaan terakhir, bila ada>

  Enter sekarang · Esc batal · x tutup
  ```

- Layar terminal lama tetap terlihat (diredupkan) di belakang kotak.
- **Jadwal:** percobaan pertama setelah 5 detik. Bila gagal, jeda berikutnya 10, 20, 40, lalu 60 detik, maksimal **5 percobaan**. Setelah itu pane menjadi "Gagal sambung ulang setelah 5 percobaan" dan `r` tetap bisa dipakai secara manual.
- **Tombol:**
  - `Enter`: coba sekarang, tanpa menunggu hitungan mundur
  - `Esc`: batalkan sambung ulang. Pane menjadi "Sambung ulang dibatalkan", lalu `r` bisa dipakai secara manual
  - `x`: tutup pane
- **`exit` di shell tidak memicu sambung ulang.** Sesi yang selesai dengan exit status tetap menjadi "Sesi selesai (exit N)".
- **Pane yang memakai koneksi yang sama** (split `^a v`/`^a -` dan SFTP `^a s`) membentuk satu grup:
  - Hitungan mundurnya sama.
  - Hanya satu pane yang login ulang. Pane lain membuka shell atau SFTP baru di koneksi tersebut, sehingga prompt password/fingerprint muncul paling banyak sekali.
  - `Enter` dan `Esc` berlaku untuk seluruh grup.
- **Scrollback tetap ada.** Shell baru menulis ke emulator yang sama, didahului penanda `── tersambung ulang ──`. Mode terminal dikembalikan ke normal lebih dulu (keluar dari alt screen, mouse dan bracketed paste dimatikan, kursor ditampilkan), sehingga sisa vim/htop dari sesi lama tidak terbawa.
- **Pane SFTP** kembali ke direktori lokal dan remote yang terakhir dibuka. Transfer yang sedang berjalan saat koneksi putus dibatalkan.
- Prompt (password, passphrase, fingerprint) boleh muncul saat sambung ulang, karena kamu sudah diberi tahu lewat kotak tersebut.
- Status tab dan simbol host menampilkan `◐` selama menunggu atau menyambung ulang. Keluar dari shelm saat ada pane yang menunggu juga meminta konfirmasi.

## Implementasi
- `reconnect.rs` (baru):
  - `Lost` berisi alasan, error terakhir, jumlah percobaan, `retry_at`, data `Resume`, dan id grup (alamat koneksi lama, yang tetap dipegang agar unik).
  - `delay()` menghitung backoff dan `MAX_ATTEMPTS = 5`.
  - `Resume::{Terminal(Option<Leftover>), Sftp([path; 2])}`.
- `session.rs`:
  - Saat task sesi berakhir, receiver emulator dikembalikan ke slot bersama (`Leftover`).
  - `AppEvent::Closed` membawa flag `lost`, yang bernilai benar bila channel hilang tanpa `Close` dari server atau penulisan ke channel gagal.
- `tabs.rs`:
  - `PaneState::Lost`.
  - `on_closed` membedakan exit dari koneksi putus: tanpa exit status **dan** (`lost` atau `conn.is_closed()`).
  - `reconnect_tick` mendeteksi pane SFTP yang koneksinya mati, lalu memulai satu percobaan per grup. Pane yang login ulang dicatat di `App.reconnect_leaders`.
  - `resume_followers` meneruskan koneksi baru ke pane lain di grup.
  - Bila percobaan gagal, `on_connect_failed` menjadwalkan ulang seluruh grup atau mengakhirinya.
  - `open_session` memakai ulang emulator lama bila ada.
  - Hasil koneksi untuk pane yang sudah dibatalkan atau ditutup dilepas.
- `sftp_ui/jobs.rs` (dulu `sftp_ui.rs`): `on_sftp_ready` memulihkan path panel dan meneruskan koneksi ke grup.
- `app.rs`: tick 1 detik (`health_tick`) menggantikan `fwd_tick`. Tick ini hanya aktif bila ada forward, pane SFTP, atau pane yang menunggu sambung ulang.
- `ui/pane.rs` (dulu `ui.rs`): `draw_lost` menggambar layar lama yang diredupkan dan kotak status. Tinggi kotak mengikuti teks yang di-wrap.

## Pengujian
- Unit test `reconnect`: jadwal backoff (5/10/20/40/60/60 detik), hitungan mundur (`seconds_left`, `due`), dan batas 5 percobaan.
- **E2E 10/10** terhadap container `linuxserver/openssh-server` (login dengan key), shelm dikendalikan lewat tmux:
  - tiga pane (dua terminal dan satu SFTP di `/config/folder-e2e`) memakai satu koneksi; `docker restart` memunculkan kotak di ketiganya dengan hitungan mundur yang sama
  - tersambung lagi pada percobaan 1; scrollback 40 baris tetap ada dengan penanda `── tersambung ulang ──`
  - panel SFTP kembali ke `/config/folder-e2e`
  - log sshd: hanya **1 login** untuk ketiga pane setelah restart
  - `exit` menghasilkan "Sesi selesai (exit 0)" tanpa kotak
  - server mati: percobaan 1 gagal, lalu hitungan mundur 10 detik untuk percobaan 2/5, dengan error di baris terpisah
  - `Enter` mencoba sekarang; setelah percobaan ke-5 pane menjadi "Gagal sambung ulang setelah 5 percobaan"
  - `r` manual setelah server hidup lagi berhasil
  - `Esc` menghasilkan "Sambung ulang dibatalkan" dan tidak ada percobaan lagi
  - di pane sempit, kotak tetap menampilkan baris tombol secara utuh

## Belum dikerjakan
- Forward yang putus disambung ulang di M8.
- Sambung ulang ketika jaringan hilang tanpa RST bergantung pada keepalive (30 detik × 3), sehingga deteksinya bisa sampai ±90 detik.
