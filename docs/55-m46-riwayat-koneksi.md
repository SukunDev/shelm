# M46: riwayat koneksi

> Tanggal: 2026-12-23 · Roadmap 2.4 ([`48-roadmap.md`](48-roadmap.md)), keputusan #91.

## Pemakaian
- `H` di daftar host, atau palette **Connection history**.
- Satu baris per koneksi, terbaru di atas:
  ```
  2026-12-23 14:05  Web             tester@127.0.0.1:2222   shell   3m 05s  closed
  2026-12-23 14:02  Down            tester@127.0.0.1:2299   shell           failed: failed to connect …
  ```
  Di bawah 100 kolom, tahun tidak ditampilkan (`12-23 14:05`). Nama dan alamat yang terlalu panjang dipotong dengan `…`, dan kolom status selalu mendapat minimal 12 karakter.
- Status:

| Status | Warna | Arti |
|---|---|---|
| `open` | cyan | masih tersambung di shelm ini |
| `closed` | hijau | ditutup user, shell selesai (`exit`), atau shelm ditutup |
| `disconnected` | kuning | koneksi putus |
| `failed: <alasan>` | merah | connect gagal; durasi kosong |
| `unknown` | abu-abu | tanpa akhir dari jalan shelm sebelumnya (berhenti mendadak), atau dari shelm lain |

- **Tombol:**
  - ketik untuk menyaring (nama, alamat, status; mis. `failed`);
  - `↑↓` / PageUp / PageDown untuk bergerak;
  - `Enter` connect lagi dengan jenis pane yang sama (shell atau SFTP). Bila host sudah dihapus: `Host "<nama>" no longer exists`;
  - `Ctrl+D` menghapus semua riwayat, dengan konfirmasi `Clear all N history entries? y yes  n cancel`;
  - `Esc` menutup panel.

## Penyimpanan
- `~/.local/state/shelm/history.jsonl`, permission 0600, satu event JSON per baris:
  - `start`: id, waktu, id host, nama, `user@alamat:port`, jenis;
  - `end`: id, waktu, `closed` / `disconnected`;
  - `fail`: data seperti `start`, ditambah alasan.
- **Append-only.** Setiap event ditulis langsung, sehingga crash tidak merusak riwayat. Record tanpa `end` tampil `unknown`.
- **Batas:** saat start, file dipadatkan ulang (`compact`) menjadi maksimal 1000 record terbaru, dan record yang dimulai sebelum `log_retention_days` dibuang (0 = tanpa batas umur). File ditulis ulang secara atomik.
- **Privasi:** tidak ada password, passphrase, key, isi sesi, atau perintah yang disimpan. Alasan gagal dipangkas menjadi satu baris (≤160 karakter, tanpa karakter kontrol).

## Yang dicatat
- Pane **terminal** saat tersambung (koneksi pertama atau sambung ulang). Setiap sambung ulang menjadi record baru.
- Pane **SFTP** saat siap.
- Gagal connect (bukan percobaan sambung ulang di latar).
- Akhir record:
  - pane ditutup → `closed`;
  - shell selesai atau server menutup sesi → `closed`;
  - koneksi putus (terminal dan SFTP) → `disconnected`;
  - shelm ditutup → `closed`.
- **Tidak dicatat:** port forwarding, snippet, monitoring, dan pengecekan specs.

## Perubahan
| File | Isi |
|---|---|
| `crates/shelm-core/src/history.rs` (baru) | `Event`, `Record`, `append`, `records`, `load`, `compact`, `clear`, `short_reason` |
| `crates/shelm-core/src/paths.rs` | `history_file()` |
| `crates/shelm-tui/src/history_ui.rs` (baru) | Pencatatan per pane (`history_start/end/fail/close_all/compact`), panel dan tombolnya |
| `crates/shelm-tui/src/ui/history.rs` (baru) | Tampilan panel |
| `crates/shelm-tui/src/tabs.rs`, `sftp_ui/jobs.rs` | Hook tersambung, putus, tutup, gagal, dan keluar |
| `crates/shelm-tui/src/actions.rs`, `app.rs`, `palette.rs`, `ui/mod.rs` | Aksi `history` (`H`), modal, `connect_source`, baris bantuan |

## Kompatibilitas
- File baru; tidak ada format lama yang berubah.
- `H` di daftar host sebelumnya kosong. Tombol ini bisa diubah lewat `[keys.hosts] history = …`.

## Copy
Direview agent copywriter. Usulan yang dipakai:
- tombol `H` (bukan `y`, yang di semua dialog berarti "yes");
- jenis `shell` / `sftp` (bukan `ssh`, karena SFTP juga lewat SSH);
- status `unknown` untuk record dari jalan sebelumnya yang tidak berakhir;
- durasi `1d 01h`;
- potongan dengan `…`;
- `Ctrl+D clear all`;
- konfirmasi `y yes  n cancel` dan bentuk tunggal `Clear 1 history entry?`;
- `Host "<nama>" no longer exists`.

Copywriter juga menemukan dua masalah, yang sudah diperbaiki:
- lebar baris yang membuat status hilang di terminal 80 kolom;
- `Enter` pada record SFTP yang membuka shell.

Temuan di luar scope dicatat untuk M52: label palette `Scroll history up/down`, dan `No matches.` bertitik di panel snippet.

## Uji
- **Unit:**
  - `history::merge_events_newest_first` (termasuk baris rusak dan permission 0600);
  - `history::compact_keeps_newest_within_age_and_clear`;
  - `history::reason_is_one_short_line`;
  - `history_ui::filter_matches_name_address_and_status`;
  - `history_ui::durations`.

  Total workspace: 273 test lulus.
- **E2E** (pty + pyte, container `shelm-e2e-ssh`): **20/20 lulus**.
  - **A.** Connect lalu `exit`: `start` + `end closed`, jenis terminal, `tester@127.0.0.1:2222`, durasi ≥ 2 detik.
  - **B.** Port tertutup: `fail` dengan alasan `Connection refused`.
  - **C.** Pane SFTP: `start` dengan jenis `sftp`.
  - **D.** Proses `sshd-session` dimatikan di server: `end disconnected`.
  - **E.** Panel `H`:
    - baris `closed`, `failed:`, `shell`, `sftp`;
    - filter `failed` hanya menampilkan Down;
    - `Enter` pada record Web menutup panel dan membuka tab baru.
  - **F.** `history.jsonl` tanpa password, permission 0600.
  - **G.** Keluar dengan sesi terbuka: semua record ditutup.
  - **H.** `Ctrl+D`: konfirmasi muncul, lalu `y` menampilkan `Connection history cleared`, file terhapus, dan panel menampilkan `No connections yet`.
