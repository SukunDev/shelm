# shelm: aturan kerja

## Branch
- **Semua pekerjaan di branch `development`** (kode, docs, perencanaan). Jangan commit langsung ke `main`.
- `main` dikonsumsi publik dan hanya berisi kode, packaging, README, LICENSE, `docs/10-panduan-pengguna.md`, `docs/21-rilis-paket.md`, `docs/screenshots/`, dan `site/`. Dokumen milestone, keputusan, spec, checklist, `CLAUDE.md`, `.claude/`, dan `scripts/` hanya ada di `development`.
- Membawa perubahan ke `main`: `scripts/sync-main.sh` (merge lalu membuang file internal), periksa, lalu push. Tag rilis dibuat di `main` setelah sinkron.
- Situs GitHub Pages: sumbernya `site/`, diubah di `development` lalu dipublikasikan otomatis oleh `.github/workflows/pages.yml` saat sampai di `main` (lewat `scripts/sync-main.sh` dan push). Teks situs berbahasa Inggris dan lewat copywriter.
- Panduan pengguna dan README tidak boleh me-link dokumen internal (link itu putus di `main`).

## Bahasa
- **Teks yang tampil ke user berbahasa Inggris**: semua teks TUI (label, hint, judul, flash, dialog, bantuan `?`), pesan error dari `shelm-core` / `shelm-ssh` yang muncul di UI, output CLI, dan header file yang dibuat shelm (config baru, session log).
- Komentar kode, pesan commit, README, `docs/`, dan log `tracing` (`shelm.log`) tetap berbahasa Indonesia (keputusan #46 di `docs/00-keputusan.md`).
- Alias input lama berbahasa Indonesia (mis. `ya`/`tidak`, tombol `b`/`t`/`l`) boleh tetap diterima, tetapi tidak pernah ditampilkan.

## Teks UI wajib lewat agent copywriter
Setiap kali **menambah atau mengubah teks yang tampil ke user** (lihat daftar di atas), spawn agent `copywriter` (`.claude/agents/copywriter.md`) **sebelum** teks itu dianggap selesai:
1. Kirim setiap string beserta lokasinya (flash, hint, label form, dialog, kolom daftar, error), situasi kemunculannya, dan batas lebarnya bila ada.
2. Pakai hasilnya. Bila ada usulan yang tidak dipakai, sebutkan alasannya ke user.
3. Di ringkasan akhir, sebutkan bahwa copy sudah direview copywriter.

Bila agent `copywriter` belum terdaftar di sesi ini (agent project dimuat saat sesi dimulai), spawn agent `general-purpose` dengan isi `.claude/agents/copywriter.md` sebagai instruksinya.

## Warna
Jangan menulis `Color::…` langsung di kode tampilan. Pakai fungsi peran di `crates/shelm-tui/src/ui/theme.rs` (`accent()`, `warn()`, `danger()`, `dim()`, `selection()`, …), dan tambahkan peran baru di sana bila belum ada (keputusan #94). Pengecualian: warna aksen per host dan palet emulator terminal.

## Dokumen
Dokumen project ditaruh di `docs/`, satu file per milestone, dan setiap keputusan dicatat di `docs/00-keputusan.md`.
