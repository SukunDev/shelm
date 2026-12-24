# M22: Update shelm

> Tanggal: 2026-12-18 · Permintaan user: fitur update yang efisien.

## Perilaku
- **Cek otomatis:**
  - saat shelm dibuka, maksimal **sekali per 24 jam**, ±3 detik setelah start (di background, tidak memperlambat), shelm mengambil rilis terbaru dari GitHub (`api.github.com/repos/SukunDev/shelm/releases/latest`);
  - hasilnya di-cache di `~/.local/state/shelm/update.json`;
  - bila ada versi baru, tab bar menampilkan **`↑ update 0.3.0`**. Saat versi baru pertama kali ditemukan, muncul flash `shelm 0.3.0 is available · press U on the host list`.
- **Mematikan cek otomatis:** `a` di dialog, atau `update_check = false` di `~/.config/shelm/settings.toml`. Tanpa cek otomatis, shelm tidak membuat koneksi ke GitHub sama sekali kecuali kamu menekan `c` di dialog. Request hanya berisi User-Agent `shelm/<versi>`, tanpa telemetri.
- **Dialog `U`** (daftar host) atau **`^a U`** (sesi):
  - menampilkan versi terpasang dan versi terbaru, maksimal 8 baris catatan rilis (Markdown dibersihkan, dipotong sesuai lebar) plus `Full notes: <link>`, dan cara pemasangannya;
  - `Enter` update sekarang (juga untuk mencoba ulang setelah gagal), `c` cek lagi, `a` cek otomatis on/off, `Esc` tutup. Selama mengunduh/memasang, dialog tidak bisa ditutup.
- **Cara pasang otomatis dideteksi dari path binary** (dicatat saat start):

  | Instalasi | Deteksi | Update |
  |---|---|---|
  | paket Arch | `pacman -Qqo <binary>` | unduh `.pkg.tar.zst`, lalu `sudo pacman -U` di terminal |
  | paket Debian/Ubuntu | `dpkg -S` | `.deb`, lalu `sudo apt install` |
  | paket RPM | `rpm -qf` | `.rpm`, lalu `sudo dnf install` (atau `sudo zypper install --allow-unsigned-rpm` bila tidak ada `dnf`) |
  | tar.gz (binary di folder yang bisa ditulis, mis. `~/.local/bin`) | folder bisa ditulis | binary diganti langsung (rename atomik), tanpa sudo |
  | lainnya | | `Can't update automatically: <alasan>` + link rilis |

- **Package manager** dijalankan di terminal dengan TUI dijeda, memakai mekanisme yang sama dengan `$EDITOR` (M10). Sesi dan forward lain tetap berjalan.
  - Sebelumnya tercetak `shelm: installing 0.3.0 with pacman. You return to shelm when it finishes.` dan perintahnya. Password sudo diketik sendiri di terminal.
  - Bila package manager gagal atau dibatalkan, shelm menunggu Enter supaya pesan error-nya sempat dibaca, lalu dialog menampilkan `pacman exited with code 1`.
- **Keamanan:** file baru dipasang hanya setelah dua pemeriksaan:
  1. `SHA256SUMS.sig` adalah tanda tangan sah dari **kunci rilis yang ditanam di binary** (`packaging/release-key.pub`, namespace `shelm-release`);
  2. sha256 file yang diunduh cocok dengan `SHA256SUMS`.

  Rilis tanpa tanda tangan, tanda tangan dari kunci lain, atau hash yang tidak cocok ditolak (`Failed to update: release signature rejected: …`), dan binary lama tetap utuh. Koneksi hanya HTTPS (rustls + aws-lc-rs + `webpki-roots`), dengan batas unduhan 50 MB.
- **Restart:** setelah terpasang, `Enter` (restart now) menyimpan snapshot sesi, menutup koneksi, lalu `exec` binary baru. Tab, split, dan isi layar kembali lewat pemulihan sesi M11.

## Implementasi
- `shelm-core`:
  - `update.rs`: `Version`, `parse_release` (API GitHub; draft/pre-release ditolak), `InstallKind` (`asset_name`, `install_command`, `tool`), `parse_sums` / `check_file`, dan `UpdateCache` (`due`, `newer_than`)
  - `settings.rs`: `SettingsFile`
  - `Paths::settings_file()`, `update_file()`
- `shelm-ssh/src/release.rs`: `verify()` dengan `ssh_key::PublicKey::verify` dan cek bahwa kunci di dalam tanda tangan adalah kunci kita. `RELEASE_KEY = include_str!(packaging/release-key.pub)`.
- `shelm-tui`:
  - `updater.rs` (blocking, lewat `spawn_blocking`): `ureq`, `fetch_latest`, `detect_install`, `download` (verifikasi tanda tangan lalu hash), `extract_binary` (`flate2` + `tar`), `replace_binary` (temp di folder yang sama, mode 0755, `fsync`, rename), dan pemetaan error HTTP yang bisa dibaca;
  - `update_ui.rs`: state dialog, `UpdateEvent`, cek otomatis, unduh/pasang, `finish_install`, `spawn_install` (menunggu Enter bila gagal), dan banner terminal;
  - `ui/update.rs`: dialog dan pembersih catatan rilis;
  - `app.rs`: `exe_path` dicatat saat start (setelah paket terpasang, binary lama sudah dihapus, jadi `current_exe()` tidak bisa dipakai lagi); `Foreground` (editor / package manager) menggantikan jalur khusus editor; `RunOutcome::Restart`;
  - `src/main.rs`: `exec` binary baru.
- Build debug saja yang menerima `SHELM_UPDATE_API` (URL http server palsu) dan `SHELM_UPDATE_PUBKEY` (kunci test) untuk pengujian. Build rilis hanya memakai GitHub dan kunci yang ditanam.
- Workflow rilis menandatangani `SHA256SUMS` (lihat [`21-rilis-paket.md`](21-rilis-paket.md)).
- Teks UI direview agent copywriter (keputusan #50).

## Pengujian
- Unit test:
  - `Version`, `parse_release`, nama file dan perintah per instalasi, `parse_sums` / `check_file`, `UpdateCache`, `SettingsFile`
  - tanda tangan: sah, isi diubah, kunci lain, namespace lain, sampah, dan kunci rilis yang menolak tanda tangan test
  - ekstraksi tar.gz dan penggantian binary 0755 tanpa sisa file sementara, arsip tanpa binary, pembersih catatan rilis
- **E2E** dengan server rilis palsu lokal (v9.9.9 ditandatangani kunci test), shelm di pty dengan layar dibaca `pyte`:
  - **tar.gz:** flash dan badge muncul, dialog menampilkan catatan; `Enter` mengunduh, memverifikasi, dan mengganti binary; restart menjalankan binary baru
  - **tanda tangan kunci lain:** `release signature rejected: signed by an unknown key`, binary utuh
  - **hash tidak cocok:** `checksum mismatch for …`, binary utuh
  - `a` menulis `update_check = false`; start berikutnya membuat **0 request**
  - **pacman (container `archlinux`, shelm dipasang sebagai paket 0.2.0):**
    - `Enter` menampilkan banner, lalu `sudo pacman -U` dan prompt pacman di terminal; setelah `y`, dialog menunjukkan `Updated to 9.9.9`, `pacman -Q` = `9.9.9-1`, dan restart menjalankan binary dari paket baru
    - menjawab `n`: shelm menunggu Enter, lalu dialog menampilkan `pacman exited with code 1` dan `Enter update now`
  - **`apt`, `dnf`, `zypper` (2026-12-25, 44/44 lulus):** container Debian 13, Ubuntu 24.04, Fedora 45, dan openSUSE Leap 15.6, masing-masing dengan paket resmi 0.6.0 yang diperbarui ke 0.7.0 dari GitHub (binary rilis, tanpa server palsu):
    - badge, dialog, unduh dan verifikasi, lalu `sudo` dengan password;
    - batal di prompt sudo: `<tool> exited with code 1`, versi tetap 0.6.0, dan `Enter` mencoba lagi;
    - setelah terpasang: database paket 0.7.0, restart menjalankan `/usr/bin/shelm` yang baru, badge hilang;
    - **temuan:** di openSUSE, zypper menampilkan `Package header is not signed!` dan `Abort, retry, ignore?` dengan bawaan abort, jadi user harus menjawab `i`; menekan Enter saja membatalkan update (kode 8, tetap 0.6.0). Dengan `zypper install --allow-unsigned-rpm`, prompt itu hilang dan Enter saja cukup (kode 0, menjadi 0.7.0). Opsi itu diterapkan setelah 0.7.0 (keputusan #100).

## Batasan
- ~~Cek otomatis hanya saat start~~: sejak M23 juga tiap jam selama shelm terbuka (tetap maks 1 request per 24 jam), lihat [`30-m23-polish.md`](30-m23-polish.md).
- Update hanya untuk x86_64, karena rilis memang hanya x86_64.
- Rotasi kunci rilis membuat versi lama menolak rilis baru (lihat [`21-rilis-paket.md`](21-rilis-paket.md)).
