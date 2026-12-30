# Rencana 0.9.0: workspace hidup dan panel samping

> **Dibatalkan 2026-12-30** (keputusan #111): tidak ada di shelm. Dokumen ini disimpan sebagai catatan.

> Tanggal: 2026-12-30 · Status: **disetujui user.**

## Latar
User menyukai workspace, tab, dan panel samping di Herdr. Herdr 0.9.5 diamati lewat salinan terisolasi: panel 26 kolom berisi workspace (atas) dan agent (bawah), bisa diciutkan menjadi rel 3 kolom, dan berganti ke satu kolom di terminal ≤64 kolom. Tab bar-nya hanya berisi tab workspace aktif.

Di shelm sekarang:
- semua tab dari semua host berada di satu deret;
- "workspace" hanya template: dibuka sebagai tab baru, lalu hubungannya hilang;
- berpindah host berarti kembali dulu ke layar Hosts.

Yang diambil adalah tata letaknya, bukan kodenya.

## Hasil akhir
```
 WORKSPACES        │ 1:web ●  2:db ●
 ● Production    2 │
 ◐ Staging       1 │   terminal / SFTP
 ○ Web stack       │   ← tersimpan, belum dibuka
───────────────────│
 HOSTS             │
 ● web-01          │   ← klik: ke sesinya
 ○ db-01           │   ← klik: connect
 ○ cache-01      « │
```
(Teks final lewat copywriter.)

## Keputusan yang sudah disetujui
1. Bagian bawah panel: host yang tersambung dulu, lalu yang terakhir dipakai.
2. Workspace tersimpan dan yang hidup digabung dalam satu daftar.
3. v0.8.0 dirilis dulu; perubahan ini masuk v0.9.0.

## Rancangan
### Workspace hidup
- Setiap tab milik satu workspace. Tab bar, `^a 1-9`, `^a n` / `^a p`, dan roda di tab bar hanya berlaku untuk workspace aktif.
- Connect dari daftar host membuka tab di workspace aktif. Bila belum ada, dibuat satu workspace bawaan, sehingga user yang tidak memakai workspace tidak merasakan perbedaan.
- Workspace yang tab terakhirnya ditutup hilang dari daftar; bila tersimpan, kembali menjadi `○`.
- **Tersimpan:** membuka `○` membuat workspace hidup dengan nama itu; membukanya lagi berpindah ke sana, bukan menggandakan. Perubahan tidak disimpan otomatis; menyimpan tetap tindakan eksplisit (`s`), agar susunan yang rapi tidak tertimpa.
- **Status ringkasan** diambil dari pane yang paling butuh perhatian: terputus/berakhir, lalu menyambung, lalu ada output baru, lalu tersambung.

### Panel samping
- Tampil di layar Hosts dan di dalam tab. Grid kartu tetap menjadi layar untuk mengelola host.
- Klik workspace: berpindah. Klik host: ke pane-nya bila tersambung, connect bila belum. Klik kanan: menu. Hover seperti elemen lain.
- Tiga bentuk: penuh (26 kolom), rel (3 kolom), tersembunyi. Otomatis: penuh mulai 110 kolom, rel di 64–109, tersembunyi di bawahnya.
- Setelan `sidebar = "auto" | "full" | "compact" | "hidden"` (bawaan `auto`).

### Tombol baru
| Tombol | Aksi | Alasan |
|---|---|---|
| `^a B` | ganti bentuk panel | `^a b` sudah dipakai broadcast |
| `^a (` / `^a )` | workspace sebelumnya / berikutnya | sama dengan pindah sesi di tmux |

`^a W` tetap membuka dialog workspace, yang kini juga berisi workspace hidup. Semuanya bisa diubah lewat `[keys]`.

## Implementasi
- `App.tabs` tetap satu `Vec` dan `View::Tab(i)` tetap indeks global. `Tab` mendapat id workspace, dan `App` mendapat daftar workspace terbuka serta yang aktif. Ini menghindari penulisan ulang sekitar 60 tempat yang memakai indeks tab.
- `goto_tab(n)` dan `cycle` menghitung di dalam workspace aktif. `close_tab` memilih tetangga di workspace yang sama.
- `pane_area` diganti satu fungsi tata letak yang menghitung panel, tab bar, isi, dan status. Semua ukuran PTY lewat `App::pane()`, jadi pengurangan lebar cukup di satu tempat; mengganti bentuk panel memanggil `relayout()`.
- `session.json`: field baru opsional. File lama terbaca sebagai satu workspace, dan versi shelm lama mengabaikan field baru.
- `workspaces.toml`: format tidak berubah.
- Panel digambar lewat peta klik M53–M56 (`draw_list`, `Hit`), tanpa dependency baru.

## Milestone
| | Isi | Bisa dipakai sendiri? |
|---|---|---|
| **M57** | Workspace hidup: model, tab bar, pintasan, pulihkan sesi | Ya, lewat `^a (` `)` dan `^a W` |
| **M58** | Gabungkan workspace tersimpan dan hidup di dialog `^a W` | Ya |
| **M59** | Panel samping penuh: workspace dan host, klik, menu, hover | Ya |
| **M60** | Rel, mode otomatis, setelan, tombol; uji 80 dan 60 kolom | Siap rilis 0.9.0 |

Setiap milestone memakai aturan roadmap: satu commit, dokumen, unit test, E2E, dan review copywriter.

## Risiko
- **Lebar terminal.** Panel penuh di 110 kolom menyisakan 84 untuk terminal, masih di atas 80. Di 80 kolom, rel menyisakan 77.
- **Perilaku berubah:** `^a 3` berarti tab ketiga di workspace aktif, bukan dari semua tab. Hanya terasa bila memakai lebih dari satu workspace; disebut di catatan rilis.
- **Pulihkan sesi** menyimpan pekerjaan user, jadi M57 diuji dengan `session.json` dari 0.8.0.

## Di luar cakupan
Drag untuk mengubah lebar panel, mengurutkan workspace dengan drag, memindahkan tab antar workspace, dan sesi yang tetap hidup setelah shelm ditutup.

## Sudah direview dan disetujui
1. Klik host yang belum tersambung **langsung connect**, sesuai sketsa yang disetujui. Alternatif: klik memilih, klik 2× connect, seperti di grid.
2. Perubahan workspace tersimpan **tidak** disimpan otomatis.
3. Batas lebar 110 dan 64 kolom, serta tombol `^a B`, `^a (`, `^a )`.
