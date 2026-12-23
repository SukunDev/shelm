# M37: folder snippet

> Tanggal: 2026-12-23 · Ditunda sejak M5 ("Paket/folder snippet; untuk sekarang, gunakan tag"). Dengan puluhan snippet, daftar datar urut nama sulit dipindai.

## Pemakaian
```toml
[snippets.prune]
name = "Prune old images"
folder = "docker"
script = "docker image prune -af"
```
- Field **Folder** di form snippet (`e` / `n`). Kosong = tanpa folder. `/` di ujung dibuang.
- Folder boleh berupa path seperti `db/backup`. Path itu ditampilkan sebagai satu header (tidak bertingkat).

## Panel snippet
- **Urutan:** per folder (abjad) lalu nama, dan snippet tanpa folder di akhir. Isi folder diberi indentasi.
- **Header:** `▾ docker  3` (terbuka) atau `▸ docker  3` (dilipat).
  - `Enter` / `Space` di header: buka/lipat;
  - `l` / `→`: buka; `h` / `←`: lipat;
  - aksi snippet (`p`, `a`, `m`, `e`, `d`) tidak berlaku di header.
- **Status lipat** disimpan di `~/.local/state/shelm/snippet-vars.json` (`collapsed`), karena ini state, bukan config. Snippet yang baru disimpan ke folder yang dilipat membuka folder itu.
- **Pencarian:** semua folder terbuka, dan nama folder ikut dicari.
- Bila belum ada snippet yang punya folder, panel tampil persis seperti sebelumnya (tanpa header).
- Footer menampilkan `Enter open folder` / `close folder` saat kursor di header. `n` di header membuka form snippet baru dengan folder itu sudah terisi.

## Palette
- Snippet di folder tampil sebagai `Snippet: docker/Prune old images`.

## Implementasi
- `shelm-core::snippets`: `Snippet.folder` + `Snippet::folder()`; `SnippetVarsFile.collapsed`.
- `shelm-tui::snip_ui`:
  - `SnipRow { Folder, Item }` dan fungsi murni `snippet_rows` (menggantikan `snippet_ids`);
  - `App::set_folder_open`;
  - tombol header di `snippets_key`.
- `form.rs`: field Folder (indeks 4).
- `ui/snippets.rs`: header dan indentasi; `palette.rs`: label.

## Pengujian
- Unit test:
  - `snippet_rows_folders_collapse_and_filter`: urutan, hitungan, lipat, pencarian membuka semua, dan tanpa folder = tanpa header;
  - `snippet_form_roundtrip` (field Folder, `/` dibuang).
- Skenario E2E (ditunda sampai diminta):
  - tiga snippet dengan dua folder, `x` di daftar host: header tampil;
  - `Enter` di header melipat, lalu shelm ditutup dan dibuka lagi: tetap terlipat;
  - `/` dengan nama folder: isinya tampil;
  - palette `:` lalu ketik nama folder.
- Teks UI direview agent copywriter; teks tidak berubah. Saran yang dipakai: `n` di header mengisi folder, dan hint-nya `new in folder`. Yang tidak dipakai: memindah field Folder ke dekat Name, karena indeks field form dipakai test dan kode.
