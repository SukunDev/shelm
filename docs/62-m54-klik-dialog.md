# M54: panel, form, wizard, dialog, dan prompt bisa diklik

> Tanggal: 2026-12-30 · Lanjutan [M53](61-m53-klik-tab-status.md). Teks dan tampilan tidak berubah; tombol keyboard tetap sama.

## Perilaku
- **Daftar** (palette, riwayat, forward, snippet, workspace, kelola, impor, pemilih host):
  - klik memilih baris, klik 2× sama dengan `Enter`, roda menggeser pilihan 3 baris;
  - palette langsung menjalankan dengan satu klik;
  - di daftar bercentang (impor, pemilih host) klik mengubah centangnya, dan klik 2× tidak menjalankan apa pun.
- **Form, form variabel, dan dialog password:** klik baris memindah fokus ke field itu.
- **Wizard:** klik field atau pilihan; roda di atas daftar pilihan menggeser pilihannya.
- **Petunjuk tombol** di semua dialog, prompt, dan pane (menyambung, terputus, berakhir, SFTP, viewer, hasil snippet) bisa diklik. Di pane yang tidak fokus, pane itu difokus dulu. Label gabungan (`↑↓`, `n e d`) tidak bisa diklik.
- **Kelola:** klik nama tab (Groups, Identities, Keychain).
- **Pane hasil snippet:** klik atau roda di daftar host mengganti output yang tampil.
- Klik di luar dialog diabaikan agar isian tidak hilang. Pengecualian: bantuan `?`, yang tertutup oleh klik di mana pun.

## Konfirmasi
- Semua konfirmasi, termasuk PROD, snippet berisiko, dan host key baru, bisa disetujui dengan klik (keputusan user, #102). Di keyboard, konfirmasi berisiko tetap hanya `y`.
- **Tombol konfirmasi baru bisa diklik 400 ms setelah tampil.** Klik ganda pada pemicunya, atau prompt yang tiba-tiba muncul di bawah kursor, tidak langsung menyetujui. Waktu dihitung ulang untuk tiap konfirmasi yang berbeda.
- Selama konfirmasi menunggu, daftar di atasnya tidak menerima klik maupun roda, agar pilihan tidak berubah dan konfirmasi tidak batal tanpa sengaja.

## Perbaikan bug
Menutup satu tab penuh (`^a &`, dan klik tengah sejak M53) tidak mencatat akhir sesi, sehingga riwayat koneksi menampilkannya sebagai `unknown`. Sekarang tercatat `closed`, sama dengan menutup per pane.

## Implementasi
- `hits.rs`:
  - `HitMap::layer`: setiap wizard, dialog, form, dan prompt menambah `Hit::Block` selayar, sehingga hanya lapisan teratas yang bisa diklik;
  - `draw_list`: satu fungsi untuk semua daftar, menyimpan offset gulir antar frame agar baris yang diklik tidak melompat;
  - `HitLine::guard`: penanda konfirmasi;
  - `set_pane`: petunjuk yang digambar di dalam pane otomatis menjadi milik pane itu.
- `app.rs`: event mouse dilewati bila dialog dibuka atau ditutup sejak frame terakhir, karena peta klik belum sesuai layar.
- `ui/mod.rs`: `hints`, `buttons`, `confirm`, dan `label_key` (label → tombol).
- Baris tombol di prompt dan dialog vault digambar terpisah dari teksnya, sehingga tetap terlihat walau teks di atasnya terbungkus. Overlay pane yang terputus menghitung tingginya dari teks yang sudah dibungkus.
- `wizard.rs`: `pick`, `scroll_choice`, `shift_choice`.

**Batasan:** di pane yang lebih sempit dari baris tombolnya, tombol dibungkus ke beberapa baris dan tidak bisa diklik; keyboard tetap bisa.

## Uji
- Unit: 301 test lulus (11 baru); `fmt` dan `clippy -D warnings` bersih.
- **Tampilan:** 35 layar di dua ukuran terminal (130×40 dan 80×24) dibandingkan sel per sel dengan binary M53: 70/70 identik.
- **E2E** (pty + pyte, container OpenSSH): M54 **18/18**, skenario M53 diulang **21/21**.
