# M58: satu daftar workspace

> **Dibatalkan 2026-12-30** (keputusan #111): tidak ada di shelm. Dokumen ini disimpan sebagai catatan.

> Tanggal: 2026-12-30 · Lanjutan [M57](66-m57-workspace-hidup.md), bagian dari [rencana 0.9.0](65-rencana-layout-0.9.md).

## Perilaku
Dialog `^a W` (`w` di daftar host) memuat workspace yang terbuka, lalu yang tersimpan dan belum dibuka. Yang aktif berwarna aksen dan terpilih saat dialog dibuka.

```
 ● Production                 2 tabs · 3 panes   saved      web-01, db-01
 ◐ Staging                    1 tab · 1 pane                staging
 ○ Web stack                  2 tabs · 4 panes   not open   web-01, cache
```

| Status | Arti (yang paling butuh perhatian menang) |
|---|---|
| `✖` | ada pane yang berakhir atau gagal |
| `◐` | menyambung atau menunggu sambung ulang |
| `*` | ada output baru di tab yang tidak dilihat |
| `●` | tersambung |
| `·` | belum punya tab |
| `○` | tersimpan, belum dibuka |

| Tombol | Terbuka | Belum dibuka |
|---|---|---|
| `Enter` / klik 2× | pindah ke sana | buka |
| `s` | simpan; konfirmasi bila salinannya sudah ada | – |
| `e` | ganti nama (beserta salinannya) | ganti nama |
| `x` | tutup workspace dan semua tabnya; konfirmasi bila ada sesi | – |
| `d` | hapus **salinan tersimpan**; tab tetap terbuka | hapus |
| `n` | workspace baru (sama dengan `^a N`) | sama |

**Berubah dari 0.8:** `n` dulu menyimpan tab dengan nama baru, dan `s` menimpa workspace yang dipilih dengan tab yang terbuka. Sekarang `s` selalu menyimpan workspace di baris itu sendiri, sehingga susunan milik satu workspace tidak bisa menimpa yang lain.

Menutup satu-satunya workspace memulai lagi dengan `Main` yang kosong.

## Implementasi
- `ws_ui.rs`: `WsRow`, `workspace_rows`, `save_space`, `delete_saved`, `rename_workspace`, `enter_space`.
- `spaces.rs`: `SpaceStatus`, `space_status`, `space_sessions`, `close_space`. `space_symbol` (`ui/workspaces.rs`) dipakai lagi oleh panel samping di M59.
- `workspaces.toml` tidak berubah.

## Copy
Direview agent copywriter; semua usulannya dipakai: `close workspace` (agar beda dari `Esc close`), `delete saved`, konfirmasi yang dipendekkan supaya tombol `y` / `n` muat di 80 kolom, dan `Saved copy of "…" deleted · tabs stay open`.

## Uji
- Unit: 314 test lulus (4 baru); `fmt` dan `clippy -D warnings` bersih.
- **E2E** (pty + pyte, container OpenSSH): **12/12**. Skenario M53–M57 diulang: 86/86 (satu skenario M57 disesuaikan karena `n` berganti arti).
