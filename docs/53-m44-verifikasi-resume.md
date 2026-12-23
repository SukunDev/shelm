# M44: verifikasi checksum setelah resume SFTP

> Tanggal: 2026-12-23 · Roadmap 2.1 ([`48-roadmap.md`](48-roadmap.md)), keputusan #84 dan #89.

## Masalah
Resume (`r` di dialog timpa) hanya menambahkan byte yang kurang di belakang file tujuan. Bagian yang sudah ada, misalnya hasil transfer yang terputus, ditimpa program lain, atau rusak, tidak pernah diperiksa. File yang ukurannya sudah sama langsung dianggap selesai.

## Perilaku
- **Yang diverifikasi:** setiap file yang dilanjutkan, plus file yang dilewati karena ukurannya sudah sama. Ini hanya berlaku di mode resume. Transfer biasa (`o`, atau file baru) tidak diverifikasi.
- **Cara:** SHA-256 dihitung di kedua sisi, lalu dibandingkan.
  - **Lokal:** file dibaca dan di-hash di mesin lokal.
  - **Remote, diutamakan:** perintah di server, jadi isi file tidak perlu diunduh: `sha256sum '<path>' 2>/dev/null || shasum -a 256 '<path>' 2>/dev/null || openssl dgst -sha256 -r '<path>'`. Path dikutip tunggal, dan bentuk ini bekerja di sh, bash, dan fish. Hanya token pertama yang tepat 64 digit hex yang diterima.
  - **Remote, cadangan:** kalau perintah itu tidak tersedia atau gagal (mis. akun SFTP-only), file dibaca ulang lewat SFTP dan di-hash di mesin lokal. Perintah di server dicoba sekali per transfer; kalau gagal, file berikutnya langsung lewat SFTP.
- **Progress:** baris transfer menampilkan bar cyan `verifying NN%` dan nama file. `C` membatalkan verifikasi, sama seperti membatalkan transfer.
- **Status akhir:**

| Kondisi | Baris transfer | Flash |
|---|---|---|
| Semua cocok | `✔ done · 1 file · 30.0 MB · 1 resumed file verified` (hijau) | `Transfer complete: 1 file · 1 resumed file verified` |
| Dibatalkan, atau tidak bisa dibaca | `⚠ 1 resumed file not verified · verification canceled` (kuning) | `Transfer finished · 1 resumed file not verified: verification canceled` |
| Checksum beda | `✖ checksum mismatch: big.bin` + `T copy again` (merah) | `Checksum mismatch: big.bin · press T to copy again from the start` |
| Beda dan ada yang tidak terverifikasi | `✖ checksum mismatch: big.bin · 1 not verified` | sama, dengan `· 1 not verified` |

- **Tidak ada klaim palsu:** status hijau `✔` hanya muncul bila tidak ada file yang dilewati verifikasinya. Hasil `unverified` tidak pernah tampil sebagai sukses.
- **Checksum beda:** file tujuan dibiarkan apa adanya, tidak dihapus. `T` (di mode browse SFTP) menyalin ulang file itu dari awal dengan mode timpa: satu transfer per folder tujuan, ke folder aslinya, walau panel sudah pindah folder. Flash: `Copying 1 file again from the start`. Bila tidak ada yang perlu disalin ulang: `No files with a checksum mismatch`.

## Akun SFTP-only
Akun dengan `ForceCommand internal-sftp` menjalankan `internal-sftp` untuk setiap exec, lalu menunggu input. Perintah hash karena itu dijalankan di channel sendiri yang langsung mengirim EOF (`exec_eof`), dan outputnya dibatasi 4 KB. `internal-sftp` lalu selesai tanpa hash yang valid, dan shelm beralih ke baca ulang lewat SFTP. Tanpa EOF, verifikasi akan menggantung. Masalah ini ditemukan saat merancang uji.

## Perubahan
| File | Isi |
|---|---|
| `crates/shelm-ssh/src/verify.rs` (baru) | `verify`, `Side`, `VerifyReport`, hash lokal / SFTP / perintah server, `exec_eof`, `parse_hash`, `remote_command` |
| `crates/shelm-ssh/src/files.rs` | `copy` mengembalikan `CopyReport { to_verify }`, `CheckPair`, field progress verifikasi |
| `crates/shelm-ssh/Cargo.toml` | `sha2` (sudah ada di workspace) |
| `crates/shelm-tui/src/sftp_ui/jobs.rs` | Job copy menjalankan verifikasi (koneksi ikut dibawa), hasil dipetakan ke status dan flash, `start_copy_to`, `name_and_more` |
| `crates/shelm-tui/src/sftp_ui/mod.rs` | `TransferState::{Done{verified}, Unverified{..}}`, `Transfer.retry` |
| `crates/shelm-tui/src/sftp_ui/keys.rs` | `T`: `copy_again` |
| `crates/shelm-tui/src/ui/sftp.rs` | Baris verifying, done + verified, unverified, mismatch + `T copy again` |

## Kompatibilitas dan keamanan
- Tidak ada format file atau setelan baru. Transfer non-resume berjalan persis seperti sebelumnya.
- Perintah di server hanya membaca file, dengan path yang dikutip. Nama file berisi `'` di-escape (`'\''`), dan ini diuji.
- Hash dihitung secara streaming (buffer 256 KB), jadi memori tetap kecil untuk file besar.

## Copy
Direview agent copywriter. Usulan yang dipakai:
- `N resumed files verified` dan `N resumed files not verified` (dengan kata benda, agar tidak terbaca "file lain gagal");
- `Transfer finished · …` (bukan "complete") untuk hasil tidak terverifikasi;
- `No files with a checksum mismatch`;
- format `+N` yang sama dengan baris transfer yang berjalan;
- hasil campuran (beda + tidak terverifikasi) sekarang menyebut keduanya; ini celah yang ditemukan copywriter.

`T` tidak dimasukkan ke baris petunjuk tetap, karena baris itu sudah penuh. `T` muncul di baris transfer dan di flash saat relevan.

## Uji
- **Unit:**
  - `verify::hash_output_and_quoting`: format `sha256sum` / `shasum` / `openssl -r`, output salah, dan quoting `'`;
  - `verify::resume_then_verify_detects_corrupt_prefix`: parsial benar, parsial dengan byte rusak di awal, ukuran sama tapi isi beda, file baru yang tidak diverifikasi, pembatalan menghasilkan unverified, dan Overwrite tanpa verifikasi;
  - `jobs::m44_tests::name_and_more_format`.

  Total workspace: 266 test lulus.
- **E2E** (pty + pyte), **21/21 lulus**:
  - `shelm-e2e-ssh` (perintah di server tersedia):
    - **A.** Upload resume 30 MB dari parsial 10 MB yang benar: `1 resumed file verified`, dan file remote sama.
    - **B.** Parsial dengan 1 byte rusak di awal: `Checksum mismatch: big.bin · press T…`, baris `✖ … T copy again`, dan file rusak tidak dihapus. `T` menyalin ulang sehingga file remote benar; `T` lagi menampilkan `No files with a checksum mismatch`.
    - **C.** Ukuran sama, isi beda: mismatch.
    - **D.** Download resume (remote → lokal) 20 MB: verified, dan file lokal benar.
  - Akun `sftponly` dengan `ForceCommand internal-sftp` di `shelm-e2e-kbd` (Debian; sshd linuxserver tidak berjalan sebagai root, jadi tidak bisa memakai user lain):
    - **E.** Resume 40 MB: `verifying` terlihat, `verified` lewat baca ulang SFTP dalam 3,9 detik, tanpa menggantung.
    - **F.** Resume 300 MB, lalu `C` saat `verifying`: `Transfer finished · 1 resumed file not verified: verification canceled`, baris `⚠ 1 resumed file not verified · verification canceled`, dan tidak tampil sebagai `✔ done`.

## Catatan
- Verifikasi lewat perintah di server tidak bisa menampilkan progress per byte untuk satu file, jadi persentasenya melompat per file. Baca ulang lewat SFTP menampilkan progress halus.
- Pembatalan saat perintah hash berjalan di server menutup channel. Proses `sha256sum` di server berhenti saat sesinya ditutup.
