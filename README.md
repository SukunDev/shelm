# shelm

**Kelola server langsung dari terminal.**

shelm adalah aplikasi terminal gratis untuk mengelola VPS dan server melalui SSH. Simpan server, buka terminal, transfer file, jalankan perintah, dan pantau kondisi server dari satu tempat.

Situs: <https://sukundev.github.io/shelm/>

![Daftar server di shelm](docs/screenshots/hosts.png)

## Semua kebutuhan server dalam satu tempat

- **Kelola semua server dalam satu daftar.** Simpan dan kelompokkan server sesuai kebutuhan. Pilih server dari daftar, tekan `Enter`, dan langsung terhubung.
- **Bekerja dengan beberapa terminal sekaligus.** Buka beberapa terminal menggunakan tab atau tampilan split. Tab kamu tetap tersimpan saat shelm dibuka kembali.
- **Transfer dan kelola file dengan mudah.** Upload, download, dan edit file di server melalui SFTP. File lokal dan file server ditampilkan berdampingan.
- **Akses layanan di dalam server.** Gunakan port forwarding untuk mengakses layanan seperti database yang berjalan di server langsung dari komputermu.
- **Simpan perintah yang sering digunakan.** Buat kumpulan perintah yang bisa dijalankan di satu atau beberapa server sekaligus. shelm meminta konfirmasi sebelum menjalankan perintah berisiko seperti `reboot`.
- **Pantau kondisi server secara langsung.** Lihat penggunaan CPU, RAM, dan disk selama kamu terhubung ke server.
- **Lindungi kredensial login.** Simpan password dan SSH key dalam vault terenkripsi yang dilindungi master password.

## Jelajahi shelm

**Beberapa terminal dalam satu tab**

![Dua terminal ditampilkan berdampingan dalam satu tab](docs/screenshots/terminal-split.png)

**Transfer file antara komputer dan server**

![File lokal dan file server ditampilkan berdampingan](docs/screenshots/sftp.png)

Lihat tampilan dan fitur lainnya di [situs shelm](https://sukundev.github.io/shelm/#screens).

## Instalasi

shelm dipasang di komputermu, bukan di server. Kamu membutuhkan Linux 64-bit dengan prosesor Intel atau AMD (x86_64).

Unduh paket yang sesuai dengan distro Linux kamu dari [halaman Releases](https://github.com/SukunDev/shelm/releases/latest). Buka terminal di folder tempat file disimpan, lalu jalankan perintah yang sesuai:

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

**Distro lainnya:** Ekstrak `shelm-*-x86_64-linux-musl.tar.gz`, lalu salin file `shelm` ke folder yang terdaftar di `PATH`, misalnya `/usr/local/bin`. Lihat [Rilis paket](docs/21-rilis-paket.md) untuk detailnya.

**Windows:** Jalankan shelm melalui WSL. Pasang Ubuntu atau Debian di WSL, lalu gunakan paket `.deb` yang tersedia. Versi native Windows belum tersedia.

shelm memeriksa pembaruan sekali sehari. Jika versi baru tersedia, tekan `U` di daftar server untuk memperbarui.

<details>
<summary>Build dari source</summary>

Persyaratan: Rust 1.99+, `cmake`, dan compiler C.

```bash
git clone https://github.com/SukunDev/shelm.git
cd shelm
cargo install --path .
shelm
```

</details>

## Mulai menggunakan shelm

Siapkan alamat IP, username, dan password server dari penyedia VPS kamu.

1. Jalankan `shelm` di terminal.
2. Tekan `n` untuk menambahkan server baru, lalu ikuti lima langkah konfigurasi. Sudah punya konfigurasi SSH? Tekan `I` untuk mengimpornya dari `~/.ssh/config`.
3. Pilih server menggunakan tombol panah, lalu tekan `Enter` untuk terhubung.
4. Saat pertama kali terhubung, periksa fingerprint server. Jika sesuai dengan server tujuanmu, tekan `y` untuk melanjutkan.
5. Untuk kembali ke daftar server tanpa memutus koneksi, tekan `Ctrl+a`, lepaskan, lalu tekan `w`.

Butuh daftar shortcut? Tekan `?` di daftar server, atau `Ctrl+a` lalu `?` saat berada di dalam server.

> **Penting:** Master password vault tidak dapat dipulihkan jika kamu lupa. Simpan di tempat yang aman.

Antarmuka aplikasi menggunakan bahasa Inggris. Panduan pengguna tersedia dalam bahasa Indonesia di [Panduan pengguna](docs/10-panduan-pengguna.md).

## Lisensi

MIT
