# shelm

**SSH workspace untuk terminal.**

shelm adalah aplikasi TUI berbasis Rust untuk mengelola VPS. Host manager, terminal multi-tab, SFTP, port forwarding, dan snippet ada dalam satu aplikasi.

Situs: <https://sukundev.github.io/shelm/>

![Daftar host shelm](docs/screenshots/hosts.png)

## Fitur

- **Host manager**: kartu per grup, filter grup/tag, urut terakhir dipakai, warna aksen per host (merah untuk production), dan specs VPS (OS, CPU, RAM, disk).
- **Monitoring ringan**: CPU per core, RAM, disk, jaringan, dan proses teratas selama tersambung, plus riwayat CPU dan RAM 24 jam di disk.
- **Riwayat koneksi**: tekan `H` untuk melihat koneksi terakhir (waktu, durasi, status), menyaring, dan connect lagi.
- **Terminal multi-tab dan split pane**: true color dan mouse, nyaman untuk vim, htop, dan tmux.
- **Session log**: rekam output terminal ke file teks bersih, manual (`^a g`) atau otomatis per host. Log lama dihapus otomatis (default 90 hari).
- **Sesi dipulihkan**: tab, split, isi layar, dan folder terakhir kembali saat shelm dibuka lagi.
- **Workspace**: simpan susunan tab dan split bernama, lalu buka lagi dengan satu login per host.
- **Sambung ulang otomatis**: cukup login sekali untuk semua pane ke host yang sama.
- **Vault terenkripsi**: password, passphrase, dan private key disimpan aman. Opsional: dibuka otomatis lewat keyring sistem (GNOME Keyring / KWallet).
- **Keychain, jump host, dan 2FA**: buat atau impor key, connect lewat jump host berantai atau proxy command, dan login ke server PAM atau 2FA (keyboard-interactive).
- **Sertifikat SSH dan urutan login**: sertifikat OpenSSH, `HostKeyAlias`, dan urutan metode login yang bisa diatur per host atau grup.
- **SFTP dua panel**: transfer paralel, resume dengan verifikasi SHA-256, chmod/chown (rekursif), dan edit file remote di `$EDITOR`.
- **Port forwarding**: Local, Remote, dan SOCKS4/5, termasuk Unix socket, yang tersambung lagi sendiri, dengan kecepatan live.
- **Command palette**: `^a :` (atau `:` di daftar host) untuk mencari dan menjalankan aksi apa pun, connect ke host, atau membuka snippet.
- **Tombol bisa diubah**: prefix (mis. `Ctrl+b` seperti tmux) dan tombol daftar host lewat `[keys]` di `settings.toml`; `shelm keys` menampilkan semua aksi.
- **Snippet**: jalankan perintah di satu pane atau paralel di banyak host, dengan folder dan variabel `{{nama}}` yang ditanyakan saat dijalankan. Perintah berisiko (mis. `rm -rf`, `reboot`) minta konfirmasi dulu.
- **Theme**: `default`, `light`, dan `high-contrast`, dengan warna aksen sendiri.

## Tampilan

**Terminal dengan split pane.** Pane ke host yang sama berbagi satu koneksi.

![Terminal split](docs/screenshots/terminal-split.png)

**SFTP dua panel**, lokal dan server.

![SFTP](docs/screenshots/sftp.png)

**Port forwarding**: Local, Remote, dan SOCKS4/5.

![Port forwarding](docs/screenshots/forwards.png)

**Snippet** untuk perintah yang sering dipakai.

![Snippet](docs/screenshots/snippets.png)

**Wizard host baru** dalam 5 langkah, termasuk membuat key baru.

![Wizard host baru](docs/screenshots/wizard.png)

## Instalasi

Unduh paket dari [halaman Releases](https://github.com/SukunDev/shelm/releases/latest) (Linux x86_64):

```bash
# Arch Linux / CachyOS
sudo pacman -U shelm-*-x86_64.pkg.tar.zst

# Debian / Ubuntu
sudo apt install ./shelm_*_amd64.deb

# Fedora
sudo dnf install ./shelm-*.x86_64.rpm

# openSUSE
sudo zypper install --allow-unsigned-rpm ./shelm-*.x86_64.rpm
```

Sejak 0.3.0, shelm mengecek versi baru sendiri (sekali sehari). Tekan `U` di daftar host untuk update; file rilis diverifikasi dengan tanda tangan sebelum dipasang.

Distro lain: ekstrak `shelm-*-x86_64-linux-musl.tar.gz` dan salin `shelm` ke `PATH`. Binary-nya static, jadi bisa dipakai di distro apa pun. Detail ada di [Rilis paket](docs/21-rilis-paket.md).

Windows: pakai shelm lewat WSL (Ubuntu atau Debian di WSL, lalu pasang paket `.deb` di atas). Tidak ada build Windows native.

### Dari source

Kebutuhan: Rust 1.99+, `cmake`, dan compiler C.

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
3. Pilih host dengan panah atau `hjkl`, lalu tekan `Enter` untuk connect.
4. Di dalam sesi, semua perintah memakai prefix `Ctrl+a`. Tekan `Ctrl+a ?` untuk bantuan.

> Master password vault tidak bisa dipulihkan bila lupa.

Di daftar host, tekan `?` untuk melihat semua tombol. Referensi lengkap ada di [Panduan pengguna](docs/10-panduan-pengguna.md).

## Lisensi

MIT
