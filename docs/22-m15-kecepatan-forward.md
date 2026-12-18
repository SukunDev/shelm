# M15: Kecepatan forward live

> Tanggal: 2026-12-18 · Fitur yang ditunda dari M4 dan M8.

## Perilaku
- Byte forward kini dihitung **saat mengalir**. Sebelumnya total byte baru bertambah setelah koneksi TCP ditutup, jadi unduhan yang sedang berjalan tampak `0 B`.
- Kolom STATUS di panel forward (`f` / `^a f`):
  - ada trafik: `1 conn ↓1.8M/s ↑40K/s`. Arah tanpa trafik tidak ditampilkan. Satuannya ringkas karena kolom ini hanya ±23 karakter, dan satuan naik mulai 1000 (`999K/s` → `1.0M/s`) agar angkanya maksimal 3 digit.
  - idle: `0 conn · 12.1 MB` (total seperti sebelumnya).
- Baris detail rule terpilih sekarang dua baris:
  1. penjelasan arah (atau error koneksi terakhir);
  2. `Transferred ↓ 8.1 MB ↑ 0 B · now ↓ 1.8 MB/s ↑ 0 B/s`. Bagian `now` hanya muncul selama ada trafik.
- Kecepatan dicuplik tiap 1 detik (tick kesehatan yang sudah ada). Detik berturut-turut dihaluskan (30% nilai lama + 70% nilai baru), tetapi **detik tanpa trafik langsung 0**, sehingga transfer yang sudah selesai tidak tampak masih berjalan.
- Bila forward dimulai ulang (sambung ulang M8), statistiknya baru dan counter kembali dari 0. Sampel pertama setelah itu memakai nilai counter baru sebagai delta, bukan delta negatif.

## Implementasi
- `shelm-ssh/src/forward.rs`
  - `Counted<S>` membungkus sisi klien (TCP) di `pipe()`. `poll_read` menambah `bytes_out` (klien → tujuan), `poll_write` menambah `bytes_in`.
  - `pipe()` tetap memakai `copy_bidirectional`. Penambahan total setelah selesai dihapus agar tidak dihitung dua kali.
  - Ketiga jalur (`relay` untuk L, `accept_remote` untuk R, `socks5` untuk D) memanggil `pipe(tcp, channel)`, jadi semuanya ikut terhitung.
- `shelm-tui/src/fwd_ui.rs`
  - `Rate` (`sample`, `active`) dan helper `human_rate` / `short_rate`.
  - `App.fwd_rate: HashMap<String, Rate>`. `sample_forward_rates()` dipanggil di awal `check_forwards()`, dan entri rule yang tidak berjalan dibuang.
- `shelm-tui/src/ui/forwards.rs`: status ringkas dan baris detail dua baris.

## Pengujian
- Unit test:
  - `pipe_counts_bytes_while_open`: counter sudah bertambah sebelum stream ditutup, dan tidak bertambah lagi saat ditutup.
  - `Rate`: delta per detik, penghalusan, langsung 0 saat idle, counter reset.
  - format `human_rate` / `short_rate`.
- **E2E** terhadap `linuxserver/openssh-server` (`AllowTcpForwarding yes`), shelm dijalankan di pty dengan config terisolasi dan layar dibaca lewat emulator `pyte`. Server mengirim file 40 MB lewat `nc -l`, dan klien membaca dengan laju dibatasi (±2 MB/s):
  - rule **D** (SOCKS5): status `1 conn ↓1.8M/s`, detail `now ↓ 1.8 MB/s ↑ 0 B/s`; setelah selesai `0 conn · 12.1 MB` dan kecepatan hilang
  - rule **L**: status `1 conn ↓1.0M/s` saat klien dibatasi 1 MB/s
  - pembanding: klien yang sama lewat `ssh -D` OpenSSH memberi laju yang setara

## Catatan
- Byte handshake SOCKS5 (sebelum `pipe`) tidak dihitung. Jumlahnya hanya beberapa byte per koneksi.
