# M30: SFTP chown dan chmod rekursif

> Tanggal: 2026-12-21 · Item backlog #10. Sebelumnya `p` hanya mengubah permission item yang dipilih, tanpa masuk ke isi folder, dan tidak ada cara mengganti pemilik.

## chmod (`p`)
Isi kotak: `[-R] mode[/mode file]`
- `644`: seperti sebelumnya, hanya item yang dipilih atau ditandai.
- `-R 755`: item dan seluruh isinya.
- `-R 755/644`: direktori 755, file 644. Ini pola yang paling sering dibutuhkan untuk folder web, dan `chmod -R 755` biasa membuat semua file jadi executable.
- Dua mode tanpa `-R` juga boleh (berguna bila yang ditandai campuran folder dan file).
- `-r` juga diterima.

## chown (`o`, baru)
Isi kotak: `[-R] user[:grup]` atau `[-R] :grup`
- Nama atau id numerik, mis. `www-data:www-data`, `1000`, `:docker`.
- `user:` (grup login) tidak didukung; grup ditulis langsung.
- SFTP hanya mengenal id numerik, jadi nama dicari lebih dulu:
  - panel remote: perintah `id -u NAMA` / `getent group NAMA` lewat exec channel di koneksi yang sama;
  - panel lokal: perintah yang sama dijalankan langsung.
  - Nama sudah divalidasi (huruf, angka, `_ . -`), jadi aman ditulis ke perintah tanpa quoting. Bila tidak ketemu, pesannya menyarankan id numerik (mis. server SFTP-only tanpa shell).
- SFTP mengirim uid dan gid berpasangan; nilai yang tidak diisi akan terkirim sebagai 0 (root). Karena itu, bila hanya user atau hanya grup yang diganti, nilai lainnya diambil dari stat file lebih dulu.
- Mengganti pemilik ke user lain biasanya butuh root di server. Error server ditampilkan apa adanya.

## Perilaku rekursif
- Isi folder dibaca lebih dulu, lalu diubah dari yang terdalam ke atas, sehingga mode tanpa `x` pada direktori (mis. `-R 600`) tidak menghalangi pembacaan isinya.
- **Symlink dilewati** (tidak diikuti, tidak diubah), agar operasi tidak keluar dari folder yang dipilih. Symlink yang dipilih langsung tetap diproses seperti sebelumnya.
- Berhenti di item pertama yang gagal. Flash menyebut path lengkap item itu.
- Flash sukses menghitung semua item yang diubah, termasuk isi folder: `Owner changed (5 items)`.

## Implementasi
- `shelm-ssh::files::Fs`:
  - `walk` (rekursif, tanpa symlink);
  - `apply_tree`;
  - `chmod_tree`;
  - `chown` (lokal `std::os::unix::fs::chown`, remote `set_metadata` dengan uid+gid);
  - `chown_tree`.
- `shelm-tui::sftp_ui`:
  - `ChmodSpec` / `parse_chmod`, `ChownSpec` / `OwnerId` / `parse_chown`;
  - `SftpInput::Chown`;
  - `Op::Chmod(items, ChmodSpec)` dan `Op::Chown { items, spec, conn }`;
  - `resolve_id`.
- Flash gagal diringkas menjadi `Failed to change permissions: …` / `Failed to change owner: …`, karena error di dalamnya sudah menyebut path.

## Pengujian
- Unit test:
  - `chmod_tree_recursive_split_modes_and_skips_links`: tanpa `-R` isi tidak tersentuh, `-R 750/640` sampai ke file terdalam, symlink ke luar folder tidak berubah, dan `-R 600` tetap berhasil.
  - `local_chown_to_self_is_ok`
  - `chmod_spec_parsing`
  - `chown_spec_parsing` (termasuk input berbahaya seperti `bob;rm` dan `$(x)` yang ditolak).
- E2E (pty + pyte):
  - container `linuxserver/openssh-server`: `-R 750/640` menghasilkan 5 item benar dan target symlink tetap 644; input salah, user tidak dikenal, dan chown ke root memunculkan pesan yang benar.
  - container Debian (sshd sebagai root, sehingga grup tambahan berlaku): `-R tester:web` mengubah 5 item dan symlink tidak tersentuh; `-R :1000` juga berhasil; grup tidak dikenal dan chown ke root memunculkan pesan yang benar.
- Teks UI (label input, hint `o chown`, flash) direview agent copywriter (keputusan #50). Usulan menghitung symlink yang dilewati di flash tidak dipakai; cukup dicatat di dokumen ini.
