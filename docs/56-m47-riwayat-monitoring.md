# M47 (+M51): riwayat monitoring di disk dan info jaringan

> Tanggal: 2026-12-23 · Roadmap 2.2 dan 4.4 ([`48-roadmap.md`](48-roadmap.md)), keputusan #92. M51 (info jaringan) digabung ke sini karena memakai probe dan mekanisme pengumpulan yang sama.

## Perilaku
- **Pengumpulan:** setiap sampel live (tiap 5 detik di daftar host, tiap 15 detik saat tab sesi tampil) menambah rata-rata menit berjalan per host. Saat menit berganti, rata-rata menit sebelumnya ditulis ke disk. Saat shelm ditutup, menit yang belum selesai ikut ditulis. Data hanya terkumpul selama host tersambung.
- **Tampilan** (kolom SERVER di detail host):
  ```
   24h   CPU               ▁ max 8% · RAM               ▄ max 40%
   1h    CPU ▂▂▂▂▂▂▂▂▂▂▂▃ max 90% · RAM ▅▅▅▅▅▅▅▅▅▅▅▅ max 50%
   Net   ↓ 1.5 MB/s  ↑ 512 B/s · eth0, wg0
  ```
  - `1h`: 12 kolom × 5 menit. `24h`: 24 kolom × 1 jam (dikurangi bila sempit; di bawah ±45 kolom hanya CPU).
  - Kolom tanpa data berupa spasi; 0% tetap digambar `▁`.
  - `max` adalah rata-rata per menit tertinggi dalam jendela itu.
  - Riwayat tampil juga saat host tidak tersambung, dan saat specs belum ada atau gagal.
  - **Prioritas saat ruang terbatas:**
    - saat live: `24h` sejajar dengan `Net` (4); `Cores` dan `OS` (5) dibuang lebih dulu; `1h` paling akhir (6), karena sparkline live di baris CPU dan RAM sudah menunjukkan menit-menit terakhir;
    - tanpa live: `1h` dan `24h` sama-sama prioritas 4.
- **Jaringan:** probe live menambah baris `net=` dari `/proc/net/dev` (tanpa kutip tunggal, cocok dengan `sh -c '…'`).
  - Laju dihitung dari selisih total byte semua interface selain loopback dan dibagi selang waktu antarsampel.
  - Penghitung yang mundur (interface dibuat ulang) dilewati.
  - Nama interface yang punya trafik ditampilkan, maksimal 3 ditambah `+N`.

## Penyimpanan dan batas
- Lokasi: `~/.local/state/shelm/metrics/<host>.bin`. Folder 0700, file 0600, nama file dari id host dengan karakter selain `[A-Za-z0-9_-]` diganti `_`.
- **Format ring berukuran tetap:**
  - header `SHLMMET1` (8 byte), lalu 1440 slot × 8 byte = **11.528 byte** per host;
  - setiap slot berisi menit sejak epoch (u32), CPU % × 100 (u16), dan RAM % × 100 (u16); `0xFFFF` berarti tidak ada nilai;
  - slot untuk menit `m` ada di indeks `m mod 1440`, jadi menulis satu menit hanya menimpa 8 byte. File tidak pernah tumbuh, dan slot yang lebih tua dari 24 jam dianggap kosong.
- **Batas total:** 11,5 KB × jumlah host di `hosts.toml`. File host yang dihapus dibuang saat host dihapus dan saat shelm dibuka (`prune`). File yang rusak atau berukuran salah diisi ulang kosong.
- Tanpa database dan tanpa dependency baru. Untuk tampilan, file dibaca ulang paling sering sekali per menit (cache di memori), ditambah menit yang sedang berjalan.

## Perubahan
| File | Isi |
|---|---|
| `crates/shelm-core/src/metrics.rs` (baru) | `record`, `load`, `remove`, `prune`, `summarize`, format ring |
| `crates/shelm-core/src/specs.rs` | Probe `net=`, `NetDev`, `parse_net`, `LiveSample.net` |
| `crates/shelm-core/src/paths.rs` | `metrics_dir()` |
| `crates/shelm-tui/src/specs_ui.rs` | Laju jaringan di `LiveState`, `MinuteAcc`, `metrics_add/flush_all/prune/points`, file dihapus bersama host |
| `crates/shelm-tui/src/ui/hosts.rs` | Baris `Net`, `history_line` (`1h`/`24h`), prioritas, riwayat juga tanpa specs |
| `crates/shelm-tui/src/app.rs`, `tabs.rs` | Field cache, prune saat start, flush saat keluar |

## Kompatibilitas
- Tidak ada setelan atau format lama yang berubah. Data hanya ditambah ke folder state.
- Server tanpa `/proc/net/dev` tidak menampilkan baris `Net`. Server tanpa `/proc` sama sekali tetap ditandai `unsupported` seperti sebelumnya.

## Copy
Direview agent copywriter dan semua teks disetujui apa adanya:
- `Net` dengan `↓`/`↑`, sama dengan panel forward;
- label `1h` / `24h`;
- `max` (bukan `peak`);
- spasi untuk kolom kosong.

Temuannya bahwa "No data yet" menyembunyikan riwayat yang tersimpan sudah diperbaiki: riwayat tetap tampil walau specs belum ada atau gagal.

## Uji
- **Unit:**
  - `metrics::ring_file_has_fixed_size_and_wraps`: 3 hari data tetap 11.528 byte, permission 0600, hanya 24 jam terakhir terbaca, dan kosong sehari kemudian;
  - `metrics::values_round_trip_and_none`;
  - `metrics::corrupt_file_is_reset_and_prune_removes_unknown_hosts`;
  - `metrics::summarize_buckets_and_max`;
  - `specs::parses_net_dev` (loopback dibuang, `wg0:12` tanpa spasi, segmen rusak, tanpa kutip tunggal di skrip);
  - `ui::hosts::history_and_net_rows`: baris `1h`/`24h` dengan `max`, baris `Net`, prioritas saat live dan ruang terbatas, tanpa specs, dan mode sempit hanya CPU.

  Total workspace: 279 test lulus.
- **E2E** (pty + pyte, container `shelm-e2e-ssh`, menunggu satu batas menit): **11/11 lulus**.
  - **A.** Setelah menit berganti:
    - `metrics/web.bin` dibuat, 11.528 byte, file 0600, folder 0700;
    - saat live: baris `24h   CPU … max 5% · RAM … max 38%` dan `Net   ↓ 323 B/s  ↑ 519 B/s · eth0`; `1h` dibuang lebih dulu karena ruang terbatas.
  - **B.** Keluar lalu buka lagi tanpa connect: ukuran file tetap, baris `1h` tampil dari disk, dan tidak ada baris `Net`.
  - **C.** Host dihapus dari `hosts.toml`: file-nya dibuang saat shelm dibuka.
- Catatan: putaran E2E pertama menemukan bahwa saat live, baris riwayat tidak pernah terlihat karena prioritasnya kalah dari baris live. Prioritasnya sudah diperbaiki (lihat bagian Perilaku), dan ada unit test untuk kasus itu.
