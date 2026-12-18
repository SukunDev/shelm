# M2 selesai: multi-sesi

> Tanggal: 2026-12-15 · Melanjutkan [`05-m1-vault-identitas.md`](05-m1-vault-identitas.md)

## Status roadmap
| Milestone | Status |
|---|---|
| M0 Spike | ✅ teknis (uji manual oleh user masih menunggu) |
| M1 Host manager | ✅ |
| **M2 Multi-sesi** | ✅ |
| M3 SFTP | ⬜ berikutnya |
| M4 Port forwarding, M5 Snippets | ⬜ |

## Fitur

### Jump host / ProxyJump
- Field **Jump host** di host dan grup. Nilainya diwariskan dari grup, `-` berarti tanpa jump. Bisa berantai, misalnya bastion yang juga lewat edge. Siklus dan jump host yang tidak ada ditolak.
- `ProxyJump` di `~/.ssh/config` didukung, baik berupa alias (diselesaikan secara rekursif) maupun `[user@]host[:port]`. Beberapa hop dipisahkan koma.
- Teknis:
  - Setiap hop dibuka sebagai channel `direct-tcpip`, lalu handshake SSH dijalankan di atas channel itu (`connect_stream`).
  - Setiap hop punya verifikasi host key dan autentikasinya sendiri.
  - Koneksi ke hop-hop perantara tetap hidup selama sesi berjalan.
- Panel detail menampilkan baris **Lewat** berisi rantai hop. Bila jump host menolak meneruskan, pesan error-nya jelas, misalnya `AdministrativelyProhibited`.

### Tab, pane, split
- Satu tab berisi pohon split biner. Setiap pane adalah satu sesi terminal dan diberi ukuran sesuai area pane-nya.
- **Split memakai koneksi SSH yang sama.** Channel shell baru dibuka di atas koneksi yang ada, tanpa login ulang. Koneksi baru diputus saat pane terakhir yang memakainya ditutup.
- Dari daftar host, `v` membuka host terpilih sebagai split di tab terakhir yang dipakai. Ini koneksi baru, jadi bisa ke host lain.
- Garis pemisah digambar di antara pane. Pemisah di sekitar pane aktif berwarna aksen, atau merah saat broadcast aktif.
- Klik mouse memindah fokus. Event mouse dikirim ke pane yang ada di bawah kursor.

### Prefix `Ctrl+a`
| Tombol | Aksi |
|---|---|
| `\|` `\` `%` | split kiri–kanan |
| `-` `"` | split atas–bawah |
| `h j k l` / panah | pindah fokus pane |
| `H J K L` / Shift+panah | ubah ukuran pane (M6, lihat [`14-m6-resize-pane.md`](14-m6-resize-pane.md)) |
| `=` | samakan ukuran pane (M6) |
| `z` | zoom pane (toggle) |
| `b` | broadcast ketikan ke semua pane di tab (toggle) |
| `[` | copy mode |
| `x` | tutup pane (tab ikut tertutup bila pane terakhir) |
| `&` | tutup tab |
| `n` / `p`, `1-9` | pindah tab |
| `w` / `0` | daftar host |
| `PgUp` / `PgDn` | scroll history setengah layar |
| `?` | bantuan |
| `q` | keluar |

**Perubahan dari versi sebelumnya:** tombol panah setelah prefix kini memindah **pane**, bukan tab. Untuk pindah tab, pakai `n`/`p`. Fungsi `^a x` kini menutup **pane**; untuk menutup seluruh tab, pakai `^a &`.

### Copy mode & clipboard
- `^a [`, lalu navigasi ala vim:
  - `hjkl`, `0` / `$`
  - `g` / `G` ke ujung history
  - `Ctrl+u` / `Ctrl+d` dan `PgUp` / `PgDn` untuk menggulir
- Seleksi: `v` (bebas) atau `V` (per baris). `y` / `Enter` menyalin, `q` / `Esc` keluar.
- Teks disalin ke clipboard host terminal lewat **OSC 52**. Cara ini tetap bekerja walau shelm berjalan di dalam tmux atau SSH, selama terminalnya mendukung OSC 52.
- Teks yang diambil dari grid memperhatikan baris yang ter-wrap otomatis (disambung tanpa newline), membuang spasi di ujung baris, dan melewati sel spacer karakter lebar.
- **OSC 52 dari aplikasi remote** (vim, tmux `set-clipboard`) diteruskan ke clipboard host. Membaca clipboard host dari remote (`ClipboardLoad`) sengaja tidak didukung demi keamanan.

### Broadcast
- `^a b` mengirim ketikan dan paste ke semua pane yang hidup di tab. Status bar menampilkan **BROADCAST** dengan latar merah.

## Pengujian
- **67 unit test:**
  - core 17 (termasuk rantai jump, pewarisan, dan siklus)
  - term 32 (termasuk ekstraksi teks dan event clipboard)
  - tui 18 (termasuk layout split, navigasi pane, base64/OSC 52, ProxyJump ssh config, dan field jump di form)
- **E2E host manager 42/42**. Skenario jump host diuji dengan dua container dalam satu jaringan Docker, dan shell terbukti berjalan di container target yang tidak bisa dijangkau langsung.
- **E2E M2 18/18:**
  - split tanpa login ulang
  - koneksi terbukti dipakai bersama (port sumber `SSH_CONNECTION` sama di kedua pane)
  - fokus pane, broadcast ke dua pane, zoom on/off, split horizontal, tutup pane
  - copy mode menghasilkan OSC 52 dengan teks yang benar
  - OSC 52 dari remote diteruskan
  - `v` dari daftar host membuka split dengan koneksi baru
  - keluar bersih

## Belum dikerjakan (ditunda)
- ~~Sambung ulang otomatis dengan backoff~~: selesai di M7, lihat [`15-m7-reconnect-sesi.md`](15-m7-reconnect-sesi.md).
- ~~Menyimpan layout sebagai workspace template~~: selesai di M21, lihat [`28-m21-workspace.md`](28-m21-workspace.md).
