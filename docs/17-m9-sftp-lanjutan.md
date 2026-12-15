# M9: SFTP lanjutan (transfer paralel, resume, chmod)

> Tanggal: 2026-12-15 · Fitur yang ditunda dari M3.

## Transfer paralel
- Satu transfer (`c`) sekarang menyalin hingga **4 file bersamaan** (`files::PARALLEL`). Folder berisi banyak file kecil jadi jauh lebih cepat karena latency per file tidak lagi ditunggu satu per satu.
- Baris transfer menampilkan file yang sedang aktif. Bila ada beberapa, ditulis seperti `f24.bin +3 ·`.
- Error pertama menghentikan seluruh transfer. `C` membatalkan semua worker.

## Resume
- File yang gagal atau dibatalkan **dibiarkan parsial** di tujuan, tidak dihapus.
- Bila nama file sudah ada di tujuan, dialog timpa sekarang memberi pilihan: `t` timpa · `l` lanjutkan (resume) · `Esc` batal.
- **Lanjutkan** diterapkan per file:
  - ukuran tujuan **sama** dengan sumber: file dilewati
  - tujuan **lebih kecil**: penulisan dilanjutkan dari byte terakhir
  - tujuan lebih besar atau bukan file: ditimpa
- Label transfer diberi akhiran `(lanjutan)`. Kecepatan yang ditampilkan hanya menghitung byte yang benar-benar dikirim (`Progress.skipped_bytes`).
- **Batasan:** resume hanya membandingkan ukuran, tanpa checksum. Bila sumber berubah sejak transfer pertama, pilih `t` timpa.

## chmod
- Tekan `p` pada file atau direktori, atau pada item yang ditandai, lalu ketik mode oktal (`644`, `0755`, `4755`). Untuk satu item, isi awalnya adalah mode saat ini.
- Berlaku di panel lokal maupun remote. Tidak rekursif, dan owner tidak diubah.
- Input yang bukan 1–4 digit oktal ditolak dengan pesan, dan kolom input tetap terbuka.

## Implementasi
- `shelm-ssh::files`:
  - `CopyMode { Overwrite, Resume }`; `copy(..., mode)` merencanakan offset per file, lalu menjalankan `try_for_each_concurrent(PARALLEL, copy_one)`
  - `open_read_at` (seek); `open_write(path, Option<offset>)` (remote: `OpenFlags::WRITE` + seek, tanpa truncate)
  - `Fs::file_size` dan `Fs::chmod` (remote: `set_metadata` dengan `permissions` saja)
  - `Progress.current` menjadi daftar file aktif (`active_files()`), ditambah `skipped_bytes`
- `shelm-tui::sftp_ui`: `SftpInput::Chmod`, `Op::Chmod`, `parse_mode`, pilihan `t`/`l` pada `ConfirmOverwrite`, dan `Job::Copy { mode }`.

## Pengujian
- Unit test:
  - salin paralel 40 file: isi identik, dan hitungan byte serta file tepat
  - resume: file parsial dilanjutkan, file lengkap tidak disentuh (mtime sama), tujuan yang lebih besar ditimpa, `skipped_bytes` benar
  - `Overwrite` tetap menimpa
  - chmod lokal dan `file_size`
  - `parse_mode`
- **E2E** terhadap `linuxserver/openssh-server`:
  - upload folder 50 file (46 MB): tampilan `f24.bin +3`, dan sha256 seluruh file cocok
  - download 200 MB, `C` di 23%: file parsial 56,7 MB tersisa; `c` → `l`: selesai dan sha256 sama dengan server
  - resume **upload** dari file remote parsial 70 MB: sha256 cocok
  - `t` menimpa file lokal 6 byte menjadi 200 MB penuh
  - chmod remote `600` (dicek dengan `stat`), input `999` ditolak, dan 2 file lokal yang ditandai menjadi `750`
  - regresi: mkdir, rename, hapus, dan upload tanpa bentrok nama

## Belum dikerjakan
- Edit di `$EDITOR`, dikerjakan di M10.
- chmod rekursif dan ubah owner.
- Verifikasi checksum setelah resume.
