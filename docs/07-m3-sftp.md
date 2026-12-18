# M3 selesai: SFTP

> Tanggal: 2026-12-15 · Melanjutkan [`06-m2-multi-sesi.md`](06-m2-multi-sesi.md)

## Status roadmap
| Milestone | Status |
|---|---|
| M0 Spike | ✅ teknis (uji manual oleh user masih menunggu) |
| M1 Host manager | ✅ |
| M2 Multi-sesi | ✅ |
| **M3 SFTP** | ✅ |
| M4 Port forwarding | ⬜ berikutnya |
| M5 Snippets | ⬜ |

## Cara membuka
| Dari | Tombol | Hasil |
|---|---|---|
| Daftar host | `s` | SFTP di **tab baru** (koneksi baru) |
| Pane terminal | `^a s` | SFTP sebagai **split di samping** terminal, memakai koneksi yang sama tanpa login ulang |

SFTP adalah jenis pane biasa, jadi bisa digabung dengan fitur M2: split, zoom, pindah fokus, dan tutup dengan `^a x`.

## Tampilan
```
╭ Lokal: ~ ─────────────────────────╮╭ deploy@203.0.113.10: /var/www ───────╮
│  ..                               ││  ..                                  │
│  upload/        <DIR>  2026-12-15 ││  app/          <DIR>  2026-12-14 …   │
│* build.zip     45.0 MB 2026-12-15 ││  .env           1.2 KB 2026-12-01 …  │
╰───────────────────────────────────╯╰──────────────────────────────────────╯
 ↑ ███████████░░░░░░░░░  56%  11.8 MB/s  build.zip   build.zip → /var/www
 Tab sisi · Enter/⌫ buka/naik · Space tandai · c salin ⇄ · r rename · m mkdir · D hapus · / filter · . hidden · C batal
```
- Panel kiri lokal, panel kanan remote. Panel aktif bergaris aksen. Saat dibuka, panel remote yang aktif.
- Direktori diurutkan lebih dulu (biru, akhiran `/`), symlink berakhiran `@`, item yang ditandai diberi `*` kuning.
- Kolom ukuran dan waktu ubah. Waktu ditampilkan dalam **UTC** (sejak M18: zona waktu lokal).

## Tombol
| Tombol | Aksi |
|---|---|
| `Tab` | pindah panel |
| `j k ↑ ↓ PgUp PgDn g G` | navigasi (roda mouse juga bisa) |
| `Enter` `l` `→` | masuk direktori |
| `⌫` `h` `←` | naik ke induk; kursor kembali ke direktori asal |
| `~` | ke home (lokal: `$HOME`; remote: direktori login) |
| `Space` / `Insert` | tandai item |
| `a` | tandai semua / hapus tanda |
| `c` / `F5` | **salin ke panel seberang**: dari lokal berarti upload, dari remote berarti download. Bisa rekursif |
| `r` / `F2` | ganti nama |
| `m` / `F7` | buat direktori |
| `D` / `Del` / `F8` | hapus, rekursif untuk direktori, dengan konfirmasi |
| `/` | filter nama di panel aktif; `Esc` menghapus filter |
| `.` | tampilkan atau sembunyikan file tersembunyi |
| `R` / `Ctrl+r` | muat ulang |
| `C` | batalkan transfer yang sedang berjalan |

## Perilaku
- **Konfirmasi timpa:** bila ada item dengan nama yang sama di direktori tujuan, shelm meminta konfirmasi sebelum menyalin.
- **Transfer:**
  - Berjalan di background, jadi kamu bisa tetap navigasi atau pindah tab selama transfer.
  - Datanya di-stream dengan buffer 256 KiB.
  - Progress yang ditampilkan: persen, kecepatan, dan file yang sedang disalin.
  - Panel tujuan dimuat ulang setelah selesai.
  - Tiga riwayat transfer terakhir tetap ditampilkan.
- **Hapus rekursif di remote:** isi direktori dikumpulkan lebih dulu, lalu dihapus dari yang paling dalam. Menghapus `/` ditolak.
- Menutup pane SFTP membatalkan transfer yang masih berjalan. Koneksi baru diputus bila tidak ada pane lain yang memakainya.

## Implementasi
- `shelm-ssh::files`:
  - `Fs::{Local, Remote}` menyediakan antarmuka yang sama: `list`, `mkdir`, `rename`, `remove`, `exists`, `home`.
  - `copy()` menyalin secara rekursif dengan `Progress` yang bisa dibaca kapan saja dan dibatalkan.
  - `open_sftp()` membuka subsystem `sftp` di atas koneksi yang ada (`russh-sftp 4.0`).
- `shelm-tui::sftp_ui`: state dua panel, operasi async lewat `AppEvent::Sftp`, dan antrian transfer. UI digambar ulang setiap 150 ms selama ada transfer berjalan.

## Pengujian
- Unit test:
  - `files`: helper path, salin rekursif lokal dengan hitungan byte/file, rename, hapus, penolakan hapus root, pembatalan
  - `sftp_ui`: format ukuran dan waktu, baris panel (`..`, hidden, filter), target operasi (ditandai atau dipilih)
- **E2E M3 15/15** terhadap container openssh-server:
  - SFTP terbuka dengan dua panel
  - download file, dan isinya dicek
  - upload direktori rekursif berisi file 3 MB, **sha256 cocok di server**
  - konfirmasi timpa
  - mkdir, rename, dan hapus di remote, serta hapus direktori secara rekursif
  - `^a s` di samping terminal tanpa prompt login
  - keluar bersih
- Regresi: E2E host manager 42/42 dan E2E M2 18/18 tetap lulus.

## Belum dikerjakan (ditunda)
- ~~Transfer paralel per file~~ dan ~~resume transfer yang terputus~~: selesai di M9, lihat [`17-m9-sftp-lanjutan.md`](17-m9-sftp-lanjutan.md).
- ~~Edit file di `$EDITOR`~~: selesai di M10, lihat [`18-m10-sftp-edit.md`](18-m10-sftp-edit.md). ~~Preview tanpa edit~~: selesai di M18, lihat [`25-m18-sftp-viewer.md`](25-m18-sftp-viewer.md).
- ~~Ubah permission (chmod)~~: selesai di M9. Ubah owner belum.
- ~~Waktu dalam zona waktu lokal~~: selesai di M18.
- Drag & drop dan seleksi dengan mouse.
