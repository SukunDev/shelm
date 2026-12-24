# shelm

**Kelola semua servermu dari terminal.**

shelm adalah aplikasi gratis untuk kamu yang punya VPS (server sewaan) atau server lain yang diakses lewat SSH, yaitu cara login jarak jauh yang aman. Aplikasi ini berjalan di terminal komputer Linux kamu. Daftar server, file, dan perintah yang sering dipakai ada di satu tempat.

Situs: <https://sukundev.github.io/shelm/>

![Daftar server di shelm](docs/screenshots/hosts.png)

## Yang bisa kamu lakukan

- **Simpan semua server di satu daftar.** Kelompokkan sesukamu, lalu tekan `Enter` untuk masuk.
- **Buka beberapa terminal sekaligus.** Pakai tab, atau bagi layar jadi beberapa bagian. Tab kamu muncul lagi saat shelm dibuka kembali.
- **Pindahkan file.** Upload, download, dan edit file di server. File komputermu dan file server tampil berdampingan.
- **Akses layanan di dalam server.** Dengan port forwarding, layanan seperti database di server bisa dibuka dari komputermu.
- **Simpan perintah yang sering dipakai.** Jalankan di satu server atau banyak server sekaligus. shelm bertanya dulu sebelum menjalankan perintah berisiko, misalnya `reboot`.
- **Pantau kondisi server.** Lihat pemakaian CPU, RAM, dan disk selama kamu tersambung.
- **Simpan password dengan aman.** Password dan key untuk login bisa disimpan terenkripsi di vault, yang dibuka dengan satu master password.

## Tampilan

**Dua terminal dalam satu tab**

![Dua terminal berdampingan](docs/screenshots/terminal-split.png)

**Pindah file antara komputermu dan server**

![File komputer dan file server berdampingan](docs/screenshots/sftp.png)

Tampilan lainnya ada di [situs shelm](https://sukundev.github.io/shelm/#screens).

## Instalasi

shelm dipasang di komputermu, bukan di server. Kamu butuh Linux 64-bit dengan prosesor Intel atau AMD (x86_64).

Unduh paket untuk distro kamu dari [halaman Releases](https://github.com/SukunDev/shelm/releases/latest). Buka terminal di folder tempat file itu disimpan, lalu jalankan perintah yang sesuai:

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

**Distro lain:** ekstrak `shelm-*-x86_64-linux-musl.tar.gz`, lalu salin file `shelm` ke folder yang ada di `PATH`, misalnya `/usr/local/bin`. Detailnya ada di [Rilis paket](docs/21-rilis-paket.md).

**Windows:** pakai shelm lewat WSL. Pasang Ubuntu atau Debian di WSL, lalu pasang paket `.deb` di atas. Belum ada versi khusus Windows.

shelm mengecek versi baru sekali sehari. Kalau ada, tekan `U` di daftar server untuk memperbarui.

<details>
<summary>Build dari source</summary>

Kebutuhan: Rust 1.99+, `cmake`, dan compiler C.

```bash
git clone https://github.com/SukunDev/shelm.git
cd shelm
cargo install --path .
shelm
```

</details>

## Mulai cepat

Siapkan alamat IP, username, dan password server dari penyedia VPS kamu.

1. Jalankan `shelm` di terminal.
2. Tekan `n` untuk menambah server, lalu ikuti 5 langkahnya. Kalau servermu sudah ada di `~/.ssh/config`, tekan `I` untuk mengimpornya.
3. Pilih server dengan tombol panah, lalu tekan `Enter`.
4. Saat pertama kali tersambung, shelm menampilkan fingerprint, yaitu tanda pengenal server. Kalau kamu yakin itu servermu, tekan `y`.
5. Untuk kembali ke daftar server, tekan `Ctrl+a`, lepas, lalu tekan `w`. Servermu tetap tersambung.

Lupa tombolnya? Tekan `?` di daftar server, atau `Ctrl+a` lalu `?` saat berada di dalam server.

> **Penting:** master password vault tidak bisa dipulihkan kalau kamu lupa. Simpan di tempat yang aman.

Tampilan aplikasi berbahasa Inggris. Penjelasan lengkap dalam bahasa Indonesia ada di [Panduan pengguna](docs/10-panduan-pengguna.md).

## Lisensi

MIT
