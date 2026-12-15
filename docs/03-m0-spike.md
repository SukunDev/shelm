# M0 Spike — Laporan

> Tanggal: 2026-12-15 · Status: **GO (sementara)**. Pengujian otomatis lulus, matriks aplikasi interaktif masih menunggu uji manual.

## Tujuan
Membuktikan arsitektur A layak dipakai: native SSH (`russh`), terminal emulator embedded (`alacritty_terminal`), dan TUI (`ratatui`) bisa menjalankan sesi interaktif nyata.

## Yang dibangun

| Crate | Isi |
|---|---|
| `shelm-core` | `HostTarget` (stub, parsing `user@host`) |
| `shelm-ssh` | koneksi, verifikasi host key terhadap `~/.ssh/known_hosts` (prompt bila belum dikenal, tolak bila key berubah), auth key file (+passphrase) → ssh-agent → password, channel shell + PTY |
| `shelm-term` | trait `TerminalBackend`, `AlacrittyBackend`, renderer grid ke `ratatui::Buffer`, palet xterm-256, encoder input (keyboard, paste, mouse, focus) |
| `shelm-tui` | session task (SSH ↔ emulator), UI loop dengan frame cap ~60 fps, prefix key `Ctrl+a`, status line |
| `shelm-spike` | binary: `shelm-spike user@host [-p PORT] [-i KEY]` |

Versi yang dipin: `russh =0.66.1`, `alacritty_terminal =0.26.0`, `ratatui 0.30.2`, `crossterm 0.29`, `tokio 1.54`.

## Hasil pengujian

### Unit test: 34 lulus
- **Encoder input (15 test):** karakter UTF-8, Ctrl/Alt, panah normal dan APP_CURSOR, modifier `ESC[1;5A`, F1–F12, Delete/PgUp, bracketed paste (termasuk upaya injeksi `ESC[201~`), mouse SGR/X10/clamp kolom, posisi relatif pane, wheel ke scrollback atau ke panah (alt screen).
- **Emulator (8 test):** jawaban DSR `ESC[6n`, DA, query warna OSC 11, `CSI 18t`; pelacakan mode; title; scrollback; resize.
- **Renderer (6 test):** truecolor, 256 warna, warna ANSI mengikuti tema host, atribut, wide char (`你` menempati 2 sel), combining mark, kursor tersembunyi, area dengan offset.
- **Prefix (3 test)**, palet (1), core (1).

### End-to-end otomatis: 11/11 lulus
Dijalankan lewat driver Python di dalam pty melawan container `linuxserver/openssh-server`:

| Skenario | Hasil |
|---|---|
| Prompt host key belum dikenal | ✅ |
| Shell siap, perintah dan aritmetika bash | ✅ |
| Ukuran PTY sesuai layar dikurangi status line (29×100) | ✅ |
| Resize (SIGWINCH) diteruskan ke server (39×120) | ✅ |
| `Ctrl+a Ctrl+a` mengirim `^A` literal (bash: lompat ke awal baris) | ✅ |
| vim: insert, ESC, panah kiri (mode app cursor), `:wq` | ✅ |
| Bracketed paste multi-baris tidak tereksekusi otomatis | ✅ |
| `Ctrl+C` di tengah `cat` 100 MB memulihkan prompt (~0,6 dtk) | ✅ |
| `Ctrl+a q` keluar dalam 8 ms dengan exit code 0 | ✅ |
| Alt screen dan mouse capture dipulihkan saat keluar | ✅ |

### Performa (lokal, Docker)

| Metrik | Hasil |
|---|---|
| CPU saat idle | **0,0%** |
| `cat` 100 MB sampai selesai | 2,2 dtk (~45 MB/s). Sebagai pembanding, `ssh` OpenSSH ke `/dev/null` tanpa emulasi terminal: 0,44 dtk |
| Byte yang ditulis ke host terminal selama `cat` 100 MB | 0,5 MB. Frame cap dan dirty-coalescing bekerja: layar tidak dibanjiri |

## Belum diverifikasi (perlu uji manual oleh user)
Bagian ini butuh mata manusia atau aplikasi interaktif yang tidak bisa dinilai dari stream byte:
- [ ] htop: tombol F, klik header kolom dengan mouse
- [ ] tmux: split, status bar, mode mouse, synchronized update
- [ ] less/man: scroll dengan roda mouse (ALTERNATE_SCROLL)
- [ ] vim: `:set termguicolors` dengan colorscheme truecolor, `:set mouse=a`
- [ ] Gradien truecolor dan alignment emoji (`👍🏽`, `🇮🇩`) dibandingkan dengan host terminal
- [ ] Resize saat vim atau htop sedang berjalan
- [ ] Latensi mengetik di VPS sungguhan
- [ ] Auth via ssh-agent dan password (jalur kode sudah ada, belum diuji E2E)

## Temuan dan catatan teknis
1. **API alacritty_terminal cukup bersih untuk embedding.** Yang perlu ditulis sendiri sesuai perkiraan: renderer (~150 baris), encoder input (~200 baris), dan listener event. Balasan `PtyWrite` (DA/DSR) **wajib** diteruskan ke remote.
2. **Fallback `vt100` tidak diperlukan** untuk saat ini.
3. **Query warna (OSC 10/11)** dijawab dengan palet default gelap (`#d0d0d0` di atas `#1c1c1c`), bukan warna asli host terminal. Akibatnya aplikasi seperti vim bisa salah menebak tema terang/gelap. Opsi ke depan: query warna host saat startup, atau jadikan setting.
4. **Celah yang diketahui:**
   - Tombol keypad (APP_KEYPAD) belum dibedakan.
   - Protokol keyboard kitty belum diaktifkan, sehingga `Ctrl+Shift+x` tidak bisa dibedakan dari `Ctrl+x`.
   - Clipboard OSC 52 diabaikan (menyusul bersama copy mode di M2).
   - Host key yang diterima belum disimpan (sesuai rencana M1).
5. **Ketergantungan build:** russh default memakai `aws-lc-rs`, yang butuh cmake dan C compiler. Di mesin ini tersedia.

## Cara menjalankan
```bash
cargo run --release --bin shelm   # (M0 dulu: shelm-spike user@host; kini diganti host manager)
# di dalam sesi: Ctrl+a q = keluar · Ctrl+a [ / ] = scroll · Ctrl+a Ctrl+a = kirim ^A
# log debug: SHELM_LOG=debug → ~/.local/state/shelm/shelm.log
```

## Keputusan
**GO** untuk `alacritty_terminal` sebagai backend. Keputusan ini final setelah checklist manual di atas lulus. Jika ada kegagalan yang serius, evaluasi ulang sebelum M1.
