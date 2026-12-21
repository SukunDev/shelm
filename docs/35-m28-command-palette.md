# M28: Command palette

> Tanggal: 2026-12-21 · Fitur dari spec (`02-design-spec.md` §3.3: "`:` command palette (semua aksi, fuzzy)"). Bagian terakhir dari rencana M24–M28.

## Cara pakai
- `:` di daftar host, atau `^a :` di sesi, membuka palette. Tombolnya bisa diubah lewat `palette` di `[keys.hosts]` / `[keys.session]` (M27).
- Ketik untuk mencari, `↑↓` (atau `Ctrl+p` / `Ctrl+n`, `Tab`, PgUp/PgDn) untuk memilih, `Enter` untuk menjalankan, `Esc` untuk menutup. Paste ikut masuk ke kolom cari.
- Tiap baris menampilkan tombol aktif aksinya di kanan (`^a v`), jadi palette sekaligus mengajarkan tombol.

## Isi
- **Aksi** dari tabel aksi M27 yang berlaku di tempat itu:
  - aksi pane (split, pindah pane, zoom, broadcast, copy mode, SFTP di samping, tutup pane/tab, scroll) hanya di sesi;
  - aksi yang bekerja pada kartu terpilih (SFTP di tab baru, edit, hapus, filter, urut) hanya di daftar host;
  - pindah tab hanya bila ada tab;
  - aksi yang ada di kedua tempat (port forwarding, snippet, workspace, update, bantuan, keluar) muncul sekali, dengan tombol sesuai tempatnya.
- **`Connect: <host>`** untuk setiap host. Ikut dicari lewat alamat, grup, dan tag. Membuka tab baru, dengan pemeriksaan yang sama seperti `Enter` di daftar host.
- **`Snippet: <nama>`** untuk setiap snippet (ikut dicari lewat tag). Membuka panel snippet yang sudah terfilter ke snippet itu; cara menjalankannya dipilih di sana seperti biasa.

## Pencarian
Semua kata harus cocok. Skor per kata: awal label (100) > awal kata (60) > potongan teks (40) > huruf berurutan (10). Kecocokan di label diberi sedikit tambahan dibanding kecocokan di teks tambahan (id aksi, alamat, tag). Urutan stabil: skor sama mengikuti urutan bawaan. Tanpa query, urutannya aksi, lalu host, lalu snippet.

## Implementasi
- `shelm-tui::palette` (baru): `PalettePanel`, `Item` (aksi / connect / snippet), `palette_rows` (konteks), `palette_matches` (skor), `palette_key`, `run_palette_item`.
- `shelm-tui::ui::palette` (baru): `draw_palette`, memakai `dialog`, `input_line`, `List`, dan `fit_hints`.
- `Action::Palette` dan `KeyOutcome::Palette`; dijalankan lewat `App::run_action` dari M27, jadi tidak ada jalur aksi kedua.
- `Modal::Palette` mengikuti pola modal lain (tombol lewat `modal_key`, paste lewat `on_paste`).
- Bantuan `?` dan hint status bar sesi menyebut palette.

## Pengujian
- Unit test: `score_prefers_prefix_then_word_then_substring`; tabel aksi tetap tanpa bentrok (`:` tidak dipakai aksi lain).
- **E2E** (pty + `pyte`, `linuxserver/openssh-server`):
  - daftar host: `:` menampilkan aksi daftar host dengan tombolnya; "web" → `Connect: Web Prod` → `Enter` tersambung
  - sesi: `^a :` → "split" → `Split left-right ^a v` dan `Split top-bottom ^a -`; `Enter` membelah pane
  - di sesi, "Edit host" tidak ditawarkan; query tanpa hasil menampilkan `No matches`
  - "ops" (tag) → `Snippet: Check disk` → panel snippet terfilter ke snippet itu
- Teks UI direview agent copywriter (keputusan #50). Semua string dipakai; satu perubahan: footer `↑↓ move` (bukan `select`), mengikuti daftar lain.
