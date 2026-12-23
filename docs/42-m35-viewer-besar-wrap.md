# M35: viewer untuk file besar dan word wrap

> Tanggal: 2026-12-23 · Backlog SFTP. Sebelumnya viewer menolak file di atas 10 MB (log server sering jauh lebih besar), dan baris panjang hanya bisa dibaca dengan geser horizontal.

## Word wrap
- `w` di viewer menyalakan/mematikan wrap (khusus teks, tidak berlaku untuk hex dump). Hint di baris status berubah menjadi `w no wrap` selama wrap aktif.
- Baris dibungkus sesuai lebar area isi. Lebar karakter Unicode diperhitungkan (`unicode-width`), sehingga karakter lebar tidak terpotong di tengah.
- Nomor baris hanya tampil di potongan pertama.
- Gulir tetap per baris file, sehingga baris yang sangat panjang bisa memenuhi satu layar.
- `h`/`l` (geser horizontal) mati selama wrap.

## File besar (mode paged)
- **Batas:**
  - sampai 10 MB: dimuat penuh seperti sebelumnya;
  - 10 MB–2 GB: mode paged;
  - di atas 2 GB: `File too large to view (max 2 GB)`.
- **Teks atau biner:** ditentukan dari 8 KiB pertama (NUL = biner), sama dengan sebelumnya.
- **Membaca isi:**
  - chunk 1 MB dibaca saat dibutuhkan (`Fs::read_range`), dengan cache 8 chunk (±8 MB);
  - baris yang belum terbaca tampil `loading…`;
  - baris di atas 64 KB dipotong saat ditampilkan.
- **Indeks baris** (teks):
  - scan berurutan di latar mencatat offset awal satu baris tiap 256 baris;
  - progres dikirim tiap ±0,5 detik;
  - selama indeks belum selesai, total baris ditampilkan dengan `+` dan `indexing N%`;
  - baris yang belum terindeks belum bisa dituju.
  - Memorinya kecil: file 2 GB dengan 25 juta baris hanya butuh ±100 ribu titik.
- **Hex:** tanpa indeks (baris = offset / 16), sehingga langsung bisa dituju.
- **Pencarian:**
  - scan berurutan seluruh file di latar (`searching…`), tanpa membedakan huruf besar/kecil ASCII untuk teks dan byte persis untuk hex;
  - kecocokan yang melintasi batas potongan tetap ditemukan;
  - hasilnya mengikuti aturan yang sama dengan mode biasa (berikutnya setelah hasil terakhir, berputar ke awal).
- **Penutupan:** viewer yang ditutup menyalakan token batal, sehingga scan indeks dan pencarian berhenti. Hasil yang datang terlambat untuk viewer lain diabaikan lewat `generation`.

## Implementasi
- `shelm-ssh::files`: `Fs::read_range`, `Fs::reader_at`, `Reader` publik.
- `shelm-tui::viewer`:
  - `Content::Paged`;
  - `ViewReq` (`Chunk`, `Index`, `Search`), `take_requests`, `pump`, `on_chunk`, `on_index`, `on_found`;
  - `index_chunk`, `Scanner`, `pick_hit`, `wrap_line`, `VisRow`.
  - Viewer tidak melakukan I/O sendiri dan bisa dites sinkron.
- `shelm-tui::sftp_ui::jobs`:
  - `Job::View` dan `viewer_jobs`, plus `run_view_job` (indeks mengirim progres lewat channel event);
  - `SftpEvent::ViewChunk` / `ViewIndex` / `ViewFound`;
  - `FetchView` untuk file besar hanya membaca 8 KiB pertama.
- `ui/sftp.rs`: baris layar dari `VisRow`, dan status indeks / pencarian / error.

## Pengujian
- Unit test:
  - `wrap_splits_by_display_width`
  - `paged_text_reads_lines_across_chunks`: file ±3 MB, lompat ke baris di sekitar checkpoint dan batas chunk, sampai baris terakhir
  - `paged_shows_loading_until_chunk_arrives`: request tidak diulang, error baca tampil
  - `paged_search_crosses_chunk_boundaries`
  - `scanner_directions_and_hex`
  - `index_chunk_checkpoints`
  - `read_range_reads_slice`
  - test viewer lama disesuaikan dengan `visible(height, width)`
- Skenario E2E (ditunda sampai diminta):
  - buat log 50 MB di container (`seq 1 5000000 > /config/big.log`), lalu `v` di SFTP: baris pertama tampil cepat dan `indexing N%` naik sampai hilang;
  - `G` ke akhir, `/4999999`, lalu `n`;
  - file biner besar (`head -c 30M /dev/urandom`) tampil sebagai hex;
  - `w` pada file dengan baris panjang membungkus baris;
  - tutup viewer saat indeks berjalan: scan berhenti (pantau trafik SFTP).
- Teks UI direview agent copywriter; teks tidak berubah. Saran opsional yang dipakai: hint `jk scroll` saat wrap aktif (karena `h`/`l` mati). Saran memindah `q close` tidak dipakai karena `Esc` juga menutup viewer.
