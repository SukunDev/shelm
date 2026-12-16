# Host Manager (M1 sebagian dan tab dasar)

> Tanggal: 2026-12-15 · Pemicu: user tidak ingin memakai argumen CLI dan meminta aplikasi yang langsung membuka daftar host.

## Perubahan dari M0
- Binary `shelm-spike user@host …` diganti menjadi **`shelm`**, yang dijalankan tanpa argumen dan langsung membuka daftar host.
- Semua interaksi koneksi kini berjalan **di dalam TUI**: verifikasi fingerprint host, prompt password, dan prompt passphrase.
- Host key yang diterima disimpan di `~/.local/share/shelm/known_hosts`. File `~/.ssh/known_hosts` hanya dibaca dan tidak diubah.
- Tab sesi dasar (bagian dari M2) ikut dikerjakan, supaya user bisa kembali ke daftar host tanpa memutus sesi.

## Fitur yang sudah jalan
| Area | Fitur |
|---|---|
| Daftar host | Gabungan `hosts.toml` dan `~/.ssh/config` (read-only), dikelompokkan per grup, status sesi per host (○ ◐ ●), panel detail |
| Filter remote Git | Entri `~/.ssh/config` ke GitHub, GitLab, Bitbucket, Azure DevOps, Codeberg, dll., atau yang memakai `User git`, disembunyikan karena bukan server shell. Jumlahnya ditampilkan di header grup |
| Pencarian | `/` untuk fuzzy search pada nama, alamat, user, grup, dan tag. Enter langsung connect |
| CRUD | `n` host baru, `e` edit, `d` hapus (dengan konfirmasi). `e` pada host dari ssh config akan mengimpornya ke `hosts.toml` |
| Pewarisan | host → grup → parent grup → `[defaults]` → bawaan (port 22, user lokal) |
| Koneksi | Key file (dengan passphrase) → ssh-agent → password (3 percobaan). Timeout 20 detik |
| Tab | Banyak sesi sekaligus, badge aktivitas `*`, status per tab. Sesi yang berakhir menampilkan pilihan `r` sambung ulang dan `x` tutup |
| Prefix `Ctrl+a` | `w`/`0` daftar host · `1-9` tab · `n`/`p` tab berikut/sebelum · `x` tutup tab · `[` `]` scroll · `q` keluar (dengan konfirmasi bila ada sesi aktif) · `^a` kirim ^A |
| Startup command | Dikirim sekali setelah shell siap |

## Format `~/.config/shelm/hosts.toml`
```toml
[defaults]
user = "root"

[groups.production]
name = "Production"
key = "~/.ssh/prod_ed25519"

[hosts.web-prod]
name = "Web Prod"
address = "203.0.113.10"
group = "production"
tags = ["nginx"]
startup = "cd /var/www/app"
```

## Pengujian
- 45 unit test: core 6, term 30, tui 9 (prefix, text input, daftar host, form).
- E2E **21/21 lulus**. Driver pty dengan emulator layar `pyte` dijalankan terhadap container openssh-server, memakai HOME sementara. Alur yang diuji:
  - daftar host dari dua sumber
  - prompt host key, lalu host key tersimpan
  - shell berjalan, kembali ke daftar host dengan status terhubung
  - form host baru tersimpan ke TOML
  - prompt password, password salah, lalu berhasil
  - pindah tab, `exit` shell lalu tab berakhir, tutup tab
  - pencarian, host dari ssh config tidak bisa dihapus, hapus host dengan konfirmasi
  - konfirmasi keluar dan keluar bersih

## Yang masih kurang dari M1
Sudah diselesaikan: vault, identitas, kelola grup, dan `toml_edit`. Lihat [`05-m1-vault-identitas.md`](05-m1-vault-identitas.md). Jump host/ProxyJump masuk M2 sesuai spec.
