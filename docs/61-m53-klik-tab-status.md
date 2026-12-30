# M53: peta klik, tab bar, dan status bar

> Tanggal: 2026-12-30 · Milestone pertama dari M53–M56 (TUI yang bisa diklik). Sebelumnya mouse hanya berlaku di kartu host, chip filter, terminal, pemisah pane, dan SFTP.

## Perilaku
- **Tab bar:**
  - klik tab: pindah ke tab itu; klik `≡ Hosts`: daftar host;
  - klik tengah pada tab: menutup tab, sama dengan `^a &`. Bila yang ditutup bukan tab yang sedang dilihat, tampilan tidak berpindah;
  - roda: pindah tab, sama dengan `^a n` / `^a p`;
  - klik badge update, forward, atau vault: sama dengan tombolnya.
- **Status bar:** klik hint menjalankan aksinya, termasuk saat prefix aktif, saat mencari host, dan di copy mode. Hint gabungan (`↑↓`, `hjkl`, `1-9`, `n/p`) tidak bisa diklik karena tidak punya satu aksi yang jelas.
- Klik tab, badge, atau hint aksi membatalkan prefix yang menunggu dan mengakhiri copy mode.
- **Klik berulang** di titik yang sama dalam 400 ms diabaikan, agar klik ganda pada "close pane" atau klik tengah beruntun tidak menutup dua sesi.

## Perbaikan bug
Klik saat wizard host baru terbuka dulu tembus ke kartu di belakangnya, dan klik 2× bisa memulai koneksi. Sekarang mouse diabaikan selama ada prompt, dialog, atau wizard, dan drag yang terpotong dialog dihentikan.

## Implementasi
- `hits.rs`:
  - `HitMap`: daftar `(Rect, Hit)`, dikosongkan di awal `App::draw`; yang digambar terakhir menang;
  - `Hit`: `Tab`, `Run(Action)`, `Key(KeyEvent)`. Hint status bar memakai `Run`, sehingga tetap benar bila `[keys]` diubah;
  - `HitLine`: baris teks yang sebagian span-nya bisa diklik; `register` menghitung area setelah pemotongan `fit_hints`;
  - `App::hit_mouse` dan `close_clicked_tab`.
- `ui/mod.rs`: `draw_tabs` dan `draw_status` memakai `HitLine`; `hints_owned` diganti `push_hints`. Teks dan tampilan tidak berubah.
- `app.rs`: `terminal_has_focus` diganti `overlay_open`, yang juga memeriksa wizard.
- `prefix.rs`: `Prefix::disarm`.

`Block` (lapisan penahan klik di peta) dari rencana awal belum diperlukan karena overlay menolak semua event mouse. Ditambahkan di M54 saat dialog mulai bisa diklik.

## Uji
- Unit: 7 test baru di `hits.rs`, sebagian memakai `TestBackend` untuk mengklik teks yang benar-benar tergambar. Total 290 lulus; `fmt` dan `clippy -D warnings` bersih.
- **E2E** (pty + pyte, container OpenSSH): **21/21 lulus**. Wizard tidak tembus, hint di daftar host / pencarian / sesi / prefix / copy mode, tab, roda, klik tengah, klik di vim `mouse=a` dan htop tetap diteruskan, `Shift+drag` tetap menyeleksi.
