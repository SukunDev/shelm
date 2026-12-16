# Rilis paket Linux

Rilis dibuat otomatis oleh GitHub Actions setiap kali tag versi (`v*`) di-push.

## Yang dihasilkan

Semua untuk x86_64. Binary di-build static dengan musl, sehingga satu binary
jalan di distro apa pun tanpa bergantung pada versi glibc.

| File | Untuk |
|---|---|
| `shelm-<versi>-x86_64-linux-musl.tar.gz` | semua distro (binary + README + LICENSE) |
| `shelm-<versi>-1-x86_64.pkg.tar.zst` | Arch Linux, CachyOS, EndeavourOS, Manjaro |
| `shelm_<versi>-1_amd64.deb` | Debian, Ubuntu, Linux Mint, Pop!_OS |
| `shelm-<versi>-1.x86_64.rpm` | Fedora, openSUSE, RHEL/Rocky/Alma |
| `PKGBUILD-shelm-bin` | PKGBUILD Arch yang memasang binary rilis (siap untuk AUR) |
| `PKGBUILD-shelm` | PKGBUILD Arch yang build dari source tag |
| `SHA256SUMS` | checksum semua file di atas |

Nama file paket persis mengikuti nfpm; lihat halaman rilis untuk nama finalnya.

## Cara memasang

Arch / CachyOS:
```bash
sudo pacman -U shelm-<versi>-1-x86_64.pkg.tar.zst
```

Atau lewat PKGBUILD (berguna nanti saat registrasi AUR dibuka lagi):
```bash
mkdir shelm-bin && cd shelm-bin
curl -L -o PKGBUILD https://github.com/SukunDev/shelm/releases/latest/download/PKGBUILD-shelm-bin
makepkg -si
```
`PKGBUILD-shelm` dipakai dengan cara yang sama, tetapi mengompilasi dari source
memakai `CFLAGS`/`RUSTFLAGS` dari `makepkg.conf`.

Debian / Ubuntu:
```bash
sudo apt install ./shelm_<versi>-1_amd64.deb
```

Fedora / openSUSE:
```bash
sudo dnf install ./shelm-<versi>-1.x86_64.rpm     # openSUSE: sudo zypper install ./…
```
Paket belum ditandatangani GPG. `dnf` hanya memberi peringatan, tetapi
`rpm -i` di rpm 6 (Fedora 45+) menolaknya; pakai `dnf` atau `rpm -i --nosignature`.

Distro lain:
```bash
tar xzf shelm-<versi>-x86_64-linux-musl.tar.gz
install -Dm755 shelm-<versi>-x86_64-linux-musl/shelm ~/.local/bin/shelm
```

## Cara membuat rilis

1. Naikkan `version` di `[workspace.package]` pada `Cargo.toml`, lalu jalankan
   `cargo build` supaya `Cargo.lock` ikut terbarui. Commit.
2. Buat dan push tag yang sama persis dengan versi itu:
   ```bash
   git tag v0.1.0
   git push origin main v0.1.0
   ```
3. Workflow `Release` (`.github/workflows/release.yml`) berjalan:
   - cek tag cocok dengan versi di `Cargo.toml` (bila beda, gagal);
   - `cargo test`, lalu build `x86_64-unknown-linux-musl`;
   - membuat tar.gz, lalu `.deb`, `.rpm`, dan `.pkg.tar.zst` dengan nfpm
     (`packaging/nfpm.yaml`);
   - mengisi `pkgver` dan `sha256sums` di kedua PKGBUILD (`packaging/arch/`);
   - menguji `pacman -U` + `shelm --version` di container `archlinux:latest`;
   - menerbitkan GitHub Release berisi semua file plus catatan rilis otomatis.
4. Bila perlu build ulang tag yang sudah ada: tab Actions → Release →
   *Run workflow*, isi nama tag.

Workflow `CI` (`.github/workflows/ci.yml`) menjalankan `fmt`, `clippy`, dan
`test` di setiap push ke `main` dan pull request.

## Catatan

- Clipboard lokal (`wl-clipboard`/`xclip`) dicantumkan sebagai dependensi
  opsional; OSC 52 tetap bekerja tanpa keduanya.
- Belum ada build aarch64. Bisa ditambah nanti dengan runner `ubuntu-24.04-arm`.
- AUR: registrasi akun baru sedang ditutup Arch sejak Juni 2026. Saat dibuka,
  `PKGBUILD-shelm-bin` dari rilis terakhir bisa langsung diunggah (tambahkan
  `.SRCINFO` via `makepkg --printsrcinfo > .SRCINFO`).
