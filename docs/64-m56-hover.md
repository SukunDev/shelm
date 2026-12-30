# M56: sorotan hover

> **Dihapus 2026-12-30** atas permintaan user (keputusan #110). Yang tersisa: gerakan mouse tidak memicu gambar ulang.

> Tanggal: 2026-12-30 · Milestone terakhir dari M53–M56. Lanjutan [M55](63-m55-menu-klik-kanan.md).

## Perilaku
- Target yang bisa diklik mendapat latar berbeda saat kursor di atasnya: tab, badge, hint, kartu host, chip filter, baris daftar, field form, pilihan wizard, tombol dialog, isi menu, dan baris SFTP.
- Yang sudah berlatar sendiri (baris terpilih, tab aktif, lencana) tidak diubah agar tetap terbaca. Teks redup dinaikkan ke peran `subtle` selama disorot.
- Isi terminal tidak pernah disorot. Gerakan mouse tetap diteruskan ke aplikasi di server yang memintanya (mode 1003).
- Sorotan hilang saat mengetik, saat ukuran layar berubah, dan saat terminal kehilangan fokus; muncul lagi begitu mouse digerakkan.
- Selama ada dialog, hanya isi dialog teratas yang disorot. Area "klik di mana pun" (bantuan, luar menu) bukan target sorotan.

## Gambar ulang
Gerakan mouse hanya memicu gambar ulang bila target di bawah kursor berubah. Sebelumnya setiap gerakan di tab sesi menggambar ulang layar: 60 gerakan di atas shell menghasilkan 1.920 byte output, sekarang 0.

## Implementasi
- `App.hover`: posisi kursor terakhir. `hover_to` membandingkan `HitMap::hover_rect` sebelum dan sesudah gerakan.
- `Hit::Hover`: kartu, chip, dan baris SFTP didaftarkan hanya untuk sorotan; kliknya tetap ditangani kode lama.
- `ui/mod.rs`: `draw_hover`, langkah terakhir setelah semua lapisan digambar, sehingga mengikuti isi layar terbaru.
- `ui/theme.rs`: peran baru `hover()` di ketiga preset.

## Uji
- Unit: 306 test lulus (1 baru); `fmt` dan `clippy -D warnings` bersih.
- **E2E** (pty + pyte, container OpenSSH): M56 **10/10**. Skenario M53 (21/21), M54 (18/18), dan M55 (20/20) diulang.
- Warna `hover` di preset `light` dan `high-contrast` belum dilihat di terminal sungguhan; masuk checklist manual.
