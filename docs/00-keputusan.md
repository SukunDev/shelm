# Log Keputusan (ADR ringkas)

| # | Tanggal | Keputusan | Alasan |
|---|---|---|---|
| 1 | 2026-12-15 | Bentuk produk: **TUI Rust** untuk manajemen VPS, fitur setara Termius (termasuk fitur Pro) | Fitur Termius yang dikunci subscription tidak bisa diakses |
| 2 | 2026-12-15 | Arsitektur: **native SSH (`russh`) + terminal emulator embedded** di dalam TUI (pendekatan A) | Agar tab, split view, broadcast input, session logs, dan status sesi bisa berjalan di dalam aplikasi |
| 3 | 2026-12-15 | Scope MVP: host manager + SSH, **multi-tab + split view, SFTP browser, port forwarding, snippets + multi-host** | Semua dianggap kebutuhan harian; dikerjakan bertahap per milestone |
| 4 | 2026-12-15 | Emulator terminal: **`alacritty_terminal`** di balik trait `TerminalBackend` (bisa diganti `vt100` bila perlu). Divalidasi lewat spike di milestone pertama | Kompatibilitas tinggi (true color, mouse, alt screen, scrollback) untuk vim/htop/tmux; dipakai di produk nyata (Alacritty, Zed). `vt100` lebih cepat diintegrasikan tapi lebih terbatas |
| 5 | 2026-12-15 | Keybinding: **prefix ala tmux** (default `Ctrl+a`, bisa dikonfigurasi) | Tidak bentrok dengan shell/aplikasi remote; familiar |
| 6 | 2026-12-15 | Penyimpanan **hibrida**: config non-rahasia (host, group, tag, snippet, rule forwarding) di **TOML** yang bisa diedit tangan; rahasia (password, passphrase, private key yang diimpor) di **vault terenkripsi** terpisah (argon2id + XChaCha20-Poly1305, master password). Config hanya merujuk rahasia lewat ID | Config tetap mudah dibaca/di-diff/di-git; rahasia tetap aman |
| 7 | 2026-12-15 | **Sync tidak masuk MVP**. Format file dirancang ramah sync (file terpisah, ID stabil, tanpa state volatil di file config) | Fokus ke fitur harian dulu |
| 8 | 2026-12-15 | Auth SSH wajib di MVP: **password, private key file (+passphrase), ssh-agent, jump host (ProxyJump, multi-hop)** | Sesuai pemakaian VPS saat ini |
| 9 | 2026-12-15 | Roadmap: **M0 spike → M1 host manager → M2 multi-sesi → M3 SFTP → M4 port forwarding → M5 snippets** | Disetujui user |
| 10 | 2026-12-15 | Platform: **Linux dulu, Windows menyusul**. Hindari dependency khusus Unix di core (pakai `crossterm`, `directories`, abstraksi path/agent) | Windows sudah direncanakan, jadi jangan dikunci sejak awal |
| 11 | 2026-12-15 | Layar awal: **langsung ke daftar host** | Disetujui user |
| 12 | 2026-12-15 | Nama project: **`shelm`** (shell + helm/kemudi). Binary `shelm`, crate `shelm` | Pendek (5 huruf), tersedia di crates.io/npm/PyPI, tidak bentrok dengan command sistem. Ada beberapa repo GitHub kecil bernama sama (Elm tool, plugin sbt-Helm) — tidak signifikan, tapi perlu diferensiasi di deskripsi (mis. "shelm — SSH workspace for your terminal") |
| 13 | 2026-12-15 | Hasil spike M0: **GO sementara** untuk `alacritty_terminal`. 34 unit test dan 11 skenario E2E lulus, CPU idle 0%. Final setelah uji manual (htop/tmux/less/truecolor/emoji). Detail: [`03-m0-spike.md`](03-m0-spike.md) | Integrasi lebih mulus dari perkiraan; fallback vt100 tidak diperlukan |
| 14 | 2026-12-15 | **Tanpa argumen CLI**: binary `shelm` langsung membuka host manager ala Termius. Prompt koneksi (fingerprint, password, passphrase) di dalam TUI; tab dasar dari M2 ikut dikerjakan. Detail: [`04-host-manager.md`](04-host-manager.md) | Permintaan user: tidak suka memakai argumen |
| 15 | 2026-12-15 | **Kerjakan berurutan sesuai roadmap.** Sisa M0 (uji manual) dan sisa M1 diselesaikan dulu sebelum M2. Tab dasar yang sudah dikerjakan lebih awal tetap dipakai, tidak dibongkar | Permintaan user: urut sesuai plan |
| 16 | 2026-12-15 | Vault: **nama entri (index) disimpan tanpa enkripsi** di header (diautentikasi sebagai AAD), isi tetap terenkripsi. Password ditawarkan untuk disimpan **setelah login berhasil**; vault dibuat saat pertama kali menyimpan | Agar shelm tahu ada rahasia tersimpan tanpa meminta master password (unlock malas). Yang bocor hanya "host X punya password tersimpan" |
| 17 | 2026-12-15 | Identitas: password disimpan per **identitas** bila user host berasal dari identitas, selain itu per host. Urutan resolusi: host → identitas host → grup → identitas grup → … → defaults → identitas defaults | Satu password untuk banyak server yang memakai akun yang sama |
| 18 | 2026-12-15 | Penyimpanan TOML memakai **merge rekursif `toml_edit`**: field yang tidak berubah tetap memakai teks asli + komentarnya | Spec §1.1: komentar buatan user tidak boleh hilang |
| 19 | 2026-12-15 | **M1 selesai.** Lanjut M2 setelah uji manual M0. Detail: [`05-m1-vault-identitas.md`](05-m1-vault-identitas.md) | Sesuai urutan roadmap (#15) |
| 20 | 2026-12-15 | Split pane **memakai koneksi SSH bersama** (channel shell baru, tanpa login ulang); `v` dari daftar host membuka split dengan koneksi baru | Cepat seperti tmux, tetap bisa mencampur host dalam satu tab |
| 21 | 2026-12-15 | Keybinding M2: panah/hjkl setelah prefix = **pindah pane** (bukan tab); `^a x` tutup pane, `^a &` tutup tab | Konsisten dengan tmux; `n`/`p` tetap untuk tab |
| 22 | 2026-12-15 | Clipboard lewat **OSC 52** (copy mode + teruskan dari remote). `ClipboardLoad` dari remote ditolak | Bekerja di dalam SSH/tmux; remote tidak boleh membaca clipboard user |
| 23 | 2026-12-15 | **M2 selesai.** Auto-reconnect, seleksi mouse, resize pane ditunda. Detail: [`06-m2-multi-sesi.md`](06-m2-multi-sesi.md) | Sesuai urutan roadmap |
| 24 | 2026-12-15 | SFTP sebagai **jenis pane**: `s` di daftar host (tab baru) atau `^a s` di samping terminal (koneksi bersama). Tata letak dua panel ala Midnight Commander, `c` menyalin ke panel seberang | Menyatu dengan split/zoom M2; tidak perlu login ulang |
| 25 | 2026-12-15 | **M3 selesai.** Transfer paralel per file, resume, edit langsung, chmod ditunda. Detail: [`07-m3-sftp.md`](07-m3-sftp.md) | Sesuai urutan roadmap |
| 26 | 2026-12-15 | Port forward **memakai koneksi bersama** (pane/forward lain ke host yang sama) atau koneksi background tanpa terminal; SOCKS5 diimplementasi sendiri; R memakai registry port→target di `Connection` | Tidak ada login ganda; forward tetap hidup walau pane ditutup |
| 27 | 2026-12-15 | **M4 selesai.** Auto-reconnect forward, kecepatan live, SOCKS auth ditunda. Detail: [`08-m4-port-forwarding.md`](08-m4-port-forwarding.md) | Sesuai urutan roadmap |
| 28 | 2026-12-15 | Snippet multi-host lewat **exec channel paralel (maks 8)** dengan tab hasil per host; host bertag/grup "prod" butuh konfirmasi ekstra | Aman & cepat untuk banyak VPS |
| 29 | 2026-12-15 | **M5 selesai — MVP selesai.** Uji manual oleh user di akhir dengan [`11-checklist-uji-manual.md`](11-checklist-uji-manual.md); panduan di [`10-panduan-pengguna.md`](10-panduan-pengguna.md) | Permintaan user: uji di akhir sambil mengumpulkan perbaikan |
| 30 | 2026-12-15 | **Isolasi dari SSH lokal** (menggantikan sebagian #8 & #14): `~/.ssh/config` hanya lewat impor eksplisit, `~/.ssh/known_hosts` tidak dibaca, **ssh-agent tidak dipakai**, private key disimpan di **keychain** (vault) dengan rujukan `key = "vault:<id>"`. Detail: [`12-isolasi-ssh.md`](12-isolasi-ssh.md) | Permintaan user: seperti Termius, tidak bercampur dengan SSH lokal |
| 31 | 2026-12-15 | **Wizard 5 langkah** untuk host baru (Server → Login → Organisasi → Lanjutan → Ringkasan) dengan penjelasan per langkah; form lengkap tetap untuk edit. User boleh kosong agar pewarisan grup/identitas tetap bekerja. Detail: [`13-wizard-host.md`](13-wizard-host.md) | Permintaan user: pembuatan host lebih sederhana dan jelas |
| 32 | 2026-12-15 | **Seleksi mouse ala Termius** di pane terminal: drag memilih dan langsung menyalin, klik 2× kata, klik 3× baris. Bila aplikasi remote memakai mouse (vim `mouse=a`, htop, tmux), klik diteruskan ke server dan `Shift+drag` tetap menyeleksi. Salin lewat OSC 52 **dan** `wl-copy`/`xclip`/`xsel` bila ada | Laporan user: tidak bisa copy di dalam VPS, karena shelm menangkap mouse sehingga seleksi bawaan terminal mati |

## Konsekuensi keputusan #2
- Butuh terminal emulator di dalam aplikasi (parser VT + grid + scrollback) yang dirender ke buffer ratatui.
- Butuh **leader/prefix key** (seperti `Ctrl+b` di tmux) supaya tombol bisa dibedakan antara "untuk aplikasi" dan "untuk shell remote".
- Fitur yang biasanya gratis dari OpenSSH (parsing `~/.ssh/config`, ssh-agent, ProxyJump, known_hosts) harus diimplementasi ulang.
- Runtime async: `tokio` (dibutuhkan `russh`).
