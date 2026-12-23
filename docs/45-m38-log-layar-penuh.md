# M38: layar terakhir aplikasi layar penuh di session log

> Tanggal: 2026-12-23 · Batasan M17. Session log mengganti seluruh isi vim/htop/less dengan satu baris penanda, sehingga hasil yang terlihat di layar (proses teratas di `htop`, isi file yang baru diedit) hilang dari rekaman.

## Perilaku
- **Default (`log_fullscreen = "last"`):** saat aplikasi layar penuh ditutup, layar terakhirnya ditulis ke log:
  ```
  $ vim notes.txt
  ── full-screen app ──
  ── last screen ──
  …isi layar…
  ── end of last screen ──
  $
  ```
  - Isi selama aplikasi berjalan tetap tidak direkam (log adalah aliran teks, bukan rekaman video).
  - Baris kosong di bagian bawah layar dan spasi di ujung baris dibuang.
- **`log_fullscreen = "off"`:** hanya baris penanda, seperti sebelumnya.
- Setelan dibaca saat rekaman dimulai (`^a g` atau `log = true` saat connect).

## Cara kerja
- `TextLog::feed_split` (`shelm-term::logtext`) memproses output seperti `feed`, tetapi berhenti tepat sebelum byte terakhir sequence keluar dari layar alternatif (`CSI ? 1049 l`, `1047`, `47`).
- `session_log::process_and_record` menggantikan pasangan `backend.process` + `record` di task sesi:
  1. bagian sebelum byte itu diproses emulator, yang masih di layar alternatif;
  2. layar yang ditulis adalah layar setelah chunk sebelumnya, yang disimpan setiap chunk selama layar alternatif aktif. Itulah layar terakhir yang dilihat user. vim menulis pesan dan newline di baris bawah tepat sebelum keluar, sehingga layar saat keluar sudah bergulir satu baris dan baris pertamanya hilang (ditemukan saat E2E). Bila aplikasi masuk dan keluar dalam satu chunk, isi layar saat itu yang diambil (`TerminalBackend::text`);
  3. byte terakhir diproses log dan emulator, lalu sisa data dilanjutkan (bisa ada beberapa aplikasi dalam satu chunk).
- Sequence yang terpotong di antara dua chunk tetap benar, karena state parser `TextLog` dan emulator sama-sama berlanjut.
- Tanpa rekaman, atau dengan setelan `off`, jalurnya sama dengan sebelumnya (satu `process`).

## Implementasi
- `shelm-core::settings`: `LogFullscreen { Last, Off }`, field `log_fullscreen`, dan baris header.
- `shelm-term::logtext`: `feed_split`, `LAST_SCREEN_MARK`, `LAST_SCREEN_END`.
- `shelm-tui::session_log`: `SessionLog::with_last_screen`, `screen`, `process_and_record`; `start_log` membaca setelan.
- `session.rs`: memanggil `process_and_record`.

## Pengujian
- Unit test:
  - `feed_split_stops_before_alt_exit`: termasuk di luar layar alternatif dan mode lain seperti `?25l`;
  - `fullscreen_last_screen_is_recorded`: emulator Alacritty sungguhan, sequence keluar dipecah di dua chunk, plus mode `off`;
  - `log_fullscreen_default_and_parse`;
  - test session log lama tetap lulus.
- Skenario E2E (ditunda sampai diminta):
  - `^a g`, lalu `htop`, `q`, `exit`: log berisi layar terakhir htop di antara penanda;
  - `vim`, tulis teks, `:wq`: layar vim terakhir tersimpan;
  - `log_fullscreen = "off"` lalu ulangi: hanya penanda.
- Teks direview agent copywriter dan usulannya dipakai: penanda `── last screen ──` / `── end of last screen ──`, karena "full-screen app" tidak perlu diulang tiga baris berturut-turut; penanda pembuka tetap agar sama dengan log lama; header setelan menyebut default.
