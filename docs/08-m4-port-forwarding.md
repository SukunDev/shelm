# M4 selesai: Port forwarding

> Tanggal: 2026-12-15 · Melanjutkan [`07-m3-sftp.md`](07-m3-sftp.md)

## Status roadmap
| Milestone | Status |
|---|---|
| M0 Spike | ✅ teknis (uji manual dilakukan user di akhir) |
| M1 Host manager | ✅ |
| M2 Multi-sesi | ✅ |
| M3 SFTP | ✅ |
| **M4 Port forwarding** | ✅ |
| M5 Snippets | ⬜ berikutnya, dan MVP selesai setelahnya |

## Jenis forward
| Jenis | Setara OpenSSH | Arti |
|---|---|---|
| **L** (lokal) | `ssh -L bind:target` | Port `bind` di komputer ini diteruskan lewat SSH ke `target`, yang dilihat dari sisi server. Contoh: database di jaringan privat server |
| **R** (remote) | `ssh -R bind:target` | Server membuka port `bind`, lalu koneksi ke port itu diteruskan ke `target` di komputer ini. Contoh: memperlihatkan dev server lokal ke server |
| **D** (dinamis) | `ssh -D bind` | Proxy **SOCKS5** di `bind`. Aplikasi yang diarahkan ke proxy ini akan keluar ke internet lewat server |

## `~/.config/shelm/forwards.toml`
```toml
[forwards.db-prod]
name = "Postgres prod"
kind = "local"            # local | remote | dynamic
host = "web-prod"         # id host shelm atau alias ~/.ssh/config
bind = "127.0.0.1:15432"  # atau cukup "15432"
target = "10.0.0.5:5432"  # tidak dipakai untuk dynamic
auto_start = true
```
- `bind` / `target` boleh berupa `port` saja (alamatnya menjadi `127.0.0.1`), `host:port`, atau `[ipv6]:port`.
- Untuk **R**, `bind` dengan port `0` membuat server memilih port sendiri. Port yang dipilih ditampilkan setelah forward aktif.
- File disimpan dengan merge `toml_edit`, sehingga komentar tetap utuh.

## Panel (`f` di daftar host, `^a f` di mana saja)
```
╭ Port Forwarding ──────────────────────────────────────────────────────────────╮
│   NAMA               J  HOST             BIND               TARGET           STATUS
│ ● Postgres prod      L  Web Prod         127.0.0.1:15432    10.0.0.5:5432    2 conn · 1.4 MB [auto]
│ ○ Redis staging      L  Staging 1        16379              127.0.0.1:6379   berhenti
│ ● SOCKS              D  Bastion          1080               SOCKS5           0 conn · 0 B
│ ✖ Webhook dev        R  VPS Belajar      0.0.0.0:8080       localhost:3000   gagal
│
│ ✖ server menolak remote forward 0.0.0.0:8080 (cek AllowTcpForwarding / GatewayPorts)
│ Enter start/stop · n baru · e edit · d hapus · a auto-start · Esc tutup
```
| Tombol | Aksi |
|---|---|
| `Enter` / `Space` | start / stop |
| `n` | rule baru (field Host otomatis terisi host terpilih atau host pane aktif) |
| `e` | edit. Bila rule sedang berjalan, rule di-restart dengan pengaturan baru |
| `d` | hapus, dengan konfirmasi. Rule dihentikan dulu sebelum dihapus |
| `a` | aktifkan / matikan auto-start |

- Baris detail di bawah tabel menjelaskan arah forward dalam bahasa sehari-hari, atau menampilkan error terakhir, misalnya ketika tujuan menolak koneksi.
- Tab bar menampilkan **`⇄ N forward`** selama ada forward aktif.
- Keluar dari shelm saat masih ada forward aktif meminta konfirmasi.

## Perilaku koneksi
- Forward **memakai koneksi yang sudah ada** ke host yang sama, baik dari pane terminal/SFTP maupun forward lain. Bila belum ada, shelm membuka **koneksi background** tanpa terminal. Prompt fingerprint dan password muncul seperti biasa, dan password bisa disimpan ke vault.
- Koneksi baru diputus bila tidak dipakai lagi oleh pane maupun forward.
- Status koneksi dicek setiap detik. Bila SSH terputus, forward ditandai **gagal: koneksi SSH terputus**.
- Rule `auto_start` dijalankan saat shelm dibuka.

## Implementasi
- `shelm-core::forwards`: model, validasi, dan `parse_addr`.
- `shelm-ssh::forward`:
  - **L:** `TcpListener` lokal, lalu setiap koneksi dibuka sebagai `channel_open_direct_tcpip`, lalu `copy_bidirectional`.
  - **D:** server SOCKS5 sendiri (tanpa autentikasi, perintah CONNECT, alamat IPv4/IPv6/domain), lalu direct-tcpip.
  - **R:** `tcpip_forward` di server. Registry port→target disimpan di `Connection` dan dibagi dengan handler russh. Callback `server_channel_open_forwarded_tcpip` menyambungkan channel ke `TcpStream` lokal.
  - Statistik: koneksi aktif, total koneksi, byte masuk/keluar, error terakhir.
  - `Running::stop()` / `Drop` menghentikan listener dan membatalkan remote forward.
- `shelm-tui::fwd_ui`: panel, runtime per rule, berbagi koneksi, auto-start, health check.

## Pengujian
- Unit test:
  - `parse_addr` dan validasi rule
  - round-trip TOML
  - parser **SOCKS5** (domain, IPv4, versi salah, metode auth tidak didukung)
  - form forward
- **E2E M4 16/16** dengan lalu lintas nyata:
  - auto-start L lewat koneksi background, membaca **banner SSH dari `shelm-target`** melalui forward
  - **SOCKS5** (handshake + CONNECT ke `shelm-target:2222`)
  - **R**: `nc` dari dalam server menerima `HELLO_FROM_LOCAL` dari server TCP di komputer ini
  - indikator `⇄ 3`, statistik
  - stop R menutup port di server
  - rule baru lewat form tersimpan ke TOML dan berjalan, lalu dihapus
  - konfirmasi keluar, dan semua port tertutup setelah keluar
- Regresi: host manager 42/42, M2 18/18, M3 15/15.

## Belum dikerjakan (ditunda)
- ~~Sambung ulang otomatis untuk forward yang gagal karena koneksi terputus~~: selesai di M8, lihat [`16-m8-forward-reconnect-socks.md`](16-m8-forward-reconnect-socks.md).
- ~~Kecepatan transfer per forward~~: selesai di M15, lihat [`22-m15-kecepatan-forward.md`](22-m15-kecepatan-forward.md).
- ~~Autentikasi SOCKS5~~: selesai di M8 (user/password). SOCKS4 belum.
- Forward ke Unix socket (`-L /path`).
