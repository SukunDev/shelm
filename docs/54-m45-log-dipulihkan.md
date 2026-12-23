# M45: session log dipulihkan setelah shelm dibuka lagi

> Tanggal: 2026-12-23 · Roadmap 2.3 ([`48-roadmap.md`](48-roadmap.md)), keputusan #90.

## Masalah
Snapshot sesi (`session.json`) memulihkan tab, split, isi layar, dan folder, tetapi tidak menyimpan status rekaman. Rekaman yang dinyalakan manual dengan `^a g` hilang setelah shelm ditutup dan dibuka lagi. Pilihan user mematikan rekaman di pane dengan host `log = true` juga hilang, sehingga rekaman menyala lagi.

## Perilaku
- **Setelan dan status runtime dipisah:**
  - `log` di `hosts.toml` adalah setelan per host/grup, dan tidak pernah diubah oleh fitur ini;
  - `session.json` menyimpan status per pane:
    - `logging`: pane sedang merekam saat disimpan, termasuk rekaman yang dinyalakan lewat `^a g`;
    - `log_off`: user mematikan rekaman di pane itu;
    - `log_path`: file log yang sedang dipakai.
- **Saat pane yang dipulihkan tersambung,** rekaman dimulai lagi bila `logging` dan bukan `log_off`:
  - selalu ke **file baru** (`create_unique`); file lama tidak pernah ditimpa atau ditambahi;
  - header file baru berisi `# continued from: <path file lama>`. Bila path lama tidak diketahui (pane masih menunggu sambung ulang saat disimpan), headernya `# continued from an earlier session`;
  - muncul flash `Session log resumed in a new file: <path>`; bila gagal, `Failed to resume session log: <e>`.
- **`log_off` tetap berlaku** setelah pemulihan, jadi host `log = true` tidak menyalakan rekaman lagi di pane itu.
- Pane yang tidak merekam tetap tidak merekam, dan tidak ada flash.
- Pane yang sedang menunggu sambung ulang saat snapshot disimpan tetap dianggap merekam, sehingga status rekamannya tidak hilang di antara dua penyimpanan.

## Perubahan
| File | Isi |
|---|---|
| `crates/shelm-tui/src/snapshot.rs` | `PaneSnap.{logging, log_off, log_path}` (`serde(default)`), diisi saat menyimpan dan dipakai saat memulihkan |
| `crates/shelm-tui/src/tabs.rs` | `Pane.log_resume` |
| `crates/shelm-tui/src/session_log.rs` | `SessionLog::create(…, continued_from)`, `start_log` memakai `log_resume`, `auto_log` melanjutkan rekaman dengan flash |

## Kompatibilitas
- `session.json` dari versi sebelumnya tetap terbaca, karena field baru punya nilai bawaan `false` / kosong; ada unit test untuk ini.
- Versi snapshot tidak naik.
- `hosts.toml` dan `settings.toml` tidak berubah.
- Snapshot disimpan sebelum log ditutup saat keluar (urutan yang sudah ada), sehingga status `logging` tersimpan benar.

## Copy
Direview agent copywriter: dua teks flash dan dua baris header disetujui apa adanya. Usulan opsional yang dipakai: error khusus `Failed to resume session log: …` untuk jalur pemulihan. Usulan opsional yang tidak dipakai: bentuk `# continued from: unknown (earlier session)`, karena kalimat lengkap lebih jelas dan baris ini jarang muncul.

## Uji
- **Unit:**
  - `session_log::continued_log_is_a_new_file_that_names_the_old_one`: file baru, header `continued from`, dan file lama tidak berubah;
  - `snapshot::log_state_is_optional_in_old_snapshots`.

  Total workspace: 268 test lulus.
- **E2E** (pty + pyte, container `shelm-e2e-ssh`, keluar dengan "quit & keep session"): **15/15 lulus**.
  - **A.**
    - `^a g` merekam `MARK-ONE-2`, dan `session.json` berisi `logging: true` dan `log_path`.
    - Setelah dibuka lagi muncul flash `Session log resumed in a new file`, dan ada dua file.
    - File baru berisi `# continued from: <file lama>` dan `MARK-TWO-4`, sementara file lama tidak berubah.
  - **B.** Host `log = true`, lalu `^a g` mematikan rekaman: `session.json` berisi `log_off: true`, dan setelah dibuka lagi tidak ada file log baru.
  - **C.** Regresi: tanpa log tetap tanpa file log, dan tanpa flash.

## Catatan
- Rekaman berlanjut di **file baru**, bukan di file lama, agar file lama tetap utuh dan setiap file mencakup satu rentang waktu. Ini juga cocok dengan pembersihan otomatis berdasarkan umur file (M29).
