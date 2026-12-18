# M18: Viewer SFTP dan waktu lokal

> Tanggal: 2026-12-18 · Fitur yang ditunda dari M3 dan M10.

## Viewer file (read-only)
- `v` (atau `F3`) pada file di panel SFTP, lokal maupun remote, membuka viewer yang menutupi kedua panel. Baris transfer tetap tampil di bawahnya.
- File **teks** tampil dengan nomor baris:
  - UTF-8 rusak diganti `�`;
  - CR di akhir baris dibuang;
  - tab diekspansi ke kelipatan 8 kolom;
  - karakter kontrol, termasuk ESC, diganti `·`. Escape sequence di dalam file tidak bisa merusak tampilan TUI.
- File **biner** (ada byte NUL di 8 KiB pertama, aturan yang sama dengan edit) tampil sebagai **hex dump** gaya `xxd`: offset, 16 byte hex, dan kolom ASCII. Judul menandainya `· hex`.
- Batas **10 MB**, sama dengan edit. File yang lebih besar ditolak sebelum diunduh: `File too large to view (max 10 MB)`.
- Selama file dibaca muncul `Opening <nama>…`. Bila gagal: `Failed to open file: <error>`.
- **Tombol viewer:**

  | Tombol | Fungsi |
  |---|---|
  | `j` `k` / `↓` `↑` | scroll satu baris |
  | `Space` / `PgDn`, `b` / `PgUp` | satu halaman |
  | `Ctrl+d` / `Ctrl+u` | setengah halaman |
  | `g` / `G` | awal / akhir |
  | `h` `l` / `←` `→` | geser horizontal 8 kolom; `0` kembali ke kolom pertama |
  | `/` | cari (teks: tanpa membedakan huruf besar/kecil; hex: urutan byte persis) |
  | `n` / `N` | hasil berikutnya / sebelumnya, berputar di ujung file |
  | `q` / `Esc` / `F3` | tutup |

- Hasil pencarian disorot kuning dan diletakkan di sepertiga atas layar. Bila tidak ada hasil, baris status menampilkan `No match for "…"`, dengan query dipotong maksimal 30 karakter.
- Baris status: `1–35 of 2401` lalu hint `hjkl scroll · / search · n/N next/prev · q close`.
- Pesan `e` pada file biner sekarang menunjuk ke viewer: `Binary files can't be edited · press v to view`.

## Waktu lokal
- Kolom waktu ubah di panel SFTP sekarang memakai **zona waktu lokal**: `TZ`, lalu `/etc/localtime`. Bila tidak terbaca, UTC.
- Session log (M17) tetap memakai UTC, karena isinya memang berlabel `UTC` / `Z`.

## Implementasi
- `crates/shelm-tui/src/viewer.rs`:
  - `Viewer` (isi `Text(Vec<String>)` atau `Hex(Vec<u8>)`), `text_lines`, `hex_line`, `find`, `key`.
  - Baris hex dibangkitkan hanya untuk bagian yang tampil. Hex dump 10 MB yang dibuat sekaligus bisa memakan ±65 MB.
  - Tinggi area terakhir disimpan di `Cell` untuk PgUp/PgDn.
- `sftp_ui`:
  - `SftpView.viewer`, `Job::FetchView` (`Fs::read_all` dengan `VIEW_LIMIT`, lalu `Viewer::new` di `spawn_blocking` agar teks besar tidak menahan thread UI), dan `SftpEvent::ViewReady`.
  - Flash "Opening…" dihapus saat viewer terbuka.
  - Selama viewer terbuka, semua tombol (dan paste ke kolom pencarian) masuk ke viewer.
- `ui/sftp.rs`: `draw_viewer`. Hint browse ditambah `v view`, diletakkan sebelum `e edit`.
- Waktu lokal: dependency langsung `jiff` (`std`, `tz-system`, `tzdb-zoneinfo`, `tzdb-bundle-platform`). Crate ini sudah ada di lockfile lewat `russh-sftp`. Pure Rust, aman untuk binary musl, dan di Windows memakai database zona bawaan.
  - `format_time` memakai `TimeZone::try_system()` yang di-cache di `OnceLock`.
  - `format_time_in` dites dengan zona tetap.
- Teks UI direview agent copywriter (keputusan #50).

## Pengujian
- Unit test:
  - teks aman (tab, CR, ESC, BEL, UTF-8 rusak)
  - tata letak hex dump
  - scroll dan geser yang dibatasi
  - pencarian teks (berputar, mundur, tidak ditemukan, Esc)
  - pencarian byte di mode hex
  - `format_time_in` (UTC, WIB melewati tengah malam, nilai di luar jangkauan)
- **E2E 15/15** terhadap `linuxserver/openssh-server`, shelm di pty dengan layar dibaca `pyte`:
  - kolom waktu `notes.txt` (mtime 23:30 UTC) tampil `2026-12-19 06:30` di WIB
  - viewer teks: nomor baris, tab, `1–35 of 2401`, pencarian `needle` ke baris 1500, `G` ke baris terakhir yang berisi escape sequence (tampil `·[31mred·[0m`), dan `No match for "zzzz"`
  - `e` pada file biner menyarankan `v`; `v` menampilkan hex `00000000  7f 45 4c 46` dengan judul `hex · read-only`
  - file 11 MB ditolak

## Batasan
- Viewer membaca seluruh file (maks 10 MB) ke memori. File yang lebih besar belum bisa dibuka sebagian.
- Tidak ada *word wrap*. Baris panjang dibaca dengan geser horizontal.
