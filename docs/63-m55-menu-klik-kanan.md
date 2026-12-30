# M55: menu klik kanan

> Tanggal: 2026-12-30 · Lanjutan [M54](62-m54-klik-dialog.md). Semua isi menu adalah aksi yang sudah ada; tidak ada aksi yang hanya bisa dicapai lewat mouse.

## Perilaku
Klik kanan memilih targetnya, lalu membuka menu di posisi kursor. Judul menu = nama target, dan tombol keyboard tiap aksi tampil di kanan (mengikuti `[keys]`).

| Tempat | Isi menu |
|---|---|
| Kartu host | Connect in new tab, Connect in split (bila ada tab), SFTP in new tab, Edit, Delete |
| Tab | Split left-right, Split top-bottom, Zoom / Unzoom pane (bila lebih dari satu pane), Start / Stop session log (terminal tersambung), Close tab |
| Baris SFTP | Open (folder) atau View dan Edit (file), Rename, Copy to other panel, Change permissions (chmod), Change owner (chown), Delete |

- Klik kanan pada tab juga berpindah ke tab itu; split, zoom, dan log berlaku untuk pane yang fokus di sana. Karena itu butir "pindah" dari rencana awal tidak ada di menu.
- **SFTP dengan item bertanda:** copy, chmod, chown, dan delete berlaku untuk semua yang ditandai, bukan baris yang diklik. Labelnya menyebut itu: `Delete 3 marked items`.
- Dipakai dengan klik, atau `↑↓` / `jk`, `Enter`, `Esc`. Klik tombol apa pun di luar menu menutupnya.
- Hapus tetap lewat konfirmasi yang ada.
- Di pane terminal tidak ada menu: klik kanan diteruskan ke aplikasi di server seperti sebelumnya. Di SFTP, menu tidak terbuka selama viewer, isian, atau konfirmasi tampil.

## Implementasi
- `menu.rs`: `Menu`, isi menu per tempat, `place` (digeser di tepi kanan, dibuka ke atas di tepi bawah), dan `run_menu`.
- Target disimpan sebagai identitas (host, id pane, nama file). Bila daftar berubah selagi menu terbuka, target dicari ulang; bila sudah tidak ada, tidak ada yang dijalankan dan muncul flash `Host "…" no longer exists` atau `"…" is no longer in this directory`.
- `ui/menu.rs`, `Modal::Menu`; `sftp_ui/mouse.rs`: `sftp_menu_target`, `sftp_select`.

## Copy
Direview agent copywriter; semua usulannya dipakai:
- `Connect in new tab` dan `SFTP in new tab` (sama dengan label yang ada), `Split left-right` / `Split top-bottom`, `Change permissions (chmod)`, `Chmod/Chown N marked item(s)`, dan `directory` (bukan `folder`) di SFTP.
- Saran mengelompokkan aksi item bertanda dipenuhi lewat urutan (berurutan di bagian bawah), tanpa garis pemisah.

## Uji
- Unit: 305 test lulus (4 baru); `fmt` dan `clippy -D warnings` bersih.
- **E2E** (pty + pyte, container OpenSSH): M55 **20/20**, termasuk klik kanan di vim yang tetap diteruskan. Skenario M53 (21/21) dan M54 (18/18) diulang.
- Belum diuji otomatis: file SFTP yang hilang selagi menunya terbuka (jalur host yang setara sudah diuji).
