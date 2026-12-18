# shelm — Design Spec v0.1

> Status: draf hasil brainstorming, 2026-12-15
> Ringkasan keputusan: lihat [`00-keputusan.md`](00-keputusan.md)

**shelm** — SSH workspace untuk terminal. TUI Rust untuk mengelola VPS: host manager, terminal multi-tab/split, SFTP, port forwarding, dan snippets — semua di satu aplikasi.

---

## 1. Model data & format file

### 1.1 Lokasi file

Dicari lewat crate `directories` (Linux mengikuti XDG; Windows otomatis ke `%APPDATA%`).

```
~/.config/shelm/                 # dapat diedit tangan, aman di-commit ke git
├── config.toml                  # setting aplikasi: prefix key, theme, keymap, perilaku
├── hosts.toml                   # defaults, groups, hosts
├── identities.toml              # username + metode auth (TANPA rahasia)
├── snippets.toml
└── forwards.toml                # rule port forwarding

~/.local/share/shelm/            # data aplikasi
├── vault.shelm                  # rahasia terenkripsi (password, passphrase, private key)
├── known_hosts                  # fingerprint yang diterima lewat shelm
└── (session logs ada di ~/.local/state/shelm/logs, lihat M17)

~/.local/state/shelm/
├── logs/<host>/*.log            # session log teks bersih (M17)
└── shelm.log                    # log debug aplikasi (tracing), bukan session log
```

Prinsip:
- **Rahasia tidak pernah masuk TOML.** TOML hanya berisi hal yang aman dibaca orang lain.
- **ID berupa slug** yang dibuat manusia (`web-prod`, `production`) — stabil, mudah dirujuk, ramah diff/sync.
- Saat shelm menulis TOML (tambah/edit host dari UI), pakai **`toml_edit`** agar komentar & format buatan user tetap utuh.
- Tidak ada state volatil (last connected, window size) di file config → disimpan di `~/.local/state`, supaya sync nanti tidak konflik.

### 1.2 `hosts.toml`

```toml
# Berlaku untuk semua host kecuali di-override
[defaults]
port = 22
identity = "personal"
keepalive = 30            # detik

[groups.production]
name = "Production"
tags = ["prod"]
jump = "bastion"          # semua host di group ini lewat bastion
color = "red"             # aksen visual tab/pane: pengingat ini server produksi

[groups.production-web]
name = "Web"
parent = "production"     # group bersarang

[groups.personal]
name = "Personal"

[hosts.bastion]
name = "Bastion"
address = "bastion.example.com"
group = "production"
jump = ""                 # override: bastion tidak lewat dirinya sendiri

[hosts.web-prod]
name = "Web Prod 1"
address = "203.0.113.10"
group = "production-web"
tags = ["nginx", "laravel"]
startup = "cd /var/www/app"           # dijalankan sekali setelah shell siap
env = { APP_ENV = "production" }      # butuh AcceptEnv di server

[hosts.vps-belajar]
name = "VPS Belajar"
address = "198.51.100.7"
port = 2222
user = "alan"                         # user inline tanpa identity
group = "personal"
```

**Resolusi setting (pewarisan):** `host` → `group` → `parent group` → … → `[defaults]` → default bawaan shelm. Field pertama yang terisi menang. String kosong (`jump = ""`) berarti "hapus warisan".

Field host yang didukung di MVP: `name, address, port, user, identity, group, tags, jump, startup, env, keepalive, color`.

### 1.3 `identities.toml`

```toml
[identities.personal]
user = "root"
auth = ["agent", "key", "password"]   # urutan dicoba
key = "~/.ssh/id_ed25519"             # key di disk (passphrase boleh disimpan di vault)

[identities.deploy]
user = "deploy"
auth = ["key"]
key = "vault"                         # private key disimpan di dalam vault
```

Rahasia di vault dirujuk dengan key berpola tetap — tidak perlu ditulis di TOML:

| Kunci vault | Isi |
|---|---|
| `identity/<id>/password` | password user |
| `identity/<id>/passphrase` | passphrase key file |
| `identity/<id>/key` | private key (jika `key = "vault"`) |
| `host/<id>/password` | password untuk host dengan user inline |

### 1.4 Vault (`vault.shelm`)

- Format: header (magic `SHELMVLT`, versi, parameter Argon2id, salt) + nonce + ciphertext.
- KDF: **Argon2id** (default ~64 MiB, 3 iterasi; parameter disimpan di header agar bisa dinaikkan).
- Cipher: **XChaCha20-Poly1305**. Isi plaintext: map `String → SecretValue`, diserialisasi (mis. `postcard`/JSON).
- Ditulis atomik (tulis ke file sementara → `fsync` → rename). Backup otomatis `vault.shelm.bak` sebelum menimpa.
- **Unlock malas (lazy):** aplikasi terbuka tanpa minta master password; prompt baru muncul saat rahasia pertama kali dibutuhkan. Host yang auth-nya cukup dengan ssh-agent tidak pernah memicu prompt.
- Key hasil derivasi disimpan di memori dengan `secrecy`/`zeroize`; auto-lock setelah idle (default 15 menit, dapat diatur).
- Pasca-MVP: opsi cache master key di OS keyring (`keyring` crate).

### 1.5 `~/.ssh/config` & known_hosts

- `~/.ssh/config` dibaca **sebagai sumber read-only** dan tampil sebagai group virtual "ssh config" di daftar host. Didukung: `Host, HostName, User, Port, IdentityFile, ProxyJump`. Wildcard `Host *` diterapkan sebagai default untuk entri tersebut. `ProxyCommand` tidak didukung (ditandai ⚠ di UI).
- Aksi **"Import ke shelm"** menyalin entri ke `hosts.toml` agar bisa diedit penuh.
- Known hosts: **membaca** `~/.ssh/known_hosts` + `~/.local/share/shelm/known_hosts`; **menulis** hanya ke file milik shelm (tidak mengubah file OpenSSH).

### 1.6 `snippets.toml`

```toml
[snippets.update-system]
name = "Update sistem"
tags = ["maintenance"]
script = """
sudo apt update && sudo apt -y upgrade
"""

[snippets.disk-usage]
name = "Cek disk"
script = "df -h / && du -sh /var/log"
hosts = ["web-prod", "vps-belajar"]   # target default untuk "run di banyak host"
```

### 1.7 `forwards.toml`

```toml
[forwards.db-prod]
name = "Postgres prod"
kind = "local"             # local | remote | dynamic
host = "web-prod"          # host SSH yang dipakai
bind = "127.0.0.1:15432"
target = "10.0.0.5:5432"   # tidak dipakai untuk dynamic
auto_start = false
```

---

## 2. Arsitektur internal

### 2.1 Struktur Cargo workspace

```
shelm/
├── Cargo.toml                 # workspace
├── crates/
│   ├── shelm-core/            # model config, resolusi pewarisan, vault, storage, known_hosts
│   ├── shelm-ssh/             # russh: connect (jump chain), auth, pty, exec, sftp, forwarding
│   ├── shelm-term/            # trait TerminalBackend + impl alacritty_terminal + render ke ratatui + encoding input
│   └── shelm-tui/             # state aplikasi, view, keymap, layout
└── src/main.rs                # binary `shelm`: CLI (clap), init logging, jalankan TUI
```

Alasan dipecah sejak awal: batas modul jelas (core tidak tahu soal UI, ssh tidak tahu soal ratatui), compile inkremental lebih cepat, dan porting Windows terisolasi di beberapa titik saja.

### 2.2 Konsep runtime

```
ConnectionManager
 └─ Connection (1 per host aktif, ref-counted, dipakai bersama)
     ├─ Channel PTY  → Session (terminal)    ┐
     ├─ Channel PTY  → Session (terminal #2) │  semua multiplex di atas
     ├─ SFTP subsystem → SftpSession         │  satu koneksi SSH:
     ├─ direct-tcpip / tcpip-forward → Forward│  buka SFTP tidak perlu
     └─ exec → SnippetRun                    ┘  login ulang

Workspace (UI)
 └─ Tab[]
     └─ Layout tree (split horizontal/vertikal, biner)
         └─ Pane → View: Terminal(session_id) | Sftp(id) | Forwards | SnippetResult(id)
```

- **Session terpisah dari Pane**: pane hanya "jendela" ke session. Ini memungkinkan memindah session antar tab, zoom pane, dan menutup pane tanpa memutus koneksi (opsional).
- **Connection dipakai bersama**: membuka tab kedua, SFTP, atau forward ke host yang sudah terhubung tidak memicu auth ulang. Connection ditutup saat ref-count nol (dengan grace period singkat).
- **Jump host**: Connection ke `web-prod` dibuat dengan membuka Connection ke `bastion` lalu channel `direct-tcpip` → handshake SSH di atas stream itu. Rantai multi-hop = rekursif.

### 2.3 Alur async (tokio)

```
            ┌────────────────── UI task (pemilik App state) ──────────────────┐
crossterm   │  select! {                                                      │
EventStream ┼─► input  → keymap → aksi / kirim bytes ke session               │
            │   AppEvent dari mpsc ◄── session dirty, status koneksi, SFTP,   │
            │                          progress transfer, hasil snippet       │
            │   tick render (maks ~60 fps, hanya jika ada yang dirty)         │
            │  }                                                              │
            └─────────────────────────────────────────────────────────────────┘
                     │ bytes input / resize            ▲ Dirty(session_id)
                     ▼                                 │
            ┌── Session task (1 per terminal) ──────────────────────────────┐
            │  baca channel SSH → feed ke Term (alacritty) di Arc<FairMutex> │
            │  tulis input ke channel; window_change saat resize            │
            │  tee ke session log (M17)                                     │
            └───────────────────────────────────────────────────────────────┘
```

- Parsing output terjadi di **session task**, bukan di UI task → output deras (`cat` file besar, `yes`) tidak membekukan UI. UI hanya mengunci Term sebentar saat render.
- Render **dibatasi frame rate** dan hanya saat ada perubahan → hemat CPU saat idle.
- Semua komunikasi lewat channel (`mpsc`); tidak ada `await` blocking di UI task.

### 2.4 `shelm-term`: hal yang harus ditulis sendiri

`alacritty_terminal` menyediakan parser VT + grid + scrollback, tetapi **tidak** menyediakan:
1. **Renderer** — konversi grid (cell, warna, atribut, kursor, wide char) ke `ratatui::Buffer`.
2. **Encoding input** — konversi `crossterm::KeyEvent` menjadi byte escape sequence, dengan memperhatikan mode terminal (application cursor keys / DECCKM, keypad mode, bracketed paste, mouse reporting SGR). Ini sumber bug klasik; wajib punya unit test.
3. **Seleksi & clipboard** — copy mode + mouse selection; copy ke clipboard lewat **OSC 52** (bekerja meski shelm berjalan di dalam terminal lain/SSH), fallback `arboard`.

Trait `TerminalBackend` membungkus ketiganya agar backend bisa diganti (`vt100`) bila spike M0 gagal.

### 2.5 Crate kandidat

| Kebutuhan | Crate |
|---|---|
| TUI | `ratatui`, `crossterm` (fitur `event-stream`) |
| Async | `tokio` |
| SSH / SFTP | `russh`, `russh-sftp`, `ssh-key` |
| Emulator | `alacritty_terminal` |
| Config | `serde`, `toml`, `toml_edit` |
| Vault | `argon2`, `chacha20poly1305`, `zeroize`, `secrecy` |
| Path | `directories` |
| Fuzzy search | `nucleo-matcher` (dari Helix) |
| CLI & error | `clap`, `color-eyre` / `thiserror` |
| Logging | `tracing`, `tracing-appender` (ke file — stdout dipakai TUI) |
| Clipboard | OSC 52 manual, `arboard` (fallback) |

---

## 3. UX

### 3.1 Layout utama

```
┌ Hosts ───────────────┐┌ [1] web-prod ─ [2] db ─ [3] SFTP: web-prod ───────┐
│ / cari…              ││ root@web-prod:~#                                  │
│ ▾ Production   [prod]││                                                   │
│   ● web-prod         ││                                                   │
│   ● db-prod          ││                                                   │
│ ▾ Personal           ││                                                   │
│   ○ vps-belajar      ││                                                   │
│ ▸ ssh config     (ro)││                                                   │
└──────────────────────┘└───────────────────────────────────────────────────┘
 NORMAL  ^a ? bantuan  ^a c tab  ^a | split  ^a s sftp  ^a f fwd  ^a e snippet
```

- `●` terhubung · `○` belum · `◐` menghubungkan · `✖` error. Badge tab: output baru (●), disconnect (✖).
- Sidebar host dapat disembunyikan (`^a w`) agar terminal memakai lebar penuh.
- Host dengan `color` (mis. production = merah) memberi garis aksen di tab/pane → mengurangi risiko salah ketik di server produksi.

### 3.2 Fokus & mode

Dua konteks fokus:
1. **Sidebar / view non-terminal** — tombol langsung (tanpa prefix), gaya vim.
2. **Pane terminal** — semua tombol diteruskan ke remote, **kecuali prefix** (`Ctrl+a` default).

### 3.3 Peta tombol

**Sidebar host**

| Tombol | Aksi |
|---|---|
| `j`/`k`, `↑`/`↓` | navigasi |
| `/` | fuzzy search (nama, address, tag) |
| `Enter` | connect di tab baru |
| `Shift+Enter` | connect di split pane aktif |
| `n` / `e` / `D` | host baru / edit / hapus |
| `Space` | tandai (untuk multi-select: snippet multi-host, connect banyak) |
| `s` / `f` | SFTP / port forwarding untuk host terpilih |
| `i` | import dari ssh config |
| `l`/`Tab` | pindah fokus ke pane |
| `?` / `q` | bantuan / keluar |

**Prefix (`Ctrl+a`, lalu…)**

| Tombol | Aksi |
|---|---|
| `Ctrl+a` | kirim `Ctrl+a` literal ke remote |
| `c` | tab baru (buka host picker) |
| `1`…`9`, `n`/`p` | pindah tab |
| `\|` / `-` | split vertikal / horizontal (picker: host sama atau host lain) |
| `h j k l` / panah | pindah pane |
| `z` | zoom pane |
| `x` | tutup pane |
| `b` | toggle **broadcast input** ke semua pane di tab |
| `[` | copy/scroll mode (navigasi vim, `v` seleksi, `y` copy) |
| `s` | SFTP untuk host di pane aktif |
| `f` | panel port forwarding |
| `e` | snippet palette |
| `r` | reconnect session |
| `w` | toggle sidebar host |
| `:` | command palette (semua aksi, fuzzy) |
| `?` | bantuan |

Semua tombol dapat diubah di `config.toml` (`[keys]`).

### 3.4 Alur connect pertama kali

1. Resolusi setting host (pewarisan) → bangun rantai jump.
2. **Host key belum dikenal** → modal: fingerprint SHA256 + tipe key → `[a]` terima & simpan · `[o]` sekali saja · `[r]` tolak.
3. **Host key berubah** → modal merah peringatan MITM; default tolak; terima hanya dengan konfirmasi ketik `yes`.
4. Auth sesuai urutan `auth`: agent → key (passphrase dari vault atau prompt) → password / keyboard-interactive (dari vault atau prompt).
5. Prompt password/passphrase punya opsi **"Simpan ke vault"** → jika vault terkunci, minta master password sekali.
6. Shell siap → jalankan `startup` → status `●`.
7. Disconnect → overlay pada pane: `koneksi terputus — [r] reconnect  [x] tutup`. Reconnect otomatis opsional (backoff).

### 3.5 SFTP (dual pane, ala Midnight Commander)

```
┌ Lokal: ~/projects ─────────┐┌ web-prod: /var/www/app ────┐
│ ..                         ││ ..                          │
│ ▸ src/                     ││ ▸ storage/                  │
│   README.md        2.1 KB  ││   .env              1.2 KB  │
│ * build.zip       45.0 MB  ││   artisan           1.7 KB  │
└────────────────────────────┘└─────────────────────────────┘
 Transfer: build.zip → /var/www/app  ███████░░░ 70%  12 MB/s
 Tab pindah sisi · Space tandai · c salin · r rename · D hapus · m mkdir · / filter
```

- `c` salin dari sisi aktif ke sisi lain (upload/download otomatis sesuai arah); direktori rekursif.
- Antrian transfer di bawah, paralel terbatas (default 3), bisa dibatalkan.
- Konfirmasi sebelum menimpa/menghapus.
- Dapat dibuka sebagai tab sendiri atau sebagai pane di samping terminal.

### 3.6 Port forwarding

```
┌ Port Forwarding ───────────────────────────────────────────────────┐
│   NAMA            JENIS  HOST       BIND             TARGET          STATUS │
│ ● Postgres prod   L      web-prod   127.0.0.1:15432  10.0.0.5:5432   2 conn │
│ ○ Redis staging   L      staging-1  127.0.0.1:16379  127.0.0.1:6379  stop   │
│ ● SOCKS           D      bastion    127.0.0.1:1080   —               0 conn │
│ ✖ Webhook dev     R      vps-bel…   0.0.0.0:8080     localhost:3000  ditolak│
└────────────────────────────────────────────────────────────────────┘
 Enter start/stop · n baru · e edit · D hapus · a auto-start
```

- Forward berjalan di atas Connection bersama; jika host belum terhubung, shelm membuka koneksi background (tanpa terminal).
- `dynamic` = server SOCKS5 lokal yang ditulis sendiri di atas channel `direct-tcpip`.
- Error ditampilkan apa adanya (mis. "remote forward ditolak — cek `GatewayPorts`/`AllowTcpForwarding`").

### 3.7 Snippets

Snippet palette (`^a e`) dengan fuzzy search, lalu pilih mode:

| Mode | Perilaku |
|---|---|
| **Paste** | tempel ke pane aktif (tanpa Enter otomatis — aman) |
| **Run di pane aktif** | tempel + Enter |
| **Run di semua pane tab** | sama, ke semua pane (pakai mekanisme broadcast) |
| **Run di banyak host** | exec channel paralel ke host terpilih / `hosts` default snippet; tidak perlu pane terbuka |

Tampilan hasil multi-host:

```
┌ Snippet: Cek disk — 3 host ────────────────────────────────────┐
│ ✔ web-prod      exit 0   0.8s  │ Filesystem  Size Used Avail … │
│ ✔ db-prod       exit 0   1.1s  │ /dev/vda1    80G  41G   39G … │
│ ✖ vps-belajar   exit 1   0.4s  │                               │
└────────────────────────────────────────────────────────────────┘
 j/k pilih host · Enter lihat output penuh · R jalankan ulang yang gagal
```

- Batas paralel dapat diatur (default 8). Konfirmasi ekstra bila target mencakup host bertag `prod`.

---

## 4. Roadmap & kriteria selesai

| Milestone | Selesai jika… |
|---|---|
| **M0 Spike** | 1 host hardcode, 1 pane: `vim`, `htop` (termasuk mouse), `tmux`, `less`, resize, Unicode/emoji lebar, true color berjalan benar; `cat` file 100 MB tidak membekukan UI; latensi ketik tidak terasa. **Gagal → evaluasi `vt100`** |
| **M1 Host manager** | CRUD host/group/identity dari UI + edit TOML manual; pewarisan; fuzzy search; ssh config read-only + import; vault + lazy unlock; auth password/key/agent; known_hosts |
| **M2 Multi-sesi** | tab, split, zoom, prefix key, jump host multi-hop, reconnect, status badge, copy mode + OSC 52, broadcast |
| **M3 SFTP** | dual pane, transfer rekursif dengan antrian & progress, rename/hapus/mkdir |
| **M4 Port forwarding** | L/R/D, auto-start, monitor koneksi |
| **M5 Snippets** | palette, 4 mode run, hasil multi-host, startup command → **MVP selesai** |
| Pasca-MVP | ~~session logs~~ (M17), sync vault (git/folder), ~~monitoring VPS~~ (M20), import cloud (DO/Vultr/Hetzner), theme, ~~variabel snippet `{{var}}`~~ (M16), Windows |

## 5. Strategi pengujian

- **Integrasi**: container Docker `openssh-server` (password, key, jump host berantai) dijalankan di test lokal/CI.
- **Unit**: resolusi pewarisan config, round-trip vault (enkripsi/dekripsi, password salah, file korup), encoding input keyboard per mode terminal, parser ssh config.
- **Snapshot render**: `ratatui::backend::TestBackend` untuk view utama.

## 6. Risiko

| Risiko | Mitigasi |
|---|---|
| API `alacritty_terminal` & `russh` sering berubah (belum 1.0) | pin versi; bungkus di balik trait milik sendiri |
| Encoding input keyboard salah → aplikasi remote berperilaku aneh | test matrix per mode; bandingkan dengan output `showkey -a` |
| Performa render saat banyak pane & output deras | parsing di session task, render di-cap & hanya saat dirty |
| Fitur OpenSSH yang tidak didukung (ProxyCommand, Match, Include, sertifikat) | tandai jelas di UI; dokumentasikan; tambahkan bertahap |
| Kehilangan master password = rahasia hilang | peringatan saat setup; rahasia di vault hanya pelengkap (key file tetap di disk) |
| Windows: ssh-agent (named pipe / Pageant), path, ConPTY tidak relevan (tidak spawn proses lokal) | isolasi di `shelm-ssh::agent` & `directories` |
