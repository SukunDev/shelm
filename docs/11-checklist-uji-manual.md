# Checklist Uji Manual (MVP)

> Untuk diisi user saat menguji di VPS sungguhan. Semua yang di bawah ini sudah lulus pengujian otomatis terhadap container Docker lokal. Yang belum bisa diuji otomatis adalah **tampilan**, **rasa**, dan **kondisi jaringan nyata**.
>
> Tandai `[x]` bila oke. Tulis temuan di bagian paling bawah.

## Persiapan
- [ ] `cargo install --path .` berhasil, lalu `shelm` terbuka
- [ ] Daftar host kosong di awal (`~/.ssh/config` **tidak** dibaca otomatis)
- [ ] `I`: dialog impor menampilkan 8 host server dan menyembunyikan remote Git. Impor berhasil, dan key ikut masuk keychain bila vault terbuka
- [ ] Setelah impor, connect ke VPS tetap berhasil walau `~/.ssh/config` di-rename sementara

## Terminal (M0)
- [ ] `htop`: tombol F, klik header kolom dengan mouse
- [ ] `vim`: insert, panah, `:set mouse=a` klik, `:set termguicolors` dengan colorscheme
- [ ] `tmux` di server: split, status bar, mouse. Di tmux, prefix shelm `^a` bisa bentrok bila prefix tmux juga `C-a`
- [ ] `less` / `man`: scroll dengan roda mouse
- [ ] Gradien true color: `awk 'BEGIN{for(i=0;i<77;i++){printf "\033[48;2;%d;%d;%dm \033[0m",255-i*3,i*3,128};print ""}'`
- [ ] Emoji dan teks CJK sejajar: `printf '你好|\n👍🏽|\n🇮🇩|\n'`
- [ ] Resize jendela terminal saat vim atau htop berjalan
- [ ] Latensi mengetik terasa normal di VPS jauh
- [ ] `Ctrl+Backspace` menghapus satu kata di shell server dan di kolom isian shelm
- [ ] Output deras (`cat` file besar / `yes | head -1000000`) tidak membuat UI macet, dan `Ctrl+C` cepat

## Layar host (M14)
- [ ] Grid kartu enak dilihat di ukuran terminalmu (lebar dan sempit). Warna kartu terpilih jelas
- [ ] `h j k l` / panah terasa wajar saat pindah antar-kartu dan antar-grup
- [ ] `[` `]` filter grup/tag, dan `o` urut terakhir dipakai
- [ ] Klik kartu memilih, klik 2× connect
- [ ] Kartu menampilkan OS dan "N lalu" setelah connect
- [ ] Buka sesi ke VPS lalu kembali ke daftar host (`^a w`): kartu menampilkan `CPU …% · RAM …%`, detail bertanda `live`; jalankan beban (mis. `apt upgrade`) dan lihat angkanya naik (M20)

## Host manager & keamanan (M1)
- [ ] Wizard host baru (`n`): penjelasan tiap langkah mudah dipahami, dan "Buat key baru" + `p` + `c` langsung bisa login
- [ ] Wizard langkah Advanced: field "Proxy command" (mis. `cloudflared access ssh --hostname %h`) langsung bisa connect; terminal ±30 baris masih menampilkan semua field
- [ ] Setelah connect, panel Detail menampilkan bagian **Server** (OS, CPU, RAM, Disk) yang cocok dengan VPS, dan tetap tampil setelah shelm dibuka ulang
- [ ] Edit dan hapus host
- [ ] Grup dan identitas (`m`, `i`): host mewarisi user dan key
- [ ] Prompt fingerprint muncul sekali, lalu tidak lagi
- [ ] Login dengan password, lalu simpan ke vault, lalu connect ulang tanpa ditanya password
- [ ] Server 2FA (Google Authenticator / Duo lewat PAM): dialog **Server login** menanyakan kode, kode tidak ditawarkan untuk disimpan, dan login berhasil (M26)
- [ ] Login order (M41): server sungguhan dengan `auth = ["keyboard-interactive", "password"]` dan 2FA tetap bisa masuk; host ber-key dengan `auth = ["password"]` tidak memakai key
- [ ] Sertifikat SSH (M42) dari CA sungguhan (mis. Vault/step-ca/Teleport) dengan key file dan dengan key keychain; `HostKeyAlias` untuk server yang dicapai lewat beberapa alamat
- [ ] Server dengan `PasswordAuthentication no` (hanya PAM): login lewat dialog **Server login**, simpan ke vault, connect ulang tanpa ditanya (M26)
- [ ] Vault: `L` mengunci, connect ulang meminta master password
- [ ] Keyring sistem (M43): aktifkan di desktop GNOME dan KDE Plasma (KWallet), buka ulang shelm tanpa master password, lalu Forget; item `shelm vault key` terlihat lalu hilang di Seahorse / KWalletManager
- [ ] Resume SFTP (M44) ke VPS sungguhan: putuskan koneksi di tengah upload besar, lanjutkan dengan `r`, lalu baris transfer menampilkan `resumed file verified`; ulangi ke server SFTP-only (mis. penyedia hosting)
- [ ] Session log (M45): `^a g`, tutup shelm, buka lagi; file log kedua berisi `# continued from:` dan file pertama tidak berubah
- [ ] Riwayat koneksi (M46): `H` di terminal 80 kolom menampilkan status lengkap; connect ke VPS, putuskan Wi-Fi, lalu status `disconnected`
- [ ] Riwayat monitoring (M47): biarkan VPS tersambung beberapa jam, tutup shelm, buka lagi tanpa connect; baris `24h` tetap terisi. Baris `Net` saat mengunduh file besar di server
- [ ] Snippet berisiko (M48): snippet `sudo reboot` di VPS uji meminta konfirmasi; Enter membatalkan dengan flash, `y` menjalankan
- [ ] Theme (M50): `light` di terminal berlatar putih (GNOME Terminal light, Konsole light) semua teks terbaca; `high-contrast` di latar gelap; `accent = "#ff8800"` di kitty/WezTerm
- [ ] Vault: `P` ganti master password. Password lama yang salah ditolak; setelah berhasil, password lama tidak bisa membuka vault dan host tetap connect tanpa prompt
- [ ] Keychain: buat key ed25519 (`g`), salin public key (`c`), pasang ke `authorized_keys` VPS, lalu login dengan key itu
- [ ] Keychain: impor key ber-passphrase (`i`), lalu login tanpa ditanya passphrase lagi
- [ ] Komentar di `hosts.toml` tetap ada setelah mengedit dari aplikasi

## Multi-sesi (M2)
- [ ] Workspace (M57): `^a N` membuat, `^a (` `^a )` berpindah, nomor tab dihitung per workspace, dan semuanya kembali setelah shelm dibuka lagi
- [ ] Dialog `^a W` (M58): simpan, tutup, dan buka lagi satu workspace; statusnya benar saat koneksi putus
- [ ] Panel samping (M59–M60): klik workspace dan host, `^a B`, dan ubah ukuran jendela; vim/htop menyesuaikan ukuran di tiap bentuk
- [ ] Jump host / ProxyJump ke server di jaringan privat
- [ ] Split `^a v` (kiri-kanan) dan `^a -` (atas-bawah), pindah pane, zoom, tutup pane
- [ ] Broadcast `^a b` ke beberapa server
- [ ] Drag mouse di shell: teks masuk clipboard. Klik 2× kata, klik 3× baris
- [ ] Di vim `mouse=a` atau htop: `Shift+drag` tetap bisa copy
- [ ] Copy mode `^a [`, lalu `y`: teks masuk ke clipboard komputer
- [ ] Copy dari vim atau tmux di server (OSC 52) masuk ke clipboard komputer
- [ ] Klik mouse untuk memindah fokus pane
- [ ] Klik tab, klik tengah untuk menutup tab, roda di tab bar, klik badge vault, dan klik petunjuk di status bar (M53)
- [ ] Klik di dialog: pilih dan klik 2× di daftar, field form, pilihan wizard, tombol yes / cancel, dan roda di daftar panjang (M54)
- [ ] Klik kanan di kartu host, tab, dan baris SFTP (dengan dan tanpa item bertanda). Pastikan terminalmu tidak memakai klik kanan untuk menunya sendiri (M55)
- [ ] Sorotan hover jelas dan teksnya terbaca di theme `default`, `light`, dan `high-contrast` (M56)
- [ ] Resize pane (M6): `^a H` lalu `H H` tanpa prefix, `^a Shift+panah`, `^a =`, dan drag garis pemisah. vim/htop di pane ikut menyesuaikan ukuran
- [ ] Koneksi putus (matikan wifi sebentar): muncul kotak hitungan mundur, lalu tersambung lagi sendiri dan scrollback masih ada (M7)
- [ ] Saat kotak hitungan mundur tampil: `Enter` mencoba sekarang, `Esc` membatalkan, lalu `r` untuk sambung ulang manual
- [ ] Split dua pane + SFTP ke host yang sama, lalu koneksi putus: hanya sekali login ulang, dan panel SFTP kembali ke direktori yang sama
- [ ] `exit` di shell tidak memunculkan kotak sambung ulang
- [ ] Di daftar host, `Shift+Enter` (kitty, WezTerm, foot, Ghostty) dan `Alt+Enter` (GNOME Terminal, di dalam tmux) membuka host sebagai split di tab terakhir (M24)

## Session log (M17)
- [ ] `^a g` di pane: muncul ` REC `, lalu `ls --color`, `apt`/`curl` dengan progress, dan buka-tutup vim. File di `~/.local/state/shelm/logs/<host>/` bersih dari kode warna dan berisi `── full-screen app ──`
- [ ] Host dengan `log = true`: terekam otomatis sejak connect, dan berlanjut di file yang sama setelah koneksi putus lalu tersambung lagi

## Update (M22)
- [ ] (`apt`, `dnf`, dan `zypper` sudah diuji otomatis di container, lihat `29-m22-update.md`; tersisa: tab kembali setelah restart) Setelah rilis baru terbit, buka shelm versi sebelumnya: muncul `↑ update …`; `U` `Enter` memasang lewat package manager distromu (password sudo diminta di terminal), lalu `Enter` restart dan tab kembali
- [ ] Instalasi tar.gz di `~/.local/bin`: update mengganti binary tanpa sudo
- [ ] `a` mematikan cek otomatis; tidak ada lagi badge saat dibuka

## Workspace (M21)
- [ ] Buka tab dan split ke beberapa VPS (termasuk SFTP), `^a W` `n` simpan; tutup semua tab, lalu `w` `Enter`: susunan kembali dengan sekali login per VPS
- [ ] Buka workspace saat VPS-nya sudah tersambung: tidak ada login baru
- [ ] Pane SFTP di workspace kembali ke folder lokal dan remote yang sama saat dibuka lagi (M23)

## Snapshot sesi (M11)
- [ ] Buka 2 tab + split, `cd` ke folder berbeda, lalu `^a q` `y`. Saat shelm dibuka lagi, tab, split, isi layar, dan folder kembali dengan sekali login per VPS
- [ ] Tutup jendela terminal paksa (atau `kill -9`), lalu buka shelm: sesi terakhir dipulihkan
- [ ] Pane yang diakhiri dengan `exit` tidak ikut dipulihkan
- [ ] `^a q` lalu `d` (alias lama `b`): shelm dibuka lagi di daftar host tanpa pemulihan

## SFTP (M3)
- [ ] Upload dan download file besar lewat internet: kecepatan wajar, progress bergerak
- [ ] Upload folder berisi banyak file kecil
- [ ] Rename, mkdir, hapus, dan konfirmasi timpa
- [ ] Folder berisi banyak file: baris transfer menampilkan `nama +3` (paralel) (M9)
- [ ] Batalkan download besar (`C`), lalu `c` → `r` (alias lama `l`): transfer melanjutkan, file utuh (M9)
- [ ] `p` → `600` pada file remote, lalu `ls -l` di server (M9)
- [ ] `p` → `-R 755/644` pada folder web di VPS sungguhan, lalu `o` → `-R www-data:www-data` sebagai root: `ls -lR` sesuai (M30)
- [ ] `e` pada file konfigurasi remote, edit di editor favorit, lalu simpan: isi di server berubah (M10)
- [ ] Edit sambil file diubah dari pane terminal: dialog konflik muncul (M10)
- [ ] `^a s` di samping terminal
- [ ] `v` pada log besar di server: scroll, `/` cari, `n` berikutnya; `v` pada file biner menampilkan hex; waktu di kolom sesuai jam lokal (M18)

## Port forwarding (M4)
- [ ] L: akses database atau panel admin di server lewat `localhost`
- [ ] D: browser diarahkan ke SOCKS5 `127.0.0.1:PORT` dan bisa membuka web
- [ ] R: dev server lokal diakses dari server
- [ ] Auto-start berjalan saat shelm dibuka
- [ ] D dengan user/password (M8): browser atau `curl --socks5 user:pass@127.0.0.1:PORT` berhasil, password salah ditolak
- [ ] Koneksi putus (matikan wifi sebentar): forward menampilkan `↻`, lalu aktif lagi sendiri (M8)
- [ ] Host dengan password yang tidak disimpan: setelah putus, rule menjadi "perlu login manual", dan `Enter` meminta password
- [ ] Unduh file besar lewat forward: kolom STATUS menampilkan `↓…M/s` selama unduhan, lalu kembali ke total byte setelah selesai (M15)

## Warna host (M25)
- [ ] Grup `color = "red"`: kartu, strip tab, dan pemisah split merah. Di terminal 16 warna (mis. `TERM=xterm` tanpa true color) warnanya tetap terbaca
- [ ] `#rrggbb` di terminal true color tampil sesuai; edit warna lewat `e` langsung terlihat di tab yang sudah terbuka

## Tombol (M27)
- [ ] `prefix = "C-b"` di dalam tmux di server: `^b` ke shelm, `^b ^b` meneruskan `Ctrl+b` ke tmux
- [ ] Ubah beberapa tombol daftar host; `?` dan status bar menampilkan tombol baru, dan `shelm keys` cocok dengan bawaan

## Command palette (M28)
- [ ] `^a :` di sesi dan `:` di daftar host: aksi yang tampil masuk akal untuk tempatnya, tombol di kanan sesuai, dan pencarian menemukan yang dimaksud dalam 2–3 huruf

## Snippets (M5)
- [ ] Buat snippet, lalu jalankan di pane, tempel, dan jalankan di semua pane
- [ ] Jalankan di banyak VPS sekaligus. Hasil per host dan exit code benar
- [ ] Host bertag prod meminta konfirmasi
- [ ] Host dengan `color = "red"` (tanpa tag prod) juga mendapat badge PROD dan konfirmasi (M25)
- [ ] Jalankan snippet di beberapa VPS, lalu `s` di tab hasil: file di `~/.local/state/shelm/snippet-runs/` berisi output semua host dan exit code-nya (M19)
- [ ] Snippet dengan `{{dir:/var/log}}`: form isian muncul, nilai diingat saat dijalankan lagi, dan `docker ps --format '{{.Names}}'` jalan tanpa form (M16)
- [ ] `snippet_parallel = 2` di `~/.config/shelm/settings.toml`, lalu snippet `sleep 5; hostname` ke 4 host: host selesai dua-dua (M24)

---

## Temuan / permintaan perbaikan
> Tulis di sini: apa yang terjadi, apa yang diharapkan, dan langkah untuk mereproduksi.

1.
2.
3.

## Ide tambahan
1.
2.
