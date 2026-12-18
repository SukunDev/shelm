# M10: Edit file SFTP di `$EDITOR`

> Tanggal: 2026-12-15 · Milestone terakhir roadmap M6–M10 (ADR #34).

## Cara pakai
- Di panel SFTP, tekan **`e`** (atau `F4`) pada sebuah file.
- shelm menyerahkan layar ke editor: `$VISUAL`, lalu `$EDITOR`, lalu `vi`. Perintah dijalankan lewat `sh`, jadi `EDITOR="code -w"` juga bisa.
- Simpan lalu tutup editor, maka shelm kembali:
  - **file remote:** perubahan diunggah ke server dengan pesan "Disimpan ke server". Permission file di server tetap.
  - **file lokal:** diedit langsung di tempat.
  - tidak ada perubahan: "Tidak ada perubahan".
- File yang ditolak:
  - lebih dari **10 MB**
  - **biner** (ada byte NUL di 8 KB pertama)

## Pengaman
- **Konflik:** bila file di server berubah sejak dibuka (ukuran atau mtime berbeda), muncul pilihan `t` timpa · `Esc` batal. Batal berarti salinan lokal **disimpan** dan path-nya ditampilkan.
- **Gagal simpan** (misalnya koneksi putus): salinan lokal disimpan, dengan pesan `Gagal menyimpan: … · salinan di /tmp/shelm-edit-…/nama`.
- **Editor keluar dengan kode ≠ 0** (misalnya `:cq` di vim, atau editor tidak ditemukan sehingga keluar dengan kode 127): perubahan tidak diunggah, dan salinan disimpan bila isinya berubah.
- Salinan sementara ada di direktori `shelm-edit-*` milik user (0700), dan dihapus otomatis bila tidak dibutuhkan lagi.
- Selama editor terbuka, pane terminal, forward, dan transfer **tetap berjalan** di background. Yang berhenti hanya input dan gambar layar shelm. Ctrl+C di editor tidak mematikan shelm.

## Implementasi
- `shelm-tui::termmode` (baru): `enable_extras` / `disable_extras` (dipindah dari `main.rs`), serta `suspend` / `resume` (raw mode + alternate screen).
- `shelm-tui::edit` (baru):
  - `EditJob`, `fetch` (stat, baca maks 10 MB, cek biner, salin ke `TempDir`), dan `push` (cek `stat_sig`, lalu `write_all`)
  - `PushOutcome`, `spawn_editor`, `editor_cmd_from`, `keep_copy`
- `App::run`:
  - `pending_editor` memicu: `EventStream` dilepas, `termmode::suspend`, lalu child editor dijalankan sebagai cabang `select!`
  - cabang draw dinonaktifkan selama editor berjalan
  - setelah editor selesai: `resume`, `terminal.clear()`, `EventStream` baru, resize, lalu `finish_edit`
- `sftp_ui`: tombol `e`, `Job::FetchEdit` / `Job::PushEdit`, `SftpEvent::EditReady` / `EditPushed`, dan `SftpInput::EditConflict`.
- `shelm-ssh::files`: `stat_sig`, `read_all(limit)`, `write_all`, dan `is_binary`.

## Pengujian
- Unit test:
  - urutan editor
  - `fetch`/`push` lokal, termasuk penolakan file biner
  - `read_all` menolak file di atas batas
  - `stat_sig` berubah setelah file ditulis
- **E2E** terhadap `linuxserver/openssh-server`:
  - `EDITOR` = skrip `sed`: file server menjadi `nilai=baru`, permission `640` tetap, dan direktori sementara terhapus
  - `vim` interaktif di sebelah pane terminal yang mencetak penghitung tiap detik: layar vim tampil sendirian, `:wq` mengembalikan layar shelm utuh, penghitung terus berjalan selama vim terbuka, dan server berisi hasil edit
  - `EDITOR=true`: "Tidak ada perubahan"
  - file biner dan file 11 MB ditolak
  - editor keluar dengan kode 3: server tidak berubah, dan salinan berisi hasil edit
  - editor tidak ditemukan: "Editor keluar dengan kode 127"
  - konflik: `Esc` menyimpan salinan dan server tidak disentuh; `t` menimpa
  - edit file di panel lokal
  - server dimatikan saat editor terbuka: "Gagal menyimpan … salinan di …", dan salinannya ada

## Batasan
- Ctrl+Z di dalam editor ikut menghentikan editor, dan shelm menunggu sampai editor dilanjutkan (`fg`).
- ~~Tidak ada pratinjau (viewer) tanpa edit~~: viewer read-only ada sejak M18 (`v`).
