# M14: Redesign layar host: grid kartu

> Tanggal: 2026-12-16 · Permintaan user: tampilan lebih modern, mulai dari layar host management.

## Keputusan user
- **Gaya: grid kartu** seperti layar utama Termius. Host tampil sebagai kartu per grup, dan detail host terpilih ada di bawah.
- **Tambahan:**
  - filter per grup/tag
  - info OS di kartu
  - waktu terakhir connect (bisa dipakai untuk mengurutkan)
  - satu tema warna yang konsisten

## Tampilan
```
 ⌕ Cari host…  /                                               urut nama o
  Semua 7   Production 4   Staging 2   Tanpa grup 1   #db 2       [ ] filter

 PRODUCTION · 4
 ╭───────────────────────────────╮ ╭───────────────────────────────╮
 │ ● Web Prod          2 jam     │ │ ○ DB Master                   │
 │ deploy@10.0.1.10              │ │ root@10.0.1.20                │
 │ Ubuntu 24.04 · #web           │ │ #db                           │
 ╰───────────────────────────────╯ ╰───────────────────────────────╯
───────────────────────────────────────────────────────────────────────────
 Web Prod  ●  1 sesi aktif · dipakai 2 jam lalu │ SERVER  diambil 5 mnt lalu
 Alamat   deploy@10.0.1.10                      │ OS     Ubuntu 24.04.1 LTS · x86_64
 Key      Deploy VPS (keychain)                 │ RAM    ████░░░░░░ 1,2 GB/3,8 GB 32%
 Grup     Production  · #web                    │ Disk   ██████░░░░ 24 GB/40 GB 60%
```
- **Kartu** berisi tiga baris:
  1. status (`●` tersambung, `◐` menyambung, `○` tidak ada sesi), nama, dan waktu terakhir connect
  2. `user@host[:port]`
  3. OS ringkas dari specs M12 (misalnya "Ubuntu 24.04", "Debian 12", "Alpine 3.24"), dengan `#tag`. Bila konfigurasi host salah (misalnya jump host tidak ada), baris ini menampilkan errornya.
- Kartu terpilih ditandai border tebal berwarna aksen dan latar yang lebih terang.
- Lebar kartu minimal 30 kolom. Jumlah kolom menyesuaikan lebar terminal, dan kartu direntangkan sampai pas.
- Grid bisa di-scroll. Indikator `▲` / `▼` muncul bila masih ada kartu di atas atau di bawah.
- **Panel detail adaptif:**
  - area cukup tinggi (≥ 26 baris): 2 kolom, Koneksi | Server
  - area lebih pendek: 1 baris ringkasan (`Nama · OS · RAM x% · Disk y% · key … · via …`)
- **Bantuan `?`** tampil dua kolom (Daftar host | Di dalam sesi) bila terminal ≥ 124 kolom, sehingga tidak lagi terpotong.
- **Tema** (`ui/theme.rs`) memakai aksen cyan, hijau/kuning/merah untuk status dan level, magenta untuk tag, dan abu untuk teks sekunder. Hanya warna 16/256, jadi aman di terminal tanpa true color.

## Tombol (daftar host)
| Tombol | Aksi |
|---|---|
| `h j k l` / panah | pindah kartu. Kiri/kanan berurutan, atas/bawah di kolom yang sama, menyeberang grup |
| `g` `G`, PgUp/PgDn | kartu pertama/terakhir, satu layar ke atas/bawah |
| `]` / `[` | filter berikut/sebelumnya: Semua → tiap grup → tiap `#tag` |
| `o` | urut per grup (nama) ↔ **terakhir dipakai** |
| klik kartu / klik 2× | pilih / connect |
| klik chip | ganti filter |
| roda mouse | pindah baris kartu |

Tombol lama tetap sama: `Enter`, `v`, `s`, `f`, `x`, `/`, `n`, `e`, `d`, `I`, `i`, `m`, `L`, `P`, `1-9`, `Tab`, `?`, dan `q`.

## Terakhir connect
- Dicatat setiap ada koneksi baru ke host (event `ConnUp`, termasuk koneksi background forward), di `~/.local/state/shelm/recent.json` (0600).
- Menghapus host ikut menghapus entrinya.
- Mode urut "terakhir dipakai" menampilkan satu seksi **TERAKHIR DIPAKAI**: yang terbaru di depan, dan host yang belum pernah dipakai di akhir.

## Implementasi
- `shelm-core::recent::RecentFile` dan `Paths::recent_file()`.
- `hostlist.rs`:
  - `Filter`, `SortMode`, `Chip`
  - `chips()`, `cycle_filter`, `set_filter`, `toggle_sort`, `set_last_used`
  - `sections()`, yang menggantikan `rows()`
  - `Entry.last_used`
- `host_grid.rs`, berisi fungsi murni:
  - `grid_cols`
  - `navigate` (`Nav::{Left,Right,Up,Down}`)
  - `card_line`, `content_height`, `scroll_for`
  - `HostGridGeom`, geometri hasil gambar terakhir di `App.host_grid: RefCell<…>`, dipakai untuk navigasi dan hit-test mouse
- `ui/hosts.rs` ditulis ulang:
  - baris cari dan chip
  - grid digambar ke buffer terpisah, lalu bagian yang terlihat disalin
  - kartu
  - panel detail lengkap atau ringkas
  - `short_os`, `ellipsize`
- `ui/theme.rs`: palet dan helper style. `ACCENT`/`DIM` di modul UI lain diambil dari sini.
- `specs_ui.rs`: `spec_lines` (panel detail lama) dihapus. Kolom Server sekarang dirender oleh `ui/hosts.rs`.

## Pengujian
- Unit:
  - `grid_cols` di berbagai lebar
  - `navigate` (baris pendek, menyeberang seksi, ujung), `card_line`/`content_height`/`scroll_for`
  - chip, filter (`cycle_filter` dan mempertahankan pilihan), urut terakhir dipakai
  - round-trip `RecentFile`
  - `short_os`, `ellipsize`
- **E2E 29/29** (7 host di 2 grup + tanpa grup, plus host Docker sungguhan):
  - seksi dan chip tampil, kartu terpilih tersorot
  - navigasi `l j j k g G` sesuai posisi grid, termasuk clamp kolom saat menyeberang grup
  - `]` ke Production, `]]]` ke `#db` (lintas grup), `[` kembali ke Semua
  - cari `/redis`, lalu `Esc`
  - klik chip, klik kartu, klik 2× connect
  - kartu menampilkan "Alpine 3.24" dari specs dan "baru saja"
  - `recent.json` 0600
  - `o` menaruh Docker Lab di kartu pertama, `o` lagi kembali per grup
  - `?`, `n` wizard, `e` edit, `q`+`b`, dan waktu terakhir connect tetap ada setelah dibuka ulang
- **Regresi:**
  - fitur inti 10/10
  - M11 fase A 20/20
  - M12 16/16 (pola teks disesuaikan dengan panel detail baru)
  - M13 12/12
