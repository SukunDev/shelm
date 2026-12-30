# Panduan Pengguna shelm

**shelm** adalah SSH workspace untuk terminal: host manager, terminal multi-tab dan split, SFTP, port forwarding, dan snippet dalam satu aplikasi TUI.

> Tampilan aplikasi (menu, bantuan, pesan) berbahasa Inggris. Panduan ini tetap berbahasa Indonesia; nama tombolnya sama.

## Instalasi
Paket siap pasang (Arch/CachyOS, Debian/Ubuntu, Fedora, tar.gz) ada di GitHub Releases; lihat [Rilis paket](21-rilis-paket.md). Build dari source:

```bash
git clone git@github.com:SukunDev/shelm.git
cd shelm
cargo install --path .        # binary: ~/.cargo/bin/shelm
shelm                         # langsung membuka daftar host
```
Kebutuhan: Linux, Rust 1.99+, serta cmake dan compiler C (untuk `aws-lc-rs`). Terminal yang mendukung true color dan OSC 52 (clipboard) disarankan, misalnya kitty, Alacritty, WezTerm, foot, Konsole, atau GNOME Terminal versi baru.

## Lokasi file
| File | Isi |
|---|---|
| `~/.config/shelm/hosts.toml` | defaults, grup, host |
| `~/.config/shelm/identities.toml` | identitas (user + key) |
| `~/.config/shelm/forwards.toml` | rule port forwarding |
| `~/.config/shelm/snippets.toml` | snippet |
| `~/.config/shelm/settings.toml` | setelan umum (`update_check`, `snippet_parallel`, `log_retention_days`, `log_fullscreen`, `risky_commands`, `vault_keyring`, `theme`, `accent`, `[keys]`) |
| `~/.local/state/shelm/update.json` | hasil cek update terakhir |
| `~/.config/shelm/workspaces.toml` | workspace: susunan tab dan split bernama |
| `~/.config/shelm/keys.toml` | keychain: nama, fingerprint, public key (tanpa private key) |
| `~/.local/share/shelm/vault.shelm` | **rahasia terenkripsi** (password, passphrase) |
| `~/.local/share/shelm/known_hosts` | host key yang diterima lewat shelm |
| `~/.local/state/shelm/specs.json` | cache specs VPS per host |
| `~/.local/state/shelm/recent.json` | waktu terakhir connect per host |
| `~/.local/state/shelm/snippet-vars.json` | nilai variabel snippet terakhir |
| `~/.local/state/shelm/snippet-runs/*.txt` | hasil snippet multi-host yang disimpan dengan `s`, permission 0600. Dihapus otomatis setelah `log_retention_days` hari |
| `~/.local/state/shelm/logs/<host>/*.log` | session log teks bersih (`^a g` atau `log = true`), permission 0600. Dihapus otomatis setelah `log_retention_days` hari |
| `~/.local/state/shelm/metrics/<host>.bin` | riwayat CPU/RAM per menit, 24 jam, ukuran tetap 11,5 KB per host, permission 0600 |
| `~/.local/state/shelm/history.jsonl` | riwayat koneksi (host, waktu, durasi, status), permission 0600. Tanpa password, key, atau isi sesi |
| `~/.local/state/shelm/session.json` | snapshot sesi terakhir (layout, isi layar, folder). **Tidak dienkripsi**, permission 0600 |
| `~/.local/state/shelm/shelm.log` | log debug. Atur levelnya dengan `SHELM_LOG=debug shelm`. Di atas 5 MB dipindah ke `shelm.log.old` saat start |

- Semua file TOML boleh diedit manual. Komentarmu tetap utuh walau ada perubahan dari aplikasi.
- **Terisolasi dari SSH lokal:**
  - `~/.ssh/config` tidak dibaca otomatis; host dari sana hanya masuk lewat **impor (`I`)**.
  - Impor mengikuti `Include` (termasuk wildcard seperti `conf.d/*.conf`) dan `Match` dengan kriteria `all`, `host`, `originalhost`, dan `user`. Blok `Match exec` dan kriteria lain dilewati, dan directive yang belum didukung ditandai ⚠ di dialog impor. `ProxyCommand`, `PreferredAuthentications`, `CertificateFile`, dan `HostKeyAlias` ikut terbawa.
  - `~/.ssh/known_hosts` dan ssh-agent sistem tidak dipakai.
  - Private key disimpan di **keychain** (vault).

## Daftar host
Host tampil sebagai **kartu** per grup. Tiap kartu berisi status (`●` tersambung, `◐` menyambung, `○` belum ada sesi), nama, waktu terakhir connect, `user@host`, OS server, dan tag. Detail host terpilih ada di bawah grid.

**Monitoring live:** selama host punya pane yang tersambung, kartu menampilkan `CPU 23% · RAM 55%` dan kolom SERVER di detail bertanda `live`. Kolom itu berisi grafik kecil riwayat CPU dan RAM, beban per core (`Cores`), filesystem lain selain `/`, dan proses teratas menurut CPU (`Top`). Angka diperbarui tiap 5 detik saat daftar host tampil, dan tiap 15 detik saat tab sesi yang tampil, agar riwayatnya tidak terputus. Di layar yang pendek, baris yang kurang penting disembunyikan lebih dulu.

| Tombol | Aksi |
|---|---|
| `Enter` / klik 2× | connect di tab baru |
| `v` / `Shift+Enter` | connect sebagai split di tab terakhir (`Alt+Enter` untuk terminal yang tidak membedakan `Shift+Enter`) |
| `h j k l` / panah | pindah kartu |
| `g` `G` / PgUp PgDn | kartu pertama / terakhir / satu layar |
| `[` `]` | filter: Semua, tiap grup, tiap `#tag` (atau klik chip) |
| `o` | urut per grup ↔ terakhir dipakai |
| `/` | cari (nama, alamat, user, grup, tag) |
| `s` | SFTP ke host terpilih |
| `f` | port forwarding |
| `x` / `X` | snippet |
| `n` | **host baru lewat wizard 5 langkah** |
| `e` `d` | edit (form lengkap) / hapus |
| `I` | impor dari `~/.ssh/config` (host, ProxyJump, key → keychain) |
| `i` `m` | kelola identitas / grup / **keychain** (`m`, lalu `Tab`) |
| `L` | kunci / buka / buat vault |
| `H` | riwayat koneksi |
| `P` | ganti master password vault (password lama wajib) |
| `1-9` `Tab` | buka tab sesi |
| `:` | command palette (aksi, `Connect: <host>`, `Snippet: <nama>`) |
| `?` | bantuan |
| `q` | keluar |

### Specs server
Setiap connect, shelm mengambil specs VPS di background: OS, kernel, CPU, RAM, disk, uptime, load, dan IP. Hasilnya tampil di panel **Detail** sebagai bagian **Server**, termasuk saat offline, dengan keterangan kapan terakhir diambil. Datanya diperbarui paling sering sekali per 10 menit per host.

## Di dalam sesi: prefix `Ctrl+a`
| Tombol | Aksi |
|---|---|
| `^a w` / `^a 0` | daftar host (sesi tetap hidup) |
| `^a 1-9`, `^a n` / `^a p` | pindah tab |
| `^a N` | workspace baru |
| `^a (` / `^a )` | workspace sebelumnya / berikutnya |
| `^a B` | panel samping: penuh / ringkas / tersembunyi |
| `^a v` / `^a -` | split kiri-kanan / atas-bawah, koneksi sama tanpa login ulang. `^a \|` juga kiri-kanan |
| `^a h j k l` / panah | pindah pane |
| `^a H J K L` / Shift+panah | ubah ukuran pane, 5% per tekan. Dalam 1 detik bisa diulang tanpa `^a`. Garis pemisah juga bisa di-drag dengan mouse |
| `^a =` | samakan ukuran pane |
| `^a z` | zoom pane |
| `^a b` | broadcast ketikan ke semua pane di tab |
| `^a g` | rekam sesi pane ke file log (nyala/mati) |
| `^a [` | copy mode: `hjkl`, `v`/`V` pilih, `y` salin ke clipboard |
| `^a s` | SFTP di samping pane |
| `^a f` | port forwarding |
| `^a X` / `^a e` | snippet |
| `^a PgUp` / `^a PgDn` | scroll history |
| `^a x` / `^a &` | tutup pane / tutup tab |
| `^a ^a` | kirim `Ctrl+a` ke server |
| `^a ?` | bantuan |
| `^a :` | command palette: cari dan jalankan aksi apa pun, connect ke host, atau buka snippet |
| `^a q` | keluar |

### Mengubah tombol
- Prefix dan tombol-tombol di atas, juga tombol daftar host, bisa diubah lewat `[keys]` di `~/.config/shelm/settings.toml`, misalnya `prefix = "C-b"` agar sama dengan tmux. Bantuan `?` dan status bar ikut menampilkan tombol yang baru.
- Jalankan `shelm keys` untuk melihat semua nama aksi dan tombol bawaannya, siap disalin.

### Update shelm
- Saat dibuka dan selama terbuka (maksimal sekali sehari), shelm mengecek versi baru di GitHub. Bila ada, tab bar menampilkan `↑ update 0.3.0`.
- `U` di daftar host (atau `^a U`) membuka dialog update. `Enter` mengunduh dan memverifikasi tanda tangan rilis, lalu memasang:
  - paket (`pacman`/`apt`/`dnf`/`zypper`): dijalankan di terminal dengan `sudo`, jadi ketik password bila diminta;
  - tar.gz: binary diganti langsung.

  Setelah itu `Enter` untuk restart; tab dan split kembali.
- `a` di dialog mematikan/menyalakan cek otomatis (`update_check` di `~/.config/shelm/settings.toml`).

### Panel samping
- Panel di kiri berisi **workspace** dan **host** (yang tersambung dulu). Klik workspace untuk berpindah, klik host untuk ke sesinya atau connect, dan klik kanan untuk menu. `+` membuat workspace baru.
- Status workspace: `●` tersambung, `*` ada output baru, `◐` menyambung, `✖` ada yang berakhir, `·` kosong, `○` tersimpan dan belum dibuka.
- Bentuknya mengikuti lebar terminal: penuh mulai 110 kolom, hanya nomor workspace di 64–109, dan tersembunyi di bawahnya. `^a B` (atau `«` `»`) mengubahnya sampai shelm ditutup; `sidebar = "full"`, `"compact"`, atau `"hidden"` di `settings.toml` menetapkannya.

### Workspace
- **Workspace** mengelompokkan tab. shelm mulai dengan satu workspace (`Main`); `^a N` membuat yang baru, dan `^a (` / `^a )` berpindah. Tab bar dan `^a 1-9` hanya berisi tab workspace aktif. Workspace yang kosong hilang saat ditinggalkan, dan semuanya kembali saat shelm dibuka lagi.
- `w` atau `W` di daftar host (atau `^a W` di sesi) membuka daftar workspace: yang terbuka, lalu yang tersimpan (`○`). `Enter` berpindah atau membuka. Host yang sudah tersambung tidak login ulang, dan host lain cukup login sekali.
- `s` menyimpan susunan workspace terpilih (host tiap pane, split, SFTP, folder), `e` ganti nama, `x` menutup workspace beserta tabnya, `d` menghapus salinan tersimpannya saja, dan `n` membuat workspace baru. Perubahan tidak disimpan otomatis.
- Disimpan di `~/.config/shelm/workspaces.toml` dan bisa diedit tangan; layout ditulis ringkas seperti `v(0, h(1, 2))@60`. Pane SFTP ikut menyimpan folder kedua panelnya (`local` / `remote`).

### Session log
- `^a g` merekam output pane aktif ke `~/.local/state/shelm/logs/<host>/`. Tekan lagi untuk berhenti. Selama merekam, status bar menampilkan ` REC ` dan tab ditandai `◉`.
- Isinya teks bersih tanpa kode warna. Progress bar hanya tersimpan keadaan akhirnya. Untuk aplikasi layar penuh (vim, htop, less), yang tersimpan adalah layar terakhirnya saat ditutup, di antara dua penanda. Tulis `log_fullscreen = "off"` di `settings.toml` bila cukup satu baris penanda saja.
- Agar host selalu direkam sejak connect, isi field **Log** dengan `y` di form host atau grup, atau tulis `log = true` di `hosts.toml`. Rekaman berlanjut di file yang sama saat koneksi disambung ulang.
- **Setelah shelm ditutup dan dibuka lagi**, pane yang sedang merekam (lewat `^a g` atau `log = true`) merekam lagi begitu tersambung, selalu ke **file baru**. File lama tidak pernah ditimpa atau ditambahi. Header file baru berisi `# continued from: <file lama>`, dan muncul flash `Session log resumed in a new file`. Pane yang rekamannya dimatikan dengan `^a g` tetap mati, walau host-nya `log = true`. Setelan `log` di `hosts.toml` tidak berubah; status rekaman per pane disimpan di `session.json`.
- Saat shelm dibuka, session log dan hasil snippet yang lebih tua dari 90 hari dihapus. Ubah dengan `log_retention_days = 30` di `settings.toml`, atau `0` agar disimpan selamanya.

### Riwayat monitoring dan jaringan
- Detail host (kolom **SERVER**) menampilkan riwayat CPU dan RAM:
  - baris `1h`: 12 kolom, masing-masing 5 menit;
  - baris `24h`: 24 kolom per jam (lebih sedikit bila sempit);
  - `max` adalah rata-rata per menit tertinggi dalam jendela itu; lonjakan beberapa detik tidak terlihat;
  - kolom kosong berarti tidak ada data, karena host tidak tersambung saat itu.
- Riwayat disimpan di disk, jadi tetap terlihat setelah shelm dibuka lagi atau saat host tidak tersambung. Data hanya dikumpulkan selama host tersambung.
- Penyimpanan: `~/.local/state/shelm/metrics/<host>.bin`, ukurannya tetap 11,5 KB per host (satu slot per menit, 24 jam), permission 0600. File tidak pernah tumbuh, dan file host yang dihapus dibuang saat shelm dibuka.
- Saat tersambung, baris `Net` menampilkan laju jaringan total semua interface selain loopback: `↓` diterima server, `↑` dikirim server, diikuti nama interface yang aktif.

### Riwayat koneksi
- `H` di daftar host (atau palette: **Connection history**) menampilkan koneksi terakhir: waktu mulai, nama host, `user@alamat:port`, jenis (`shell` / `sftp`), durasi, dan status.
- Status:
  - `open`: masih tersambung;
  - `closed`: ditutup, shell selesai, atau shelm ditutup;
  - `disconnected`: koneksi putus;
  - `failed: <alasan>`: connect gagal;
  - `unknown`: shelm berhenti mendadak sebelum sesi selesai.
- Ketik untuk menyaring (nama, alamat, atau status, mis. `failed`). `Enter` connect lagi ke host itu dengan jenis yang sama. `Ctrl+D` menghapus semua riwayat setelah konfirmasi.
- Yang disimpan hanya data di atas; password, key, dan isi sesi tidak pernah dicatat. Riwayat dibatasi 1000 entri terbaru, dan entri yang lebih tua dari `log_retention_days` dibuang saat shelm dibuka.
- Port forwarding dan snippet tidak masuk riwayat; yang dicatat hanya pane terminal dan SFTP.

### Theme dan warna aksen
- Tiga preset warna antarmuka, semuanya memakai warna 16/256 sehingga aman di terminal tanpa true color:
  - `default`: tampilan biasa;
  - `light`: untuk terminal berlatar terang (teks redup, pilihan, dan status bar terang; kuning diganti oranye gelap agar terbaca);
  - `high-contrast`: warna terang untuk latar gelap.
- Ganti lewat palette (`:` lalu `theme`): perubahan langsung terlihat dan tersimpan ke `settings.toml` (`theme = "light"`). Kembali ke **Theme: default** menghapus setelan itu.
- `accent = "magenta"` (nama warna seperti di field Color host, atau `#rrggbb` untuk terminal true color) mengganti warna aksen preset: judul, item aktif, chip filter, tombol. Warna teks di atasnya (hitam atau putih) dipilih otomatis agar terbaca.
- Nilai yang salah tidak menghentikan shelm: muncul peringatan saat start dan nilai bawaan dipakai.
- Warna aksen per host (field **Color**) tidak terpengaruh theme.

### Warna host
- Field **Color** di form host atau grup (atau `color = "red"` di `hosts.toml`) memberi warna aksen: border kartu di daftar host, strip `▌` di depan nomor tab, dan garis pemisah pane yang aktif. Gunanya agar server production tidak tertukar dengan staging.
- Nilainya nama (`red`, `yellow`, `green`, `blue`, `magenta`, `cyan`, `white`, `gray`, `light-red`, …) atau `#rrggbb`. Kosong = ikut grup / `[defaults]`, `-` = tanpa warna walau grup berwarna.
- Host berwarna **merah** dianggap production: snippet multi-host menampilkan badge PROD dan meminta konfirmasi, sama seperti host bertag `prod`.
- Wizard host baru punya pilihan warna di langkah 4.

### Mouse di tab bar, status bar, dan dialog
- **Klik tab** untuk pindah, **klik tengah** untuk menutupnya, dan putar **roda** di tab bar untuk berpindah tab. `≡ Hosts` membuka daftar host.
- Yang bisa diklik disorot saat kursor di atasnya.
- Klik badge di kanan atas (update, forward, vault) untuk membuka panelnya atau mengunci vault.
- Klik petunjuk di baris bawah (mis. `^a v split`) sama dengan menekan tombolnya. Ini juga berlaku di dialog, wizard, dan pane SFTP.
- Di daftar: **klik** memilih, **klik 2×** sama dengan `Enter`, dan **roda** menggeser pilihan. Command palette langsung menjalankan dengan satu klik; daftar bercentang mengubah centangnya.
- Di form dan wizard, klik field atau pilihan yang ingin diubah. Klik di luar dialog tidak menutupnya.
- **Klik kanan** pada kartu host, tab, atau baris SFTP membuka menu aksi. Bila ada item SFTP yang ditandai, menu menyebut jumlahnya (mis. `Delete 3 marked items`). Di pane terminal, klik kanan tetap diteruskan ke aplikasi di server.
- Tombol konfirmasi (`yes`, `trust & save`, …) baru bisa diklik sesaat setelah tampil, agar klik ganda tidak langsung menyetujui.

### Copy teks
- **Drag mouse** untuk memilih teks. Teks langsung disalin saat tombol dilepas.
- **Klik 2×** memilih satu kata (path, IP, dan `user@host` utuh). **Klik 3×** memilih satu baris.
- Bila aplikasi di server memakai mouse (vim `mouse=a`, htop, tmux), tahan **Shift** saat drag.
- Tanpa mouse: `^a [`, lalu `v` dan `y`.
- Clipboard diisi lewat OSC 52, plus `wl-copy` / `xclip` / `xsel` bila terpasang.
- Tempel dengan tombol paste terminalmu (mis. `Ctrl+Shift+V`).

### Mengetik
- **Ctrl+Backspace** menghapus satu kata, di shell server maupun di kolom isian shelm. **Alt+Backspace** dan `Ctrl+W` juga.
- Di shell server, ini butuh terminal dengan protokol keyboard kitty (kitty, foot, WezTerm, Ghostty, Alacritty). Terminal lain mengirim Ctrl+Backspace sama dengan Ctrl+H; pakai `Ctrl+W` di sana.
- Di kolom isian shelm, `Ctrl+←` / `Ctrl+→` lompat per kata.

### Sesi dipulihkan saat dibuka lagi
- Saat keluar (`^a q`), crash, terminal ditutup, atau koneksi putus, shelm menyimpan tab, split, isi layar, dan folder kerja tiap pane.
- Saat dibuka lagi, sesi itu **langsung dipulihkan**:
  - isi layar lama terlihat, dengan garis `── session restored · saved … ──`
  - tiap pane login ulang (sekali per host) dan membuka shell di folder terakhir
- Proses yang sedang berjalan (build, `htop`, `tail -f`) **tidak** berlanjut. Yang kembali adalah tampilan dan foldernya.
- Pane yang diakhiri dengan `exit`, atau yang ditutup dengan `^a x` / `^a &`, tidak dipulihkan.
- Dialog keluar `^a q`:
  - `y`: keluar, dan sesi dipulihkan nanti
  - `d` (*quit & discard*): keluar dan buang sesi; `b` tetap diterima sebagai alias lama
  - `n`: batal
- Folder kerja paling andal bila server meneruskan `LC_*` (bawaan sshd di Debian/Ubuntu) atau shell mengirim OSC 7 (misalnya fish). Bila tidak, shell dibuka di home.
- **Catatan keamanan:** isi layar disimpan tanpa enkripsi di `session.json`, dengan permission 0600. Bila layar berisi data sensitif, keluar dengan `d`.

Pane yang sesinya berakhir menampilkan pilihan: `r` sambung ulang, `x` tutup, `Esc` ke daftar host.

Bila **koneksi SSH putus**, pane tidak langsung berakhir. Muncul hitungan mundur sambung ulang: percobaan pertama setelah 5 detik, lalu 10, 20, 40, dan 60 detik (maksimal 5 kali). `Enter` mencoba sekarang, `Esc` membatalkan, `x` menutup pane. Pane lain yang memakai koneksi yang sama ikut tersambung lewat satu login. Scrollback terminal dan direktori SFTP dipulihkan. `exit` di shell tidak memicu sambung ulang.

## Login & keamanan
- Urutan login: **private key (keychain atau file) → password → keyboard-interactive**. Keyboard-interactive dipakai untuk server yang menolak password biasa (login lewat PAM) dan untuk 2FA: setiap pertanyaan server, termasuk kode verifikasi, muncul di dialog **Server login**. Hanya password yang bisa disimpan ke vault; kode 2FA selalu diketik. ssh-agent sistem tidak dipakai. Key dan user bisa diwariskan dari identitas, grup, atau `[defaults]`.
- **Login order** (form host atau grup, atau `auth = [...]` di `hosts.toml`): atur metode yang dicoba dan urutannya, misalnya `keyboard-interactive, password`. Nama yang dikenal: `publickey`, `password`, `keyboard-interactive` (singkatan `key` dan `kbd` juga diterima). Hanya metode yang disebut yang dicoba, jadi key tidak dipakai bila `publickey` tidak ada di daftar. Kosong = ikut grup, lalu `[defaults]`, lalu urutan bawaan di atas. Bila urutannya tidak didukung server, error menyebut metode yang diizinkan server dan urutan yang dipakai. `PreferredAuthentications` di ssh config ikut terbawa saat impor.
  ```toml
  [groups.mfa]
  name = "MFA"
  auth = ["keyboard-interactive", "password"]
  ```
- **Sertifikat SSH** (field **Certificate** di form host atau grup, atau `certificate = "~/.ssh/id_ed25519-cert.pub"`): login dengan key mencoba sertifikat dulu, lalu key biasa bila sertifikat ditolak. Bila tidak diisi, shelm mencari `<key>-cert.pub` di sebelah key file (seperti OpenSSH). `-` di form (atau `certificate = ""`) mematikannya. Key di keychain bisa membawa sertifikatnya sendiri: saat impor ssh config dengan "import key files to keychain", `CertificateFile` (atau `<key>-cert.pub`) ikut disimpan di `keys.toml`, jadi host tidak bergantung pada file di `~/.ssh`. Detail host menampilkan `· certificate` bila sertifikat akan dipakai.
- **Host key alias** (form host, atau `host_key_alias = "web-prod"`): nama yang dipakai di `known_hosts` menggantikan alamat dan port, seperti `HostKeyAlias` OpenSSH. Berguna bila beberapa alamat (IP, nama DNS, lewat tunnel) menuju server yang sama, atau alamat server berpindah: host key cukup dipercaya sekali. Dialog **Unknown host** menampilkan baris `Key alias`.
- **Keychain** (`m` → tab Keychain): `g` buat key ed25519, `i` impor key dari file, `c` salin public key. Di form, field **Key** diisi nama key keychain atau path file.
- Host baru menampilkan fingerprint lebih dulu: `y` untuk percaya dan menyimpan, `o` hanya untuk sekali ini, `n` untuk menolak. Bila host key **berubah**, koneksi ditolak (peringatan MITM).
- Password dan passphrase bisa disimpan ke **vault**. Centangnya ada di prompt (`Tab`), dan penyimpanan terjadi setelah login berhasil.
  - Master password diminta satu kali, hanya saat dibutuhkan.
  - Vault terkunci otomatis setelah 15 menit tidak dipakai.
  - **Master password tidak bisa dipulihkan bila lupa.**
  - Ganti master password dengan `P` di daftar host. Password lama selalu diminta, dan backup vault lama ikut dihapus.
- **Keyring sistem (opsional):** buka palette (`:`), ketik `keyring`, lalu pilih **Remember vault key in system keyring** (vault harus terbuka). Setelah itu vault dibuka otomatis dari GNOME Keyring atau KWallet saat shelm dibuka atau saat vault dibutuhkan, tanpa master password.
  - Yang disimpan adalah **kunci vault** hasil derivasi master password, bukan master password-nya. Format vault tidak berubah.
  - Selama aktif, siapa pun yang bisa membuka keyring desktopmu (atau program lain milik user yang sama saat keyring terbuka) bisa membuka vault. `L` tetap mengunci vault di memori, tetapi vault terbuka lagi dari keyring saat dibutuhkan.
  - Tanpa sesi D-Bus (mis. shelm dijalankan lewat SSH) atau bila keyring terkunci, shelm kembali meminta master password.
  - Setelah master password diketik atau diganti (`P`), kunci di keyring ikut diperbarui.
  - Matikan dengan **Remove vault key from system keyring** di palette: kuncinya dihapus dari keyring dan `vault_keyring` di `settings.toml` menjadi `false`.
- **Jump host:** isi field "Jump host" di host atau grup, atau pakai `ProxyJump` di ssh config.
- **Proxy command:** isi field "Proxy command" di host atau grup dengan perintah lokal yang menyambung ke server, misalnya `cloudflared access ssh --hostname %h` atau `nc -X 5 -x proxy:1080 %h %p`. `%h` = alamat, `%p` = port, `%r` = user. Tidak bisa digabung dengan jump host. Bisa diisi di langkah **Advanced** wizard host baru (`n`) atau lewat form edit (`e`); kosong = ikut grup, `-` = tanpa proxy. `ProxyCommand` di ssh config ikut terbawa saat impor.

## SFTP
`Tab` pindah panel · `Enter`/`⌫` masuk atau naik · `Space` tandai · `c` salin ke panel seberang · `r` rename · `m` mkdir · `D` hapus · `v` lihat isi file · `e` edit di `$EDITOR` · `p` chmod · `o` chown · `/` filter · `.` file tersembunyi · `C` batalkan transfer.

`p` menerima `644`, `-R 755` (masuk ke seluruh isi folder), atau `-R 755/644` (direktori 755, file 644). `o` mengganti pemilik: `www-data`, `www-data:www-data`, `:docker`, atau id numerik, dengan `-R` untuk seluruh isi folder. Mode rekursif melewati symlink.

**Mouse:** klik memilih baris (dan memindah panel aktif), double click membuka folder atau melihat file, roda menggulung panel di bawah kursor (atau viewer yang terbuka), dan drag baris ke panel seberang menyalin item yang ditandai atau baris itu. File atau folder yang di-drop dari file manager ke jendela terminal diunggah ke folder panel remote, dengan konfirmasi timpa seperti `c`. Fitur drop butuh terminal yang menempelkan path saat di-drop (kitty, WezTerm, GNOME Terminal, Konsole).

Transfer menyalin hingga 4 file bersamaan. Bila nama file sudah ada di tujuan, pilih `o` (*overwrite*) untuk menimpa atau `r` (*resume*) untuk melanjutkan transfer yang sempat terputus atau dibatalkan.

**Verifikasi setelah resume.** Resume hanya menambahkan bagian yang kurang, jadi bagian yang sudah ada di tujuan tidak pernah diperiksa. Karena itu, setiap file yang dilanjutkan, atau dilewati karena ukurannya sudah sama, dicek dengan SHA-256 di kedua sisi.
- Di server, hash dihitung dengan `sha256sum` (atau `shasum`, atau `openssl`), jadi isi file tidak perlu diunduh. Akun SFTP-only yang tidak bisa menjalankan perintah membuat shelm membaca ulang file lewat SFTP; ini lebih lambat untuk file besar.
- Selama verifikasi, baris transfer menampilkan `verifying` dengan persentase. `C` membatalkannya.
- Hasilnya:
  - `✔ done · … · N resumed files verified`: semua cocok;
  - `⚠ N resumed files not verified · <alasan>` (kuning): verifikasi dibatalkan atau file tidak bisa dibaca. **Ini bukan tanda berhasil**; isi file belum dipastikan;
  - `✖ checksum mismatch: <file>`: isi file tujuan berbeda dari sumber. File itu dibiarkan apa adanya, dan `T` menyalinnya ulang dari awal (timpa penuh, tanpa resume).
- Transfer biasa (`o` atau file baru) tidak diverifikasi.

`v` membuka viewer read-only. File sampai 10 MB dimuat penuh; file yang lebih besar (sampai 2 GB) dibaca sedikit demi sedikit, dengan jumlah baris bertambah (`+`) selama indeks dibangun dan pencarian berjalan di latar. `w` menyalakan/mematikan word wrap untuk file teks. File biner tampil sebagai hex dump. Di dalam viewer: `hjkl`/panah untuk scroll dan geser, `Space`/`b` per halaman, `g`/`G` awal/akhir, `/` cari lalu `n`/`N`, dan `q` untuk menutup. Kolom waktu memakai zona waktu lokal.

`e` membuka file di editor kamu (`$VISUAL`/`$EDITOR`, default `vi`). Setelah editor ditutup, file remote diunggah kembali. Bila file di server berubah sementara kamu mengedit, shelm bertanya dulu, dan salinan lokal tidak pernah dibuang tanpa pemberitahuan.

## Port forwarding
Jenis **L** (lokal ke server), **R** (server ke lokal), dan **D** (proxy SOCKS5 dan SOCKS4/4a). `Enter` start/stop, `a` auto-start saat shelm dibuka. Beberapa rule auto-start ke host yang sama memakai satu koneksi, jadi host key dan password cukup ditanya sekali. Bila login itu dibatalkan, rule lain untuk host itu ditandai gagal dan bisa dimulai manual. Forward aktif ditampilkan sebagai `⇄ N forwards` di tab bar.

- **Unix socket:** Bind atau Target L/R boleh berupa path socket, misalnya L dengan Bind `/tmp/docker.sock` dan Target `/var/run/docker.sock`, lalu `DOCKER_HOST=unix:///tmp/docker.sock docker ps` di komputer ini. Socket lokal dibuat dengan permission 0600 dan dihapus saat forward berhenti. Server perlu `AllowStreamLocalForwarding yes` (default OpenSSH).
- **SOCKS dengan login:** isi **SOCKS user** dan **SOCKS pass** di form rule D. Password disimpan di vault. Klien (browser, `curl --socks5 user:pass@…`) wajib login. SOCKS4 tidak punya password, jadi ditolak untuk rule dengan login. Rule D tanpa user yang dibuka di alamat selain `127.0.0.1` memunculkan peringatan.
- **Kecepatan:** selama ada trafik, kolom STATUS menampilkan kecepatan live (`1 conn ↓1.8M/s ↑40K/s`). Baris detail rule terpilih menampilkan total byte dan kecepatan saat ini (`Transferred ↓ 8.1 MB ↑ 0 B · now ↓ 1.8 MB/s ↑ 0 B/s`).
- **Koneksi putus:** forward disambung ulang otomatis di background (`↻ retry Ns`), dengan satu login per host. Bila butuh input (password tidak tersimpan, passphrase, atau vault terkunci), rule berhenti dengan status `manual login required`. Tekan `Enter` untuk start lagi. `Enter` pada rule yang sedang menunggu akan menghentikannya.

## Snippet
`Enter` jalankan di pane · `p` tempel · `a` semua pane · `m` banyak host (paralel, maksimal `snippet_parallel` host bersamaan, default 8; host PROD meminta konfirmasi) · `R` di tab hasil untuk menjalankan ulang yang gagal · `s` di tab hasil untuk menyimpan output semua host ke `~/.local/state/shelm/snippet-runs/`.

**Perintah berisiko.** Snippet yang berisi perintah seperti `rm -rf`, `dd`, `mkfs`, `reboot`, `shutdown`, `DROP TABLE`, atau fork bomb meminta konfirmasi sebelum dijalankan (`Enter`, `a`, atau `m`). Contoh: `Risky command: rm -rf. Run anyway?`. Hanya `y` yang menjalankan; `Enter` atau tombol lain membatalkan, agar kebiasaan menekan Enter tidak menjalankannya. Tempel (`p`) tidak ditanya karena belum menjalankan apa-apa. Pencocokan memakai kata utuh tanpa beda huruf besar, jadi `add` tidak dianggap `dd`. Ganti daftarnya dengan `risky_commands = ["rm -rf", "terraform destroy"]` di `settings.toml`; daftar sendiri menggantikan daftar bawaan, dan `[]` mematikan pemeriksaan.

**Folder:** isi field **Folder** di form snippet (mis. `docker` atau `db/backup`), atau `folder = "docker"` di `snippets.toml`. Panel mengelompokkan snippet per folder; `Enter`/`Space` di header folder melipat atau membukanya (`h`/`l` juga bisa), dan status lipat diingat. Saat mencari, semua folder terbuka dan nama folder ikut dicari.

**Variabel:** tulis `{{nama}}` atau `{{nama:default}}` di script, misalnya `du -sh {{dir:/var/log}}`. Saat dijalankan, shelm meminta nilainya lebih dulu, dengan pratinjau perintah hasilnya. Nilai terakhir diingat per snippet, dan field kosong ditolak. Template seperti `{{.Names}}` (docker) bukan variabel dan dibiarkan apa adanya.

## Contoh `hosts.toml`
```toml
[defaults]
user = "deploy"

[groups.production]
name = "Production"
jump = "bastion"
color = "red"         # aksen merah di kartu, tab, dan pane; dianggap production

[hosts.bastion]
name = "Bastion"
address = "bastion.example.com"
group = "production"
jump = ""             # bastion tidak lewat dirinya sendiri (di form: "-")

[hosts.web-prod]
name = "Web Prod"
address = "10.0.1.10"
group = "production"
startup = "cd /var/www/app"
log = true            # rekam setiap sesi ke ~/.local/state/shelm/logs/web-prod/
```
