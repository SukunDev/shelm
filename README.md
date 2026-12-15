# shelm

**SSH workspace untuk terminal.** Aplikasi TUI berbasis Rust untuk mengelola VPS: host manager, terminal multi-tab dan split, SFTP, port forwarding, dan snippet dalam satu aplikasi, tanpa langganan.

Terinspirasi dari alur kerja Termius, termasuk fitur yang di sana berbayar: vault terenkripsi, keychain, jump host, port forwarding, SFTP, dan snippet multi-host.

## Fitur

- **Host manager**: grup, tag, identitas (user + key) yang bisa diwariskan, pencarian, dan wizard 5 langkah untuk host baru.
- **Terminal lengkap**: emulator `alacritty_terminal`, true color, mouse, dan aman untuk vim, htop, tmux, dan less.
- **Multi-tab & split pane**: pane ke host yang sama memakai satu koneksi, jadi tanpa login ulang. Ada juga broadcast ketikan ke semua pane dan zoom.
- **Copy & paste**: drag mouse untuk menyalin, klik 2× untuk satu kata, 3× untuk satu baris. Ada juga copy mode keyboard dan OSC 52.
- **Vault terenkripsi**: Argon2id + XChaCha20-Poly1305 untuk password, passphrase, dan private key. Vault terkunci otomatis setelah 15 menit.
- **Keychain**: buat key ed25519 atau impor key, lalu salin public key dengan satu tombol.
- **Jump host / ProxyJump**: bisa berantai (multi-hop).
- **SFTP dua panel**: upload/download file dan folder dengan progress, rename, mkdir, dan hapus.
- **Port forwarding**: Local (L), Remote (R), dan Dynamic/SOCKS5 (D), dengan auto-start.
- **Snippet**: tempel atau jalankan di pane, atau jalankan paralel di banyak host. Host bertag prod meminta konfirmasi.
- **Terisolasi dari SSH lokal**: `~/.ssh/config` hanya masuk lewat impor (`I`). `known_hosts` dan ssh-agent sistem tidak dipakai.

## Instalasi

Kebutuhan:
- Linux
- Rust **1.99+**
- `cmake` dan compiler C (untuk `aws-lc-rs`)

```bash
git clone git@github.com:SukunDev/shelm.git
cd shelm
cargo install --path .
shelm
```

Terminal yang disarankan mendukung true color, OSC 52, dan protokol keyboard kitty, misalnya kitty, WezTerm, foot, Ghostty, atau Alacritty.

## Mulai cepat

1. Jalankan `shelm`. Daftar host langsung terbuka.
2. Tekan `n` untuk menambah host lewat wizard, atau `I` untuk mengimpor dari `~/.ssh/config`.
3. Pilih host, lalu tekan `Enter` untuk connect.
4. Di dalam sesi, semua perintah shelm memakai prefix **`Ctrl+a`**. Tekan `^a ?` untuk bantuan.

### Daftar host

| Tombol | Aksi |
|---|---|
| `Enter` / `v` | connect di tab baru / sebagai split |
| `n` / `e` / `d` | host baru (wizard) / edit / hapus |
| `/` | cari |
| `s` / `f` / `x` | SFTP / port forwarding / snippet |
| `I` | impor dari `~/.ssh/config` |
| `i` / `m` | identitas / grup / keychain |
| `L` | kunci atau buka vault |
| `?` / `q` | bantuan / keluar |

### Di dalam sesi (`Ctrl+a`)

| Tombol | Aksi |
|---|---|
| `^a w` | kembali ke daftar host (sesi tetap hidup) |
| `^a 1-9`, `^a n` / `^a p` | pindah tab |
| `^a v` / `^a -` | split kiri-kanan / atas-bawah |
| `^a h j k l` | pindah pane |
| `^a z` / `^a b` | zoom / broadcast |
| `^a [` | copy mode |
| `^a s` / `^a f` / `^a e` | SFTP / forward / snippet |
| `^a x` / `^a &` | tutup pane / tutup tab |
| `^a ^a` | kirim `Ctrl+a` ke server |
| `^a q` | keluar |

## Lokasi data

| File | Isi |
|---|---|
| `~/.config/shelm/hosts.toml` | defaults, grup, host |
| `~/.config/shelm/identities.toml` | identitas |
| `~/.config/shelm/keys.toml` | metadata keychain (tanpa private key) |
| `~/.config/shelm/forwards.toml` | rule port forwarding |
| `~/.config/shelm/snippets.toml` | snippet |
| `~/.local/share/shelm/vault.shelm` | rahasia terenkripsi |
| `~/.local/share/shelm/known_hosts` | host key yang diterima lewat shelm |

- File TOML aman diedit manual. Komentarmu tetap utuh walau ada perubahan dari aplikasi.
- Rahasia tidak pernah ditulis ke TOML.
- **Master password vault tidak bisa dipulihkan bila lupa.**

## Struktur proyek

```
src/main.rs           binary `shelm`
crates/shelm-core     config, vault, keychain, forward, snippet, persist TOML
crates/shelm-ssh      koneksi russh, auth, jump host, SFTP, forwarding, exec
crates/shelm-term     backend terminal (alacritty_terminal), renderer, encoder input
crates/shelm-tui      UI ratatui: host manager, tab/pane, wizard, panel-panel
docs/                 riset, keputusan desain, catatan per milestone, panduan
```

## Pengembangan

```bash
cargo build
cargo test --workspace
cargo clippy --workspace --all-targets
SHELM_LOG=debug shelm    # log di ~/.local/state/shelm/shelm.log
```

## Dokumentasi

- [Panduan pengguna](docs/10-panduan-pengguna.md)
- [Wizard host baru](docs/13-wizard-host.md)
- [Isolasi dari SSH lokal & keychain](docs/12-isolasi-ssh.md)
- [Daftar keputusan desain](docs/00-keputusan.md)
- [Design spec](docs/02-design-spec.md)
- [Checklist uji manual](docs/11-checklist-uji-manual.md)

## Status

Versi awal (`0.0.1`). Semua milestone MVP sudah selesai: terminal, host manager + vault, multi-sesi, SFTP, port forwarding, dan snippet. Saat ini baru diuji di Linux. Dukungan Windows direncanakan.

## Lisensi

MIT
