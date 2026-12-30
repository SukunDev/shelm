# M57: workspace hidup

> **Dibatalkan 2026-12-30** (keputusan #111): tidak ada di shelm. Dokumen ini disimpan sebagai catatan.

> Tanggal: 2026-12-30 · Milestone pertama dari [rencana 0.9.0](65-rencana-layout-0.9.md).

## Perilaku
- Setiap tab milik satu **workspace**. Tab bar, `^a 1-9`, `^a n` / `^a p`, `Tab` di daftar host, dan roda di tab bar hanya berlaku untuk workspace aktif.
- shelm mulai dengan satu workspace bernama `Main`. Selama hanya itu yang ada, tidak ada yang berubah dari 0.8.0.
- Bila ada lebih dari satu, tab bar menampilkan nama dan posisinya, mis. `Production 1/2`. Klik untuk membuka dialog workspace.

| Tombol | Aksi |
|---|---|
| `^a N` | workspace baru (kosong, dengan nama); connect berikutnya masuk ke sana |
| `^a (` / `^a )` | workspace sebelumnya / berikutnya, kembali ke tab yang terakhir dilihat |

- Menutup tab tidak pernah memindahkan ke workspace lain; bila tab terakhir ditutup, daftar host tampil. Workspace tanpa tab hilang saat ditinggalkan.
- **Workspace tersimpan** (`^a W`):
  - `Enter` membukanya sebagai workspace hidup, atau berpindah bila sudah terbuka (tidak digandakan);
  - `n` dan `s` menyimpan tab workspace **aktif** saja, bukan semua tab. Setelah `n`, workspace aktif memakai nama itu;
  - mengganti nama ikut mengubah nama workspace hidupnya; menghapus salinan tersimpan tidak menutup tab.

`^a N` tidak ada di rencana awal. Tanpa itu, workspace hidup hanya bisa muncul dari template tersimpan.

## Implementasi
- `spaces.rs`: `Space`, `space_tabs`, `show_tab`, `goto_tab`, `cycle`, `switch_space`, `cycle_space`, `add_space`, `close_tab`.
- `App.tabs` tetap satu daftar dan `View::Tab(i)` tetap indeks global; `Tab.space` menyimpan pemiliknya. `last_tab` selalu tab di workspace aktif, atau `NO_TAB`.
- `show_tab` satu-satunya jalan untuk menampilkan tab, dan berpindah workspace bila perlu (mis. aksi menu pada pane di workspace lain).
- `session.json`: field baru `spaces`, `active_space`, dan `space` per tab, semuanya opsional. File 0.8 terbaca sebagai satu workspace, dan shelm 0.8 mengabaikan field baru.

## Copy
Direview agent copywriter; semua usulannya dipakai, termasuk teks lama yang maknanya berubah: `save as new` (dulu `save open tabs`), `Replace "…" with active workspace tabs?`, `No saved workspaces yet.`, dan `Nothing to save in this workspace: …`. Catatan untuk M58: `Delete workspace "…"?` bisa dibaca sebagai menutup tab.

## Uji
- Unit: 310 test lulus (4 baru); `fmt` dan `clippy -D warnings` bersih.
- **E2E** (pty + pyte, container OpenSSH): **18/18**, termasuk `session.json` dari binary sebelum M57 (kode yang sama dengan 0.8.0) dan sebaliknya. Skenario M53–M56 diulang: 69/69.
