# M34: mouse dan drag & drop di SFTP

> Tanggal: 2026-12-23 · Backlog SFTP. Sebelumnya pane SFTP hanya menanggapi roda mouse, dan roda itu selalu menggerakkan panel aktif, bukan panel di bawah kursor.

## Perilaku
- **Klik kiri** di baris: pilih baris itu, dan panelnya menjadi aktif. Klik di area kosong panel hanya memindah panel aktif.
- **Double click** (≤400 ms di baris yang sama):
  - `..` atau folder: masuk (sama dengan `Enter`);
  - file: buka di viewer (sama dengan `v`, termasuk batas ukurannya).
- **Roda:** menggulung pilihan di panel yang ada di bawah kursor, 3 baris per langkah. Saat viewer terbuka, roda menggulung viewer.
- **Drag baris ke panel seberang:** menyalin item yang ditandai (atau baris yang di-drag bila tidak ada yang ditandai). Konfirmasi timpa/resume sama dengan `c`. `..` tidak bisa di-drag.
- **Drop dari file manager:** terminal menempelkan path file yang di-drop sebagai paste.
  - Di mode browse, bila semua bagian paste adalah path lokal absolut yang ada, item itu diunggah ke folder panel remote.
  - Format yang dikenali: satu path per baris, beberapa path dalam satu baris, kutip shell (`'…'`, `"…"`), escape `\ `, dan `file://` dengan percent-encoding.
  - Teks lain diabaikan, seperti sebelumnya.
- Mouse diabaikan selama ada input atau konfirmasi di baris bawah, agar pilihan tidak berubah di bawah dialog.
- Paste ke kotak chmod/chown kini juga diterima.

## Implementasi
- `Panel.list_rect` dan `Panel.offset` (`Cell`) diisi saat draw (`ui/sftp.rs`). `ListState` dibuat dengan offset frame sebelumnya, sehingga daftar tidak melompat dan hit-test tahu baris mana yang tampil.
- Modul baru `sftp_ui/mouse.rs`:
  - `App::sftp_mouse` dan `App::sftp_drop`;
  - `hit_panels`;
  - `parse_dropped` / `shell_words` / `percent_decode`.
- `SftpView.last_click` (double click) dan `drag_from`.
- `request_copy` (`sftp_ui/keys.rs`): jalur salin bersama untuk `c`, drag, dan drop.
- `Viewer::scroll_by` untuk roda.
- `app.rs`: cabang mouse SFTP memanggil `sftp_mouse`; `sftp_scroll` dihapus.

## Pengujian
- Unit test:
  - `dropped_paths`: satu/banyak path, kutip, escape, `file://` dengan `%20` dan host, serta teks biasa dan path relatif ditolak;
  - `hit_test_uses_offset_and_bounds`.
- Skenario E2E (ditunda sampai diminta; pyte bisa mengirim urutan mouse SGR `\x1b[<0;x;yM` / `m`):
  - klik baris di panel remote, lalu double click folder: masuk;
  - double click file: viewer terbuka, dan roda menggulung isi;
  - drag dari panel lokal ke remote: transfer berjalan, dan konfirmasi timpa muncul bila nama sudah ada;
  - paste `'/tmp/a b.txt'` (bracketed paste `\x1b[200~…\x1b[201~`): file terunggah ke folder remote.
