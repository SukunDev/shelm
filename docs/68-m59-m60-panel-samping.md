# M59–M60: panel samping

> **Dibatalkan 2026-12-30** (keputusan #111): tidak ada di shelm. Dokumen ini disimpan sebagai catatan.

> Tanggal: 2026-12-30 · Bagian terakhir dari [rencana 0.9.0](65-rencana-layout-0.9.md). Dikerjakan dan di-commit bersama: setelan `sidebar` dari M60 dibutuhkan untuk menguji ulang skenario lama di M59.

```
 WORKSPACES            + │ shelm   ≡ Hosts   1:alpha ●
 ● Main                1 │
 * Staging             2 │   terminal / SFTP / daftar host
 ○ Web stack             │
─────────────────────────│
 HOSTS                   │
 ● web-01                │
 ○ db-01               « │
```

## Perilaku
- **Workspace:** yang terbuka (status, nama, jumlah tab), lalu yang tersimpan (`○`). Paling banyak separuh tinggi panel. Klik berpindah atau membuka; `+` membuat yang baru.
- **Host:** yang tersambung dulu, lalu yang terakhir dipakai, lalu menurut nama. Klik:
  - belum tersambung: langsung connect di workspace aktif;
  - sudah tersambung: ke panenya, diutamakan yang di workspace aktif. Klik lagi untuk pane berikutnya ke host itu.
- **Klik kanan:** menu host yang sama dengan kartu, atau menu workspace (pindah, simpan, ganti nama, tutup, hapus salinan) dengan konfirmasi dialog `^a W`.
- **Roda** menggulir tiap bagian; `▲` `▼` menandai isi yang tidak terlihat.
- Panel tampil di daftar host dan di dalam tab. Grid kartu tetap layar untuk mengelola host.

| Bentuk | Lebar | Otomatis di |
|---|---|---|
| Penuh | 26 kolom | ≥110 kolom |
| Rel: nomor workspace berwarna status | 3 kolom | 64–109 |
| Tersembunyi | 0 | <64 |

- `^a B` berganti penuh → rel → tersembunyi; `«` / `»` menciutkan dan melebarkan. Berlaku sampai shelm ditutup.
- Setelan tetap: `sidebar = "auto" | "full" | "compact" | "hidden"` di `settings.toml`. Bentuk yang tidak muat (isi kurang dari 38 kolom) diganti yang lebih sempit.
- Nama workspace di tab bar (M57) hanya tampil bila panel tidak penuh.

## Implementasi
- `side.rs`: `SideMode` (setelan), `SideForm` (yang tampil), `SideHit`, urutan host, `goto_host`. `ui/side.rs`: gambar.
- `App::main_area` / `pane()` menghitung lebar panel di satu tempat. Ukuran PTY, split, pemisah, dan seleksi ikut karena semuanya memakai `pane()`; mengganti bentuk memanggil `relayout()`.
- `HitMap::list_offset`: daftar tanpa pilihan yang digulir dengan roda; workspace aktif dibawa ke tampilan hanya saat berganti.
- Menu workspace mengirim tombol ke dialog `^a W`, sehingga tidak ada logika kedua.
- `sidebar` disimpan sebagai teks, bukan enum, agar nilai salah hanya memberi peringatan, bukan menggagalkan seluruh `settings.toml`.

## Copy
Direview agent copywriter; semua usulannya dipakai, termasuk `Sidebar (full / compact / hidden)`, dua pesan terpisah saat terminal terlalu sempit, dan menghilangkan `Switch to workspace` di workspace yang sudah aktif.

## Uji
- Unit: 320 test lulus (6 baru); `fmt` dan `clippy -D warnings` bersih.
- **E2E** (pty + pyte, container OpenSSH): **14/14** di 130, 100, 63, dan 60 kolom, termasuk `stty size` di server untuk tiap bentuk. Skenario M53–M58 diulang dengan `sidebar = "hidden"`: 98/98.

## Batasan
Lebar panel tidak bisa di-drag, dan urutan workspace mengikuti urutan dibuka.
