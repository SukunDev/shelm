# M49: warna per peran semantik

> Tanggal: 2026-12-23 · Roadmap 4.1–4.2 ([`48-roadmap.md`](48-roadmap.md)), keputusan #94. Syarat untuk M50 (preset theme dan warna aksen).

## Masalah
Warna antarmuka ditulis langsung di 14 file tampilan: 136 literal `Color::…` (Yellow, Red, Green, DarkGray, Black, Magenta, White, Cyan, Gray, Blue, Rgb) di samping konstanta `ACCENT`, `DIM`, dan lainnya. Preset theme tidak mungkin dibuat tanpa menyentuh semua file itu, dan arti setiap warna (peringatan? pilihan? teks di atas latar merah?) tidak tertulis di mana pun.

## Perubahan
- **`ui/theme.rs`** sekarang berisi struct `Theme` dengan satu field per peran, `DEFAULT` (nilainya sama persis dengan warna lama), `set()` dan `current()` (`OnceLock`, dipasang sekali saat start; dipakai M50), dan satu fungsi per peran.

| Peran | Bawaan | Dipakai untuk |
|---|---|---|
| `accent()` / `on_accent()` | Cyan / Black | judul, item aktif, tombol, seleksi mouse; teks di atasnya |
| `muted()`, `dim()` | DarkGray | teks redup |
| `subtle()` | Gray | teks bantuan wizard, chip tidak aktif |
| `selection()` | DarkGray | latar baris terpilih di daftar |
| `selection_dim()` | Rgb(40,40,40) | baris terpilih di panel SFTP yang tidak aktif |
| `surface_sel()` | Indexed 236 | latar kartu terpilih |
| `line()` / `border()` | Indexed 238 / 240 | garis pemisah / border kartu |
| `ok()` | Green | berhasil, tersambung |
| `warn()` / `on_warn()` | Yellow / Black | peringatan, konfirmasi, sorotan pencarian |
| `danger()` / `on_danger()` | Red / White | error, REC, konfirmasi berbahaya |
| `tag()` / `on_tag()` | Magenta / Black | tag, jump/proxy, lencana |
| `info()` | Cyan | status informatif (verifikasi berjalan, sesi `open`, variabel snippet) |
| `dir()` / `link()` | Blue / Cyan | direktori / symlink di SFTP |
| `inverse_bg()` / `inverse_fg()` | White / Black | lencana terbalik di tab bar |
| `bar_bg()` | Black | latar status bar |

  Fungsi turunan (`dim()`, `title()`, `chip()`, `level()`, `card_border()`) memakai peran di atas.
- **14 file `ui/`** (`mod.rs`, `hosts.rs`, `sftp.rs`, `snippets.rs`, `forwards.rs`, `dialogs.rs`, `wizard.rs`, `import.rs`, `pane.rs`, `manager.rs`, `history.rs`, `workspaces.rs`, `update.rs`, `palette.rs`):
  - konstanta `ACCENT`, `DIM`, `MUTED`, `OK`, `WARN`, `DANGER`, `TAG`, `SURFACE_SEL`, `LINE` (±220 pemakaian) menjadi panggilan fungsi;
  - 136 literal `Color::` dipetakan ke peran.

  Tidak ada lagi `Color::` di luar `theme.rs`.
- **Pengecualian yang disengaja:**
  - `host_accent()`: warna aksen per host adalah data user (`color = "red"`), bukan peran theme;
  - palet emulator terminal di `shelm-term` adalah isi sesi.
- **`CLAUDE.md`** mendapat aturan baru: jangan menulis `Color::` langsung di kode tampilan.

## Kompatibilitas
Tidak ada perubahan tampilan, setelan, atau format. Lihat verifikasi di bawah.

## Uji
- **Unit:** `theme::default_matches_pre_m49_palette` (nilai bawaan sama dengan palet lama, `level`, dan `dim`). Total workspace: 282 test lulus.
- **Perbandingan visual sel per sel:**
  - binary dari commit sebelum M49 dibangun di worktree terpisah (`9e4e729`);
  - 15 tampilan dibuka di kedua binary dengan konfigurasi yang sama (host merah dan bertag, grup, snippet ber-folder, forward, workspace, riwayat koneksi, ssh config untuk impor);
  - untuk setiap sel yang karakternya sama, fg, bg, bold, dan reverse dibandingkan.

  **Hasil: 15/15 identik, 92.400 sel dibandingkan, 0 beda gaya.** Tampilan yang dicakup:
  - daftar host, bantuan `?`, wizard (langkah Advanced), form edit;
  - snippet, forward, workspace, riwayat koneksi, palette;
  - dialog vault, manager grup/keychain, dialog impor;
  - sesi terminal live, pane SFTP live, konfirmasi snippet berisiko.

  Jumlah sel berwarna per tampilan antara 232 dan 1.888, sehingga perbandingannya tidak kosong. Dua putaran awal tidak sah dan diulang: fixture `forwards.toml` salah sehingga shelm tidak tergambar, dan host pertama tidak bisa dihubungi sehingga yang dibandingkan adalah layar error. Skrip sekarang gagal bila sebuah tampilan tidak punya sel berwarna.
- Copywriter tidak dilibatkan karena tidak ada teks yang berubah.
