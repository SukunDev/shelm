# shelm

**SSH workspace untuk terminal.**

shelm adalah aplikasi TUI berbasis Rust untuk mengelola VPS. Host manager, terminal multi-tab, SFTP, port forwarding, dan snippet ada dalam satu aplikasi. Terinspirasi Termius, gratis dan tanpa langganan.

## Fitur

- **Host manager**: grid kartu per grup dengan filter grup/tag, urut terakhir dipakai, pencarian, wizard host baru, dan specs VPS (OS, CPU, RAM, disk).
- **Terminal multi-tab dan split pane**: true color, mouse, aman untuk vim, htop, dan tmux. Ukuran pane bisa diubah lewat keyboard atau dengan drag garis pemisah.
- **Sesi dipulihkan**: tab, split, isi layar, dan folder terakhir kembali saat shelm dibuka lagi.
- **Sambung ulang otomatis**: sesi yang putus menampilkan hitungan mundur lalu login ulang sekali untuk semua pane ke host yang sama, dengan isi layar dan path SFTP yang tetap.
- **Vault terenkripsi**: password, passphrase, dan private key disimpan aman.
- **Keychain dan jump host**: buat atau impor key, lalu connect lewat jump host berantai.
- **SFTP dua panel**: transfer paralel, lanjutkan transfer yang terputus, chmod, dan edit file remote langsung di `$EDITOR`.
- **Port forwarding**: Local, Remote, dan SOCKS5 (dengan login user/password), yang tersambung lagi sendiri saat koneksi putus.
- **Snippet**: jalankan perintah di satu pane atau paralel di banyak host.

## Instalasi

Kebutuhan: Linux (untuk saat ini), Rust 1.99+, `cmake`, dan compiler C.

```bash
git clone git@github.com:SukunDev/shelm.git
cd shelm
cargo install --path .
shelm
```

Pakai terminal yang mendukung true color, misalnya kitty, WezTerm, foot, Ghostty, atau Alacritty.

## Mulai cepat

1. Jalankan `shelm`. Daftar host langsung terbuka.
2. Tekan `n` untuk menambah host lewat wizard, atau `I` untuk impor dari `~/.ssh/config`.
3. Pilih host, lalu tekan `Enter` untuk connect.
4. Di dalam sesi, semua perintah memakai prefix `Ctrl+a`. Tekan `Ctrl+a ?` untuk bantuan.

> Master password vault tidak bisa dipulihkan bila lupa.

Di daftar host, tekan `?` untuk melihat semua tombol. Referensi lengkap ada di [Panduan pengguna](docs/10-panduan-pengguna.md).

## Lisensi

MIT
