# Riset Fitur Termius → Referensi untuk TUI Rust

> Tanggal riset: 2026-12-15
> Tujuan: memetakan fitur Termius (dan tier langganannya) sebagai daftar kandidat fitur untuk TUI manajemen VPS berbasis Rust.

## 1. Paket & harga Termius (per Desember 2026)

| Paket | Harga | Yang ditambahkan |
|---|---|---|
| **Starter** | Gratis | Local vault, SSH & SFTP, AI autocomplete, port forwarding |
| **Pro** | $10/bln (tahunan) | Cloud vault pribadi, **sync** antar device, **session logs**, **snippets automation** |
| **Team** | $20/seat/bln | Team vault, real-time collaboration (multiplayer), shared session logs |
| **Business** | $30/seat/bln | Banyak team vault, kontrol akses granular, SAML SSO (add-on) |
| **Enterprise** | Custom | SSO, SOC 2, SLA, dedicated support |

Catatan: sumber pihak ketiga saling bertentangan soal tier beberapa fitur (mis. SFTP, session logs). Halaman pricing resmi dijadikan acuan.

**Yang terkunci di balik langganan (paling relevan untuk penggunaan personal):**
- Sync vault antar device (desktop ↔ mobile)
- Session logs (rekaman sesi yang bisa dicari)
- Snippets automation (jalankan snippet ke banyak host sekaligus)
- Fitur kolaborasi tim (shared vault, multiplayer terminal)

## 2. Inventaris fitur lengkap Termius

### 2.1 Koneksi & protokol
- **SSH** — auth password, key, certificate
- **SFTP** — browser file lokal ↔ remote, upload/download
- **Mosh**, **Telnet**, **Serial**, **Local terminal**
- **Port forwarding** — Local (`-L`), Remote (`-R`), Dynamic/SOCKS (`-D`); rule tersimpan, start/stop sekali klik
- **Jump host / host chain** — per host atau per group
- **Proxy** SOCKS / HTTP
- **Agent forwarding**
- **Post-quantum key exchange**

### 2.2 Autentikasi & kunci
- Manajemen SSH key & certificate (generate, import, export)
- FIDO2 / hardware key, biometric key
- **Identities** — bundel username + password + key, dipakai ulang lintas host
- Known hosts (verifikasi fingerprint server)
- 2FA akun, PIN / biometric lock aplikasi

### 2.3 Vault & enkripsi
- Semua data (host, group, key, snippet, rule forwarding, known hosts) dienkripsi **end-to-end** dengan master password
- Local vault (gratis) vs cloud vault + sync (Pro)

### 2.4 Organisasi host
- **Hosts** — satu mesin bisa punya beberapa protokol, masing-masing dengan port & kredensial sendiri
- **Groups** bersarang dengan **pewarisan setting** (kredensial, jump host, port, dll.)
- **Tags / label**, pencarian cepat
- **Import** dari `~/.ssh/config`, `known_hosts`, CSV, PuTTY, MobaXterm, SecureCRT
- **Cloud auto-import** — AWS, DigitalOcean, Azure (host otomatis sinkron dengan cloud)
- Environment variable per host, **startup command** per host

### 2.5 Terminal & multi-sesi
- Multi-tab
- **Workspaces** — kumpulan sesi + layout, bisa disimpan sebagai template (koneksi, nama tab, layout, working dir, command awal)
- **Split view** hingga 16 terminal, focus mode
- **Broadcast input** — ketik sekali, terkirim ke semua terminal di workspace
- Status indikator per sesi (output baru / butuh input / error)
- Theme & font terminal

### 2.6 Snippets & otomasi
- Snippet = command / script tersimpan, dikelompokkan dalam package
- Jalankan dari side panel, via autocomplete, atau **ke banyak host sekaligus** (Pro)
- **Run in all tabs**
- Startup snippet per host
- AI generate snippet dari deskripsi bahasa natural

### 2.7 Autocomplete
- Sumber saran: history, path, command bawaan, snippet, prompt sudo/password (isi dari Identity)
- Butuh "shell integration" (exec channel tambahan ke server)
- AI command generation (deskripsi → command)

### 2.8 Session logs
- Rekaman otomatis per sesi, bisa dicari & di-bookmark (Pro)

## 3. Pemetaan ke TUI Rust: kelayakan & crate

Legenda kesulitan: 🟢 mudah · 🟡 sedang · 🔴 sulit

| Fitur | Kesulitan | Pendekatan / crate kandidat |
|---|---|---|
| UI TUI (list, form, tab, split) | 🟢 | `ratatui` + `crossterm` |
| Host manager + groups + tags + pewarisan | 🟢 | struct Rust + `serde`; storage `toml`/`sqlite` (`rusqlite`) |
| Import `~/.ssh/config` | 🟢 | `ssh2-config` / `ssh_config` parser |
| Vault terenkripsi master password | 🟡 | `argon2` (KDF) + `chacha20poly1305`/`age`; opsional OS keyring (`keyring`) |
| Koneksi SSH | 🟡 | **A)** native `russh` · **B)** spawn `ssh` sistem lewat PTY (`portable-pty`) |
| Terminal embedded di dalam TUI (tab/split) | 🔴 | `vt100` + `tui-term` (widget ratatui), atau `alacritty_terminal` / `wezterm-term` untuk emulasi lebih lengkap |
| SFTP file browser (dual pane) | 🟡 | `russh-sftp` (jika pakai russh) atau `ssh2` (libssh2) |
| Port forwarding L/R/D + monitor | 🟡 | `russh` channel `direct-tcpip` / `tcpip-forward`; SOCKS5 server sendiri untuk `-D`; atau `ssh -N -L ...` sebagai child process |
| Jump host / ProxyJump | 🟡 | russh: buka `direct-tcpip` lalu SSH di atas stream; atau `ssh -J` |
| Known hosts | 🟢 | parse/tulis `~/.ssh/known_hosts` |
| Key management (generate/import) | 🟢 | `ssh-key` crate (RustCrypto) |
| Agent forwarding / ssh-agent | 🟡 | `russh` agent client; atau delegasi ke `ssh` |
| Snippets + run ke multi-host | 🟢–🟡 | exec channel paralel (`tokio`), tampilkan output per host |
| Broadcast input | 🟡 | gampang **jika** terminal embedded (kirim bytes ke semua sesi) |
| Workspaces (layout tersimpan) | 🟡 | bergantung pada terminal embedded |
| Session logs | 🟢 | tee output sesi ke file (opsional strip ANSI), pencarian dengan `grep`/index sederhana |
| Autocomplete ala Termius | 🔴 | harus intercept input sebelum dikirim ke shell remote; rumit dan rawan bentrok dengan shell |
| Sync antar device | 🟡 | vault terenkripsi disimpan di Git repo / Syncthing / S3 / WebDAV — tidak perlu server sendiri |
| Cloud auto-import (DO, AWS, Vultr, Hetzner) | 🟢–🟡 | panggil REST API provider (`reqwest`) |
| Mosh | 🔴 | lebih masuk akal spawn binary `mosh` |
| Serial / Telnet | 🟡 | `serialport` / implementasi telnet sederhana — prioritas rendah |
| Monitoring VPS (CPU/RAM/disk) — *bukan fitur Termius*, tapi relevan | 🟢 | exec `cat /proc/...` via SSH, tampilkan gauge di ratatui |

## 4. Keputusan arsitektur terbesar

**Native SSH (`russh`) + terminal emulator embedded** vs **delegasi ke OpenSSH sistem**.

| | Native russh + embedded terminal | Delegasi ke `ssh` sistem |
|---|---|---|
| Multi-tab / split / broadcast di dalam TUI | ✅ bisa | ❌ TUI "suspend", ssh ambil alih layar penuh |
| Session logs, status indikator | ✅ mudah | 🟡 terbatas |
| Kompatibilitas `~/.ssh/config`, agent, FIDO2, ProxyCommand | 🟡 harus diimplementasi sendiri | ✅ gratis |
| Kualitas emulasi terminal (vim, htop, tmux) | 🟡 tergantung emulator (vt100 cukup, alacritty_terminal lebih baik) | ✅ sempurna (terminal asli) |
| Kompleksitas | 🔴 tinggi | 🟢 rendah |

Opsi hibrida: **MVP pakai delegasi** (cepat jadi), sambil bikin layer abstraksi `Session` agar backend native bisa ditambahkan belakangan. Atau langsung native karena fitur seperti split/broadcast adalah nilai jual utama.

Tool Rust serupa yang bisa dijadikan referensi: `purple-ssh`, `susshi`, `sushi` (ratatui, umumnya delegasi ke OpenSSH).

## 5. Sumber
- https://termius.com/pricing
- https://docs.termius.com/llms.txt
- https://docs.termius.com/administration/billing-and-plans
- https://termai.sh/blog/termius-free-vs-paid
- https://makerstack.co/reviews/termius-review/
- https://docs.rs/tui-term
- https://docs.rs/crate/purple-ssh/3.3.0
- https://docs.rs/crate/susshi/latest/source/README.md
